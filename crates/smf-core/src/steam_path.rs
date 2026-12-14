use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;
use smf_vdf::{AppInfoSource, AppInfoVersion, VdfError, detect_appinfo_source};

use crate::CoreError;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SteamInstallKind {
    Native,
    Flatpak,
    Snap,
    MacOsDefault,
    WindowsRegistry,
    WindowsDefault,
    Custom,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct SteamInstallation {
    pub root: PathBuf,
    pub appinfo_path: PathBuf,
    pub appinfo_version: AppInfoVersion,
    pub appinfo_dir: PathBuf,
    pub libraryfolders_vdf: PathBuf,
    pub librarycache_dir: PathBuf,
    pub kind: SteamInstallKind,
}

pub(crate) fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn resolve_source(path: &Path, kind: SteamInstallKind) -> Result<SteamInstallation, CoreError> {
    // A saved override may still point to the old file after Steam migrates to shards.
    let probe = if path.ends_with("appinfo.vdf") || path.ends_with("appcache/appinfo") {
        parent_dir(path)
    } else {
        path
    };
    let (appinfo_path, appinfo_version) = match detect_appinfo_source(probe) {
        Ok(AppInfoSource::V42ShardDir(dir)) => (dir, AppInfoVersion::V42),
        Ok(AppInfoSource::V42SingleShard(file)) => {
            (parent_dir(&file).to_owned(), AppInfoVersion::V42)
        }
        Ok(AppInfoSource::V40Monolithic(file)) => (file, AppInfoVersion::V40),
        Ok(AppInfoSource::V41Monolithic(file)) => (file, AppInfoVersion::V41),
        Err(VdfError::SourceNotFound(_)) => return Err(CoreError::SteamNotFound),
        Err(VdfError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CoreError::SteamNotFound);
        }
        Err(e) => return Err(e.into()),
    };
    let appinfo_dir = if appinfo_version == AppInfoVersion::V42 {
        appinfo_path.clone()
    } else {
        parent_dir(&appinfo_path).to_owned()
    };
    let root = steam_root_from_appinfo_dir(&appinfo_dir)?;
    Ok(SteamInstallation {
        libraryfolders_vdf: root.join("steamapps").join("libraryfolders.vdf"),
        librarycache_dir: root.join("appcache").join("librarycache"),
        root,
        appinfo_path,
        appinfo_version,
        appinfo_dir,
        kind,
    })
}

pub(crate) fn steam_root_from_appinfo_dir(appinfo_dir: &Path) -> Result<PathBuf, CoreError> {
    // Expand short relative overrides only for root inference, preserving symlink spelling.
    let mut root = if appinfo_dir.is_relative()
        && !appinfo_dir.ends_with("appcache/appinfo")
        && !appinfo_dir.ends_with("appcache")
    {
        std::path::absolute(appinfo_dir)?
    } else {
        appinfo_dir.to_owned()
    };
    if root.ends_with("appinfo") {
        root.pop();
    }
    if root.ends_with("appcache") {
        root.pop();
    }
    if root.as_os_str().is_empty() {
        root.push(".");
    }
    Ok(root)
}

#[cfg(target_os = "linux")]
fn linux_candidates(home: &Path) -> [(PathBuf, SteamInstallKind); 4] {
    use SteamInstallKind::*;
    [
        (home.join(".local/share/Steam"), Native),
        (home.join(".steam/steam"), Native),
        (
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            Flatpak,
        ),
        (home.join("snap/steam/common/.local/share/Steam"), Snap),
    ]
}

#[cfg(any(target_os = "macos", test))]
fn macos_candidates(home: &Path) -> [(PathBuf, SteamInstallKind); 1] {
    [(
        home.join("Library")
            .join("Application Support")
            .join("Steam"),
        SteamInstallKind::MacOsDefault,
    )]
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_registry_root(raw: &str, is_exe: bool) -> Option<PathBuf> {
    let raw = raw.trim().trim_matches('"').trim();
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let mut path = raw.replace('/', "\\");
    if is_exe {
        // Path::parent on Unix doesn't recognize backslashes or Windows drive roots.
        let (parent, name) = path.rsplit_once('\\')?;
        if name.is_empty() {
            return None;
        }
        let keep_separator = parent.is_empty() || parent.ends_with(':');
        path.truncate(parent.len() + usize::from(keep_separator));
    }
    Some(PathBuf::from(path))
}

#[cfg(any(target_os = "windows", test))]
fn windows_registry_roots<Hive: Copy>(
    current_user: Hive,
    local_machine: Hive,
    read: impl Fn(Hive, &str, &str) -> std::io::Result<String>,
) -> Vec<PathBuf> {
    [
        (current_user, r"Software\Valve\Steam", "SteamPath"),
        (current_user, r"Software\Valve\Steam", "SteamExe"),
        (
            local_machine,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
        (local_machine, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ]
    .into_iter()
    .filter_map(|(hive, key, value)| {
        let raw = read(hive, key, value).ok()?;
        normalize_windows_registry_root(&raw, value == "SteamExe")
    })
    .collect()
}

#[cfg(any(target_os = "windows", test))]
fn windows_candidates_with_registry(
    registry_roots: impl IntoIterator<Item = PathBuf>,
    program_files: impl IntoIterator<Item = PathBuf>,
) -> Vec<(PathBuf, SteamInstallKind)> {
    let defaults = program_files
        .into_iter()
        .map(|base| base.join("Steam"))
        .chain([
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"C:\Program Files\Steam"),
        ])
        .map(|root| (root, SteamInstallKind::WindowsDefault));
    registry_roots
        .into_iter()
        .map(|root| (root, SteamInstallKind::WindowsRegistry))
        .chain(defaults)
        .collect()
}

fn discover_in(
    candidates: impl IntoIterator<Item = (PathBuf, SteamInstallKind)>,
) -> Vec<SteamInstallation> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter_map(|(root, kind)| {
            let installation = resolve_source(&root, kind).ok()?;
            let key = fs::canonicalize(&installation.appinfo_path)
                .unwrap_or_else(|_| installation.appinfo_path.clone());
            seen.insert(key).then_some(installation)
        })
        .collect()
}

pub fn discover_steam_installations() -> Vec<SteamInstallation> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let Some(home) = std::env::var_os("HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    else {
        return Vec::new();
    };
    #[cfg(target_os = "linux")]
    let candidates = linux_candidates(&home);
    #[cfg(target_os = "macos")]
    let candidates = macos_candidates(&home);
    #[cfg(target_os = "windows")]
    let candidates = {
        use winreg::{
            RegKey,
            enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
        };

        let roots =
            windows_registry_roots(HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, |hive, key, value| {
                RegKey::predef(hive).open_subkey(key)?.get_value(value)
            });
        let program_files = ["ProgramFiles(x86)", "ProgramFiles"]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        windows_candidates_with_registry(roots, program_files)
    };
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let candidates = [];
    discover_in(candidates)
}

pub fn resolve_steam_installation(
    override_path: Option<&Path>,
) -> Result<SteamInstallation, CoreError> {
    let Some(path) = override_path else {
        return discover_steam_installations()
            .into_iter()
            .next()
            .ok_or(CoreError::SteamNotFound);
    };
    resolve_source(path, SteamInstallKind::Custom)
}

pub fn resolve_appinfo_dir(override_path: Option<&Path>) -> Result<PathBuf, CoreError> {
    Ok(resolve_steam_installation(override_path)?.appinfo_dir)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;
    use crate::tests::fixture;

    #[test]
    fn overrides_and_ordered_candidates_use_only_the_supplied_roots() {
        let temp = tempdir().unwrap();
        let missing = temp.path().join("missing");
        let first = temp.path().join("one");
        let second = temp.path().join("two");
        let candidate = |path| (path, SteamInstallKind::Native);
        assert!(discover_in([candidate(missing.clone())]).is_empty());
        assert!(matches!(
            resolve_appinfo_dir(Some(&missing)),
            Err(CoreError::SteamNotFound)
        ));
        for root in [&first, &second] {
            let dir = root.join("appcache").join("appinfo");
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join("appinfo_00.vdf");
            fs::write(&file, fixture(0, &[286])).unwrap();
            for path in [root, &root.join("appcache"), &dir, &file] {
                assert_eq!(resolve_appinfo_dir(Some(path)).unwrap(), dir);
                let installation = resolve_steam_installation(Some(path)).unwrap();
                assert_eq!(&installation.root, root);
                assert_eq!(installation.appinfo_dir, dir);
                assert_eq!(
                    installation.librarycache_dir,
                    root.join("appcache").join("librarycache")
                );
                assert_eq!(
                    installation.libraryfolders_vdf,
                    root.join("steamapps").join("libraryfolders.vdf")
                );
                assert_eq!(installation.kind, SteamInstallKind::Custom);
            }
        }
        let found = discover_in([missing, second.clone(), first].map(candidate));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].root, second);
        assert_eq!(
            found[0].appinfo_dir,
            second.join("appcache").join("appinfo")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_discovery_keeps_first_alias_and_finds_sandboxed_clients() {
        let temp = tempdir().unwrap();
        let candidates = linux_candidates(temp.path());
        for index in [0, 2, 3] {
            let dir = candidates[index].0.join("appcache").join("appinfo");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("appinfo_00.vdf"), fixture(0, &[286])).unwrap();
        }
        let alias = temp.path().join(".steam").join("steam");
        fs::create_dir(alias.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&candidates[0].0, &alias).unwrap();
        let found = discover_in(candidates);
        assert_eq!(found.len(), 3);
        assert_eq!(
            found[0].root,
            temp.path().join(".local").join("share").join("Steam")
        );
        assert_eq!(found[0].kind, SteamInstallKind::Native);
        assert_eq!(found[1].kind, SteamInstallKind::Flatpak);
        assert_eq!(found[2].kind, SteamInstallKind::Snap);
    }

    #[test]
    fn macos_candidate_finds_the_application_support_tree() {
        let temp = tempdir().unwrap();
        let root = temp
            .path()
            .join("Library")
            .join("Application Support")
            .join("Steam");
        let dir = root.join("appcache").join("appinfo");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("appinfo_00.vdf"), fixture(0, &[286])).unwrap();
        let found = discover_in(macos_candidates(temp.path()));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].root, root);
        assert_eq!(found[0].kind, SteamInstallKind::MacOsDefault);
    }

    #[test]
    fn normalizes_registry_strings_and_preserves_drive_roots() {
        for (raw, is_exe, expected) in [
            (" \"d:/steam\"  ", false, r"d:\steam"),
            (r#""D:/Steam/steam.exe""#, true, r"D:\Steam"),
            (
                r"C:\Program Files (x86)\Steam\steam.exe",
                true,
                r"C:\Program Files (x86)\Steam",
            ),
            (r"C:\steam.exe", true, "C:\\"),
            (
                r"\\server\games/Steam\steam.exe",
                true,
                r"\\server\games\Steam",
            ),
        ] {
            assert_eq!(
                normalize_windows_registry_root(raw, is_exe).unwrap(),
                Path::new(expected)
            );
        }
        for invalid in ["", "  ", "\"  \"", "C:/steam\0/steam.exe"] {
            assert_eq!(normalize_windows_registry_root(invalid, false), None);
            assert_eq!(normalize_windows_registry_root(invalid, true), None);
        }
        for invalid in ["steam.exe", "D:/Steam/"] {
            assert_eq!(normalize_windows_registry_root(invalid, true), None);
        }
    }

    #[test]
    fn registry_lookups_follow_user_then_machine_priority_and_skip_errors() {
        use std::io::ErrorKind;

        let roots = windows_registry_roots("HKCU", "HKLM", |hive, key, value| {
            let raw = match (hive, key, value) {
                ("HKCU", r"Software\Valve\Steam", "SteamPath") => "D:/Client",
                ("HKCU", r"Software\Valve\Steam", "SteamExe") => r"D:\Alt\steam.exe",
                ("HKLM", r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath") => r"E:\Steam",
                ("HKLM", r"SOFTWARE\Valve\Steam", "InstallPath") => r"F:\Steam",
                _ => panic!("unexpected registry lookup"),
            };
            Ok(raw.into())
        });
        assert_eq!(
            roots,
            [r"D:\Client", r"D:\Alt", r"E:\Steam", r"F:\Steam"].map(PathBuf::from)
        );

        let roots = windows_registry_roots("HKCU", "HKLM", |hive, _, value| match (hive, value) {
            ("HKCU", "SteamPath") => Err(ErrorKind::NotFound.into()),
            ("HKCU", "SteamExe") => Ok("D:/Steam/steam.exe".into()),
            _ => Err(ErrorKind::PermissionDenied.into()),
        });
        assert_eq!(roots, [PathBuf::from(r"D:\Steam")]);
    }

    #[test]
    fn windows_registry_precedes_program_files_and_wins_duplicates() {
        use SteamInstallKind::{WindowsDefault, WindowsRegistry};
        let temp = tempdir().unwrap();
        let custom = temp.path().join("custom");
        let program_files = temp.path().join("Programs");
        let root = program_files.join("Steam");
        let cache = root.join("appcache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("appinfo.vdf"), smf_vdf::MAGIC_V41.to_le_bytes()).unwrap();
        let candidates = windows_candidates_with_registry(
            [custom.clone(), root.clone()],
            [program_files, temp.path().to_owned()],
        );
        assert_eq!(
            candidates,
            [
                (custom, WindowsRegistry),
                (root.clone(), WindowsRegistry),
                (root.clone(), WindowsDefault),
                (temp.path().join("Steam"), WindowsDefault),
                (
                    PathBuf::from(r"C:\Program Files (x86)\Steam"),
                    WindowsDefault
                ),
                (PathBuf::from(r"C:\Program Files\Steam"), WindowsDefault),
            ]
        );
        // Only probe the temporary roots, never the real Program Files directories.
        let found = discover_in(candidates.into_iter().take(4));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].root, root);
        assert_eq!(found[0].kind, WindowsRegistry);
    }

    #[test]
    fn direct_nonzero_shard_does_not_require_a_sibling() {
        let temp = tempdir().unwrap();
        let dir = temp.path().join("appcache").join("appinfo");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("appinfo_02.vdf");
        fs::write(&file, fixture(2, &[87])).unwrap();
        let installation = resolve_steam_installation(Some(&file)).unwrap();
        assert_eq!(installation.root, temp.path());
        assert_eq!(installation.appinfo_dir, dir);
    }

    #[test]
    fn discovers_monolithic_files_and_prefers_shards_after_migration() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let cache = root.join("appcache");
        let dir = cache.join("appinfo");
        let file = cache.join("appinfo.vdf");
        fs::create_dir_all(&dir).unwrap();
        let candidates = || [(root.to_owned(), SteamInstallKind::Native)];
        for magic in [smf_vdf::MAGIC_V40, smf_vdf::MAGIC_V41] {
            fs::write(&file, magic.to_le_bytes()).unwrap();
            let found = discover_in(candidates());
            assert_eq!(found[0].appinfo_path, file);
            for path in [root, &cache, &file, &dir] {
                let install = resolve_steam_installation(Some(path)).unwrap();
                assert_eq!(install.appinfo_version, AppInfoVersion::from_magic(magic));
                assert_eq!(install.appinfo_path, file);
                assert_eq!(install.appinfo_dir, cache);
                assert_eq!(install.root, root);
                assert_eq!(
                    install.libraryfolders_vdf,
                    root.join("steamapps").join("libraryfolders.vdf")
                );
                assert_eq!(install.librarycache_dir, cache.join("librarycache"));
            }
        }
        let shard = dir.join("appinfo_02.vdf");
        fs::write(&shard, fixture(2, &[87])).unwrap();
        assert_eq!(discover_in(candidates())[0].appinfo_path, dir);
        for path in [root, &cache, &file, &dir, &shard] {
            let install = resolve_steam_installation(Some(path)).unwrap();
            assert_eq!(install.appinfo_version, AppInfoVersion::V42);
            assert_eq!(install.appinfo_path, dir);
            assert_eq!(install.root, root);
        }
    }
}
