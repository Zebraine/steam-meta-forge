use std::{
    fs::File,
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
    if path.is_dir() {
        for dir in [path.to_owned(), path.join("appinfo")] {
            if dir.join("appinfo_00.vdf").is_file() {
                return Ok(AppInfoSource::V42ShardDir(dir));
            }
        }
        let file = path.join("appinfo.vdf");
        if !file.is_file() {
            return Err(VdfError::SourceNotFound(path.to_owned()));
        }
        detect_file(&file)
    } else {
        detect_file(path)
    }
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
