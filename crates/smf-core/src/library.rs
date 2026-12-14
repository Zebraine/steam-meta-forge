use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{CoreError, TextVdfNode, parse_text_vdf};

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct LibraryFolder {
    pub id: String,
    pub path: PathBuf,
    pub label: String,
    pub apps: BTreeMap<u32, u64>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SteamLibraryIndex {
    pub folders: Vec<LibraryFolder>,
}

impl SteamLibraryIndex {
    pub fn from_vdf_str(content: &str) -> Result<Self, CoreError> {
        let doc = parse_text_vdf(content)?;
        let entries = doc
            .get_ignore_ascii_case("libraryfolders")
            .and_then(TextVdfNode::as_map)
            .ok_or_else(|| CoreError::InvalidTextVdf("expected a libraryfolders block".into()))?;
        let mut folders = Vec::new();
        for (id, node) in entries {
            // Non-numeric keys can contain Steam's library-wide metadata.
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let path = node
                .get_ignore_ascii_case("path")
                .and_then(TextVdfNode::as_str)
                .filter(|p| !p.is_empty() && !p.contains('\0'))
                .ok_or_else(|| {
                    CoreError::InvalidTextVdf(format!("invalid path in library {id}"))
                })?;
            let label = node
                .get_ignore_ascii_case("label")
                .and_then(TextVdfNode::as_str)
                .unwrap_or_default();
            let mut apps = BTreeMap::new();
            if let Some(block) = node.get_ignore_ascii_case("apps") {
                let pairs = block.as_map().ok_or_else(|| {
                    CoreError::InvalidTextVdf(format!("expected an apps block in library {id}"))
                })?;
                for (key, value) in pairs {
                    let appid = key.parse().map_err(|_| {
                        CoreError::InvalidTextVdf(format!("invalid app ID {key:?} in library {id}"))
                    })?;
                    let size = value.as_str().and_then(|s| s.parse().ok()).ok_or_else(|| {
                        CoreError::InvalidTextVdf(format!(
                            "invalid size for app {key} in library {id}"
                        ))
                    })?;
                    apps.insert(appid, size);
                }
            }
            folders.push(LibraryFolder {
                id: id.clone(),
                path: PathBuf::from(path),
                label: label.to_owned(),
                apps,
            });
        }
        Ok(Self { folders })
    }

    pub fn load_from_file(path: &Path) -> Result<Self, CoreError> {
        Self::from_vdf_str(&fs::read_to_string(path)?)
    }

    pub fn load_optional_from_steam_root(steam_root: &Path) -> Result<Self, CoreError> {
        Self::load_optional_from_file(&steam_root.join("steamapps").join("libraryfolders.vdf"))
    }

    pub(crate) fn load_optional_from_file(path: &Path) -> Result<Self, CoreError> {
        match Self::load_from_file(path) {
            Err(CoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            result => result,
        }
    }

    pub fn is_installed(&self, appid: u32) -> bool {
        self.install_folder_for_app(appid).is_some()
    }

    pub fn size_on_disk(&self, appid: u32) -> Option<u64> {
        self.folders
            .iter()
            .find_map(|folder| folder.apps.get(&appid).copied())
    }

    pub fn install_folder_for_app(&self, appid: u32) -> Option<&LibraryFolder> {
        self.folders
            .iter()
            .find(|folder| folder.apps.contains_key(&appid))
    }

    pub fn installed_app_ids(&self) -> BTreeSet<u32> {
        self.folders
            .iter()
            .flat_map(|f| f.apps.keys().copied())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn indexes_multiple_libraries_and_preserves_zero_and_large_sizes() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("steamapps").join("libraryfolders.vdf");
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#""LibraryFolders" {
            StatsUpdated 1
            "0" { "path" "D:\\Games" "label" "SSD" apps { "17" "12345678901" "8" "0" } }
            "2" { path "/games 二" apps { 42 987 17 23 } }
            "3" { path /empty }
        }"#,
        )
        .unwrap();
        let index = SteamLibraryIndex::load_optional_from_steam_root(temp.path()).unwrap();
        assert_eq!(index.folders.len(), 3);
        assert_eq!(index.folders[0].path, Path::new(r"D:\Games"));
        assert_eq!(index.folders[0].label, "SSD");
        assert_eq!(index.folders[1].label, "");
        assert_eq!(
            index.install_folder_for_app(42).unwrap().path,
            Path::new("/games 二")
        );
        assert_eq!(index.installed_app_ids(), BTreeSet::from([8, 17, 42]));
        assert!(index.is_installed(8));
        assert_eq!(index.size_on_disk(8), Some(0));
        assert_eq!(index.size_on_disk(17), Some(12345678901));
        assert!(!index.is_installed(0));
        assert_eq!(index.size_on_disk(0), None);
        assert_eq!(index.install_folder_for_app(0), None);
    }

    #[test]
    fn only_missing_optional_files_are_ignored() {
        let temp = tempdir().unwrap();
        let load = || SteamLibraryIndex::load_optional_from_steam_root(temp.path());
        assert_eq!(load().unwrap(), SteamLibraryIndex::default());
        let path = temp.path().join("steamapps").join("libraryfolders.vdf");
        assert!(SteamLibraryIndex::load_from_file(&path).is_err());
        fs::create_dir(path.parent().unwrap()).unwrap();
        for invalid in [
            "",
            "broken {}",
            "libraryfolders {",
            "libraryfolders { 0 {} }",
            "libraryfolders { 0 { path /a apps { 5 -1 } } }",
            "libraryfolders { 0 { path /a apps { bad 1 } } }",
        ] {
            fs::write(&path, invalid).unwrap();
            assert!(
                matches!(load(), Err(CoreError::InvalidTextVdf(_))),
                "{invalid}"
            );
        }
    }
}
