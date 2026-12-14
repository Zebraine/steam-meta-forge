use std::{io, path::Path};

use serde::Serialize;

use crate::{
    AppEntryInfo, AppInfoSource, AppInfoVersion, MonolithicStore, V42Store, VdfError, VdfMap,
    detect_appinfo_source,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AppInfoEntryContext {
    pub info: AppEntryInfo,
    pub shard: Option<u8>,
}

impl AppInfoEntryContext {
    fn in_shard(info: AppEntryInfo, index: u8) -> Self {
        Self {
            info,
            shard: Some(index),
        }
    }
}

#[derive(Clone, Debug)]
pub enum AppInfoStore {
    V42(V42Store),
    Monolithic(MonolithicStore),
}

impl AppInfoStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, VdfError> {
        match detect_appinfo_source(path.as_ref())? {
            AppInfoSource::V42ShardDir(dir) => Ok(Self::V42(V42Store::open(dir)?)),
            AppInfoSource::V42SingleShard(file) => {
                let dir = file
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                Ok(Self::V42(V42Store::open(dir)?))
            }
            AppInfoSource::V40Monolithic(file) | AppInfoSource::V41Monolithic(file) => {
                Ok(Self::Monolithic(MonolithicStore::open(file)?))
            }
        }
    }

    pub fn version(&self) -> AppInfoVersion {
        match self {
            Self::V42(_) => AppInfoVersion::V42,
            Self::Monolithic(store) => store.version(),
        }
    }

    pub fn is_sharded(&self) -> bool {
        matches!(self, Self::V42(_))
    }

    pub fn location(&self) -> &Path {
        match self {
            Self::V42(store) => store.dir(),
            Self::Monolithic(store) => store.path(),
        }
    }

    pub fn v42(&self) -> Option<&V42Store> {
        match self {
            Self::V42(store) => Some(store),
            Self::Monolithic(_) => None,
        }
    }

    pub fn monolithic(&self) -> Option<&MonolithicStore> {
        match self {
            Self::V42(_) => None,
            Self::Monolithic(store) => Some(store),
        }
    }

    pub fn list_app_ids(&self) -> Result<Vec<u32>, VdfError> {
        match self {
            Self::V42(store) => store.list_app_ids(),
            Self::Monolithic(store) => store.list_app_ids(),
        }
    }

    pub fn load_app(&self, appid: u32) -> Result<Option<(AppEntryInfo, VdfMap)>, VdfError> {
        match self {
            Self::V42(store) => match store.load_app(appid) {
                // A sparse cache can lack the entire shard for this ID.
                Err(VdfError::Io(err)) if err.kind() == io::ErrorKind::NotFound => Ok(None),
                result => result,
            },
            Self::Monolithic(store) => store.load_app(appid),
        }
    }

    pub fn for_each_app(
        &self,
        mut f: impl FnMut(AppInfoEntryContext, VdfMap) -> Result<(), VdfError>,
    ) -> Result<(), VdfError> {
        match self {
            Self::V42(store) => {
                store.for_each_in_range(0..=u8::MAX, |info, index, map| {
                    f(AppInfoEntryContext::in_shard(info, index), map)
                })?;
            }
            Self::Monolithic(store) => {
                let source = store.load()?;
                for entry in source.entries() {
                    let context = AppInfoEntryContext {
                        info: entry.info(),
                        shard: None,
                    };
                    f(context, source.decode(entry)?)?;
                }
            }
        }
        Ok(())
    }

    pub fn map_apps_parallel<T, F>(&self, map_app: F) -> Result<Vec<T>, VdfError>
    where
        T: Send,
        F: Fn(AppInfoEntryContext, VdfMap) -> Result<T, VdfError> + Sync,
    {
        match self {
            Self::V42(store) => store.map_apps_parallel(|info, index, map| {
                map_app(AppInfoEntryContext::in_shard(info, index), map)
            }),
            Self::Monolithic(_) => {
                let mut apps = Vec::new();
                self.for_each_app(|context, map| {
                    apps.push(map_app(context, map)?);
                    Ok(())
                })?;
                Ok(apps)
            }
        }
    }
}
