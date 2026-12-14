use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::VdfError;

pub const MAGIC_V40: u32 = 0x0756_4428;
pub const MAGIC_V41: u32 = 0x0756_4429;
pub const MAGIC_V42: u32 = 0x0756_442A;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppInfoVersion {
    V40,
    V41,
    V42,
    Unknown(u32),
}

impl AppInfoVersion {
    pub const fn from_magic(magic: u32) -> Self {
        match magic {
            MAGIC_V40 => Self::V40,
            MAGIC_V41 => Self::V41,
            MAGIC_V42 => Self::V42,
            other => Self::Unknown(other),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppInfoSource {
    V42ShardDir(PathBuf),
    V42SingleShard(PathBuf),
    V41Monolithic(PathBuf),
    V40Monolithic(PathBuf),
}

pub fn detect_appinfo_source(path: &Path) -> Result<AppInfoSource, VdfError> {
    if !path.is_dir() {
        return detect_file(path);
    }
    // Check all shard locations before falling back to a legacy cache file.
    let cache = path.join("appcache");
    for dir in [path.to_owned(), path.join("appinfo"), cache.join("appinfo")] {
        if dir.is_dir() && has_shards(&dir)? {
            return Ok(AppInfoSource::V42ShardDir(dir));
        }
    }
    for file in [path.join("appinfo.vdf"), cache.join("appinfo.vdf")] {
        if file.is_file() {
            return detect_file(&file);
        }
    }
    Err(VdfError::SourceNotFound(path.to_owned()))
}

fn has_shards(dir: &Path) -> Result<bool, VdfError> {
    if dir.join("appinfo_00.vdf").is_file() {
        return Ok(true);
    }
    // Sparse stores may contain only nonzero shards.
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(index) = name
            .to_str()
            .and_then(|s| s.strip_prefix("appinfo_"))
            .and_then(|s| s.strip_suffix(".vdf"))
            && index.len() == 2
            && index
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && entry.path().is_file()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn detect_file(path: &Path) -> Result<AppInfoSource, VdfError> {
    let mut magic = [0; 4];
    File::open(path)?.read_exact(&mut magic)?;
    Ok(
        match AppInfoVersion::from_magic(u32::from_le_bytes(magic)) {
            AppInfoVersion::V42 => AppInfoSource::V42SingleShard(path.to_owned()),
            AppInfoVersion::V41 => AppInfoSource::V41Monolithic(path.to_owned()),
            AppInfoVersion::V40 => AppInfoSource::V40Monolithic(path.to_owned()),
            AppInfoVersion::Unknown(magic) => return Err(VdfError::InvalidMagic(magic)),
        },
    )
}
