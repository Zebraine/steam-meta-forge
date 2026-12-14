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
    // Expand short relative overrides only for root inference, preserving symlink spelling.
    let mut root = if appinfo_dir.is_relative()
        && !appinfo_dir.ends_with("appcache/appinfo")
        && !appinfo_dir.ends_with("appcache")
    {
        std::path::absolute(&appinfo_dir)?
    } else {
        appinfo_dir.clone()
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
    Ok(SteamInstallation {
        libraryfolders_vdf: root.join("steamapps/libraryfolders.vdf"),
        librarycache_dir: root.join("appcache/librarycache"),
        root,
        appinfo_path,
        appinfo_version,
        appinfo_dir,
        kind,
    })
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
                    root.join("steamapps/libraryfolders.vdf")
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
