use std::path::{Path, PathBuf};

use serde::Serialize;
use smf_vdf::{AppInfoSource, AppInfoVersion, VdfError, detect_appinfo_source};

use crate::CoreError;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct SteamInstallation {
    pub root: PathBuf,
    pub appinfo_dir: PathBuf,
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

#[cfg(any(target_os = "linux", test))]
fn find_installation(
    roots: impl IntoIterator<Item = PathBuf>,
) -> Result<SteamInstallation, CoreError> {
    for root in roots {
        if let Ok(appinfo_dir) = resolve_source(&root.join("appcache/appinfo")) {
            return Ok(SteamInstallation { root, appinfo_dir });
        }
    }
    Err(CoreError::SteamNotFound)
}

pub fn resolve_appinfo_dir(override_path: Option<&Path>) -> Result<PathBuf, CoreError> {
    if let Some(path) = override_path {
        return match resolve_source(path) {
            Err(CoreError::SteamNotFound) if path.is_dir() => {
                resolve_source(&path.join("appcache/appinfo"))
            }
            result => result,
        };
    }
    #[cfg(target_os = "linux")]
    {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or(CoreError::SteamNotFound)?);
        let installation = find_installation([
            home.join(".local/share/Steam"),
            home.join(".steam/steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ])?;
        Ok(installation.appinfo_dir)
    }
    #[cfg(not(target_os = "linux"))]
    Err(CoreError::SteamNotFound)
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
        assert!(matches!(
            find_installation([missing.clone()]),
            Err(CoreError::SteamNotFound)
        ));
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
            }
        }
        let found = find_installation([missing, second.clone(), first]).unwrap();
        assert_eq!(found.root, second);
        assert_eq!(found.appinfo_dir, second.join("appcache/appinfo"));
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
