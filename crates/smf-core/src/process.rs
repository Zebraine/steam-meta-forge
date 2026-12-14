use crate::CoreError;

fn process_name(path: &str) -> String {
    let mut name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if name.ends_with(".exe") {
        name.truncate(name.len() - ".exe".len());
    }
    name
}

pub fn is_steam_process(comm: &str, cmdline_argv0: Option<&str>) -> bool {
    let names = [
        process_name(comm),
        process_name(cmdline_argv0.unwrap_or_default()),
    ];
    // Linux truncates comm to 15 bytes. Check both names before accepting either.
    if names.iter().any(|name| {
        matches!(
            name.as_str(),
            "steam-meta-forge" | "steam-meta-forg" | "smf" | "smf-gui"
        )
    }) {
        return false;
    }
    names
        .iter()
        .any(|name| matches!(name.as_str(), "steam" | "steamwebhelper" | "steam_osx"))
}

#[cfg(any(test, target_os = "linux", target_os = "macos", target_os = "windows"))]
fn collect_steam_pids<S: AsRef<str>>(
    processes: impl IntoIterator<Item = (u32, S, Option<S>)>,
    current_pid: u32,
) -> Vec<u32> {
    let mut pids: Vec<_> = processes
        .into_iter()
        .filter_map(|(pid, comm, argv0)| {
            (pid != 0
                && pid != current_pid
                && is_steam_process(comm.as_ref(), argv0.as_ref().map(AsRef::as_ref)))
            .then_some(pid)
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

#[cfg(target_os = "linux")]
pub fn detect_running_steam_pids() -> Vec<u32> {
    steam_pids_in(std::path::Path::new("/proc"), std::process::id())
}

#[cfg(target_os = "linux")]
fn steam_pids_in(proc_dir: &std::path::Path, current_pid: u32) -> Vec<u32> {
    use std::fs;

    let Ok(entries) = fs::read_dir(proc_dir) else {
        return Vec::new();
    };
    let processes = entries.flatten().filter_map(|entry| {
        let pid = entry.file_name().to_str()?.parse().ok()?;
        if pid == current_pid {
            return None;
        }
        let comm = fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        let cmdline = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let argv0 = cmdline
            .split(|&b| b == 0)
            .next()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        Some((pid, comm, argv0))
    });
    collect_steam_pids(processes, current_pid)
}

#[cfg(target_os = "macos")]
pub fn detect_running_steam_pids() -> Vec<u32> {
    use core::ffi::{CStr, c_char, c_int, c_void};

    const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;
    #[link(name = "System")]
    unsafe extern "C" {
        fn proc_listallpids(buffer: *mut c_void, buffersize: c_int) -> c_int;
        fn proc_pidpath(pid: c_int, buffer: *mut c_char, buffersize: u32) -> c_int;
    }

    // SAFETY: A null buffer and zero size request the estimated process count.
    let count = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return Vec::new();
    }
    // Allow for processes that start between the two calls. The size is in bytes,
    // but the return value counts PIDs.
    let capacity = count as usize + 64;
    let Ok(bytes) = c_int::try_from(capacity * size_of::<c_int>()) else {
        return Vec::new();
    };
    let mut pids = vec![0 as c_int; capacity];
    // SAFETY: The writable buffer holds exactly 'bytes' bytes and stays live for the call.
    let written = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(written.max(0) as usize);
    let current_pid = std::process::id();
    let processes = pids.into_iter().filter_map(|pid| {
        if pid <= 0 || pid as u32 == current_pid {
            return None;
        }
        let mut path = [0u8; PROC_PIDPATHINFO_MAXSIZE];
        // SAFETY: proc_pidpath receives a writable character buffer and its byte length.
        if unsafe { proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) } <= 0 {
            return None;
        }
        let path = CStr::from_bytes_until_nul(&path).ok()?.to_string_lossy();
        Some((pid as u32, path.into_owned(), None))
    });
    collect_steam_pids(processes, current_pid)
}

#[cfg(target_os = "windows")]
pub fn detect_running_steam_pids() -> Vec<u32> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    };

    struct Snapshot(HANDLE);
    impl Drop for Snapshot {
        fn drop(&mut self) {
            // SAFETY: Only successful snapshots are wrapped, and this is the sole owner.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    // SAFETY: TH32CS_SNAPPROCESS ignores the PID and needs no input pointers.
    let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if handle == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let snapshot = Snapshot(handle);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: The snapshot stays open and entry is writable with dwSize initialized.
    let mut valid = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    let processes = std::iter::from_fn(|| {
        if valid == 0 {
            return None;
        }
        let pid = entry.th32ProcessID;
        let name = entry
            .szExeFile
            .split(|&unit| unit == 0)
            .next()
            .unwrap_or_default();
        let name = String::from_utf16_lossy(name);
        // SAFETY: The previous entry has been copied out and the snapshot is still live.
        valid = unsafe { Process32NextW(snapshot.0, &mut entry) };
        Some((pid, name, None))
    });
    collect_steam_pids(processes, std::process::id())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub fn detect_running_steam_pids() -> Vec<u32> {
    Vec::new()
}

pub(crate) fn check_steam_stopped(force: bool) -> Result<(), CoreError> {
    if !force {
        let pids = detect_running_steam_pids();
        if !pids.is_empty() {
            return Err(CoreError::SteamRunning { pids });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{collect_steam_pids, is_steam_process};

    #[test]
    fn matches_only_client_names_or_executable_basenames() {
        for name in ["steam", "steamwebhelper"] {
            assert!(is_steam_process(name, None));
            assert!(is_steam_process("other", Some(&format!("/path/{name}"))));
        }
        assert!(is_steam_process("steam\n", Some("/bin/launcher")));
        for name in ["steam-meta-forge", "steam-meta-forg", "smf", "smf-gui"] {
            assert!(!is_steam_process(name, Some("/usr/bin/steam")));
            assert!(!is_steam_process("steam", Some(&format!("/bin/{name}"))));
        }
        assert!(!is_steam_process("steamcmd", Some("/steam/steam.sh")));
        assert!(!is_steam_process("other", Some("/bin/wrapper --steam")));
    }

    #[test]
    fn recognizes_windows_and_macos_executables_but_never_our_own() {
        for name in [
            " Steam.EXE ",
            "SteamWebHelper.exe",
            r"C:\Program Files (x86)\Steam\steam.exe",
            "D:/Steam/bin/cef/steamwebhelper.exe",
            "steam_osx",
            "/Applications/Steam.app/Contents/MacOS/steam_osx",
            "/Applications/Steam.app/Contents/MacOS/steamwebhelper",
        ] {
            assert!(is_steam_process(name, None), "{name}");
            assert!(is_steam_process("other", Some(name)), "{name}");
        }
        for name in [
            "smf.exe",
            "SMF-GUI.EXE",
            "Steam-Meta-Forge.exe",
            "steam-meta-forg.EXE",
        ] {
            assert!(!is_steam_process(name, Some("Steam.EXE")));
            assert!(!is_steam_process(
                "Steam.EXE",
                Some(&format!(r"C:\bin\{name}"))
            ));
        }
        for name in [
            "steamcmd.exe",
            "steam.sh",
            "wrapper --steam",
            "steam.exe.bak",
        ] {
            assert!(!is_steam_process(name, Some(name)));
        }
    }

    #[test]
    fn collects_unique_sorted_client_pids_excluding_self() {
        let processes = [
            (42, "Steam.EXE", None),
            (0, "steam", None),
            (11, "other", Some("/bin/steam_osx")),
            (4, "steamwebhelper", None),
            (42, "steam", None),
            (5, "steam", Some("smf-gui.exe")),
            (20, "steamcmd", None),
        ];
        assert_eq!(collect_steam_pids(processes, 4), [11, 42]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_only_argv_zero_and_excludes_own_pid() {
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        for (pid, comm, cmdline) in [
            ("90", "steam\n", "steam\0"),
            ("55", "other\n", "/bin/steamwebhelper\0--flag\0"),
            ("10", "steam\n", "/bin/launcher\0"),
            ("12", "other\n", "launcher\0/bin/steam\0"),
            ("15", "steam\n", "/bin/smf-gui\0"),
            ("self", "steam\n", "steam\0"),
        ] {
            let dir = temp.path().join(pid);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("comm"), comm).unwrap();
            fs::write(dir.join("cmdline"), cmdline).unwrap();
        }
        assert_eq!(super::steam_pids_in(temp.path(), 90), [10, 55]);
    }
}
