use crate::CoreError;

pub fn is_steam_process(comm: &str, cmdline_argv0: Option<&str>) -> bool {
    let executable = cmdline_argv0.and_then(|path| path.rsplit('/').next());
    let names = [comm.trim(), executable.unwrap_or_default()];
    // Linux truncates comm to 15 bytes. Check both names before accepting either.
    if names.iter().any(|name| {
        matches!(
            *name,
            "steam-meta-forge" | "steam-meta-forg" | "smf" | "smf-gui"
        )
    }) {
        return false;
    }
    names
        .iter()
        .any(|name| matches!(*name, "steam" | "steamwebhelper"))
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
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == current_pid {
            continue;
        }
        let comm = fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        let cmdline = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let argv0 = cmdline
            .split(|&b| b == 0)
            .next()
            .map(String::from_utf8_lossy);
        if is_steam_process(&comm, argv0.as_deref()) {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

// Other platforms need their own process enumeration backend.
#[cfg(not(target_os = "linux"))]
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
    use super::is_steam_process;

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
