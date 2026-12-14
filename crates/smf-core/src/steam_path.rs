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
    WindowsDefault,
    Custom,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct SteamInstallation {
    pub root: PathBuf,
    pub appinfo_dir: PathBuf,
    pub libraryfolders_vdf: PathBuf,
    pub librarycache_dir: PathBuf,
    pub kind: SteamInstallKind,
}

impl SteamInstallation {
    fn new(root: PathBuf, appinfo_dir: PathBuf, kind: SteamInstallKind) -> Self {
        Self {
            libraryfolders_vdf: root.join("steamapps/libraryfolders.vdf"),
            librarycache_dir: root.join("appcache/librarycache"),
            root,
            appinfo_dir,
            kind,
        }
    }
}

fn resolve_source(path: &Path) -> Result<PathBuf, CoreError> {
    match detect_appinfo_source(path) {
        Ok(AppInfoSource::V42ShardDir(dir)) => Ok(dir),
        Ok(AppInfoSource::V42SingleShard(file)) => {
            let parent = file.parent().unwrap_or(Path::new(""));
            Ok(if parent.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                parent.to_owned()
            })
        }
        Ok(AppInfoSource::V40Monolithic(_)) => Err(VdfError::UnsupportedVersion {
            version: AppInfoVersion::V40,
        }
        .into()),
        Ok(AppInfoSource::V41Monolithic(_)) => Err(VdfError::UnsupportedVersion {
            version: AppInfoVersion::V41,
        }
        .into()),
        Err(VdfError::SourceNotFound(_)) => Err(CoreError::SteamNotFound),
        Err(VdfError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(CoreError::SteamNotFound)
        }
        Err(e) => Err(e.into()),
    }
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
        home.join("Library/Application Support/Steam"),
        SteamInstallKind::MacOsDefault,
    )]
}

#[cfg(any(target_os = "windows", test))]
fn windows_candidates(
    program_files: impl IntoIterator<Item = PathBuf>,
) -> Vec<(PathBuf, SteamInstallKind)> {
    program_files
        .into_iter()
        .map(|base| base.join("Steam"))
        .chain([
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"C:\Program Files\Steam"),
        ])
        .map(|root| (root, SteamInstallKind::WindowsDefault))
        .collect()
}

fn discover_in(
    candidates: impl IntoIterator<Item = (PathBuf, SteamInstallKind)>,
) -> Vec<SteamInstallation> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter_map(|(root, kind)| {
            let appinfo_dir = resolve_source(&root.join("appcache/appinfo")).ok()?;
            let key = fs::canonicalize(&appinfo_dir).unwrap_or_else(|_| appinfo_dir.clone());
            seen.insert(key)
                .then(|| SteamInstallation::new(root, appinfo_dir, kind))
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
    let candidates = windows_candidates(
        ["ProgramFiles(x86)", "ProgramFiles"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from),
    );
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
    let dir = match resolve_source(path) {
        Err(CoreError::SteamNotFound) if path.is_dir() => {
            resolve_source(&path.join("appcache/appinfo"))?
        }
        result => result?,
    };
    // A bare shard filename resolves to ".". Expand that shorthand for root
    // inference only, keeping the legacy appinfo_dir and symlink spelling.
    let mut root = if dir.is_relative() && !dir.ends_with("appcache/appinfo") {
        std::path::absolute(&dir).unwrap_or_else(|_| dir.clone())
    } else {
        dir.clone()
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
    Ok(SteamInstallation::new(root, dir, SteamInstallKind::Custom))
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
            let dir = root.join("appcache/appinfo");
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
                    root.join("appcache/librarycache")
                );
                assert_eq!(
                    installation.libraryfolders_vdf,
                    root.join("steamapps/libraryfolders.vdf")
                );
                assert_eq!(installation.kind, SteamInstallKind::Custom);
            }
        }
        let found = discover_in([missing, second.clone(), first].map(candidate));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].root, second);
        assert_eq!(found[0].appinfo_dir, second.join("appcache/appinfo"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_discovery_keeps_first_alias_and_finds_sandboxed_clients() {
        let temp = tempdir().unwrap();
        let candidates = linux_candidates(temp.path());
        for index in [0, 2, 3] {
            let dir = candidates[index].0.join("appcache/appinfo");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("appinfo_00.vdf"), fixture(0, &[286])).unwrap();
        }
        let alias = temp.path().join(".steam/steam");
        fs::create_dir(alias.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&candidates[0].0, &alias).unwrap();
        let found = discover_in(candidates);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].root, temp.path().join(".local/share/Steam"));
        assert_eq!(found[0].kind, SteamInstallKind::Native);
        assert_eq!(found[1].kind, SteamInstallKind::Flatpak);
        assert_eq!(found[2].kind, SteamInstallKind::Snap);
    }

    #[test]
    fn macos_candidate_finds_the_application_support_tree() {
        let temp = tempdir().unwrap();
        let root = temp.path().join("Library/Application Support/Steam");
        let dir = root.join("appcache/appinfo");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("appinfo_00.vdf"), fixture(0, &[286])).unwrap();
        let found = discover_in(macos_candidates(temp.path()));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].root, root);
        assert_eq!(found[0].kind, SteamInstallKind::MacOsDefault);
    }

    #[test]
    fn windows_candidates_include_configured_and_default_program_files() {
        let temp = tempdir().unwrap();
        let candidates = windows_candidates([temp.path().to_owned()]);
        assert_eq!(candidates[0].0, temp.path().join("Steam"));
        assert_eq!(candidates[1].0, Path::new(r"C:\Program Files (x86)\Steam"));
        assert_eq!(candidates[2].0, Path::new(r"C:\Program Files\Steam"));
        assert!(
            candidates
                .iter()
                .all(|(_, k)| *k == SteamInstallKind::WindowsDefault)
        );
    }

    #[test]
    fn direct_nonzero_shard_does_not_require_a_sibling() {
        let temp = tempdir().unwrap();
        let dir = temp.path().join("appcache/appinfo");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("appinfo_02.vdf");
        fs::write(&file, fixture(2, &[87])).unwrap();
        let installation = resolve_steam_installation(Some(&file)).unwrap();
        assert_eq!(installation.root, temp.path());
        assert_eq!(installation.appinfo_dir, dir);
    }

    #[test]
    fn reports_legacy_file_versions() {
        let temp = tempdir().unwrap();
        let file = temp.path().join("appinfo.vdf");
        fs::write(&file, smf_vdf::MAGIC_V41.to_le_bytes()).unwrap();
        assert!(matches!(
            resolve_appinfo_dir(Some(temp.path())),
            Err(CoreError::Vdf(VdfError::UnsupportedVersion {
                version: AppInfoVersion::V41
            }))
        ));
    }
}
