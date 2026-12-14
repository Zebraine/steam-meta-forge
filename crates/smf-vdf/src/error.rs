use std::{io, path::PathBuf, str::Utf8Error};

use thiserror::Error;

use crate::AppInfoVersion;

#[derive(Debug, Error)]
pub enum VdfError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("no AppInfo source in {}", .0.display())]
    SourceNotFound(PathBuf),
    #[error("invalid AppInfo magic {0:#010x}")]
    InvalidMagic(u32),
    #[error("unsupported AppInfo version {version:?}")]
    UnsupportedVersion { version: AppInfoVersion },
    #[error("unexpected end of VDF data")]
    Truncated,
    #[error("{0} trailing bytes")]
    TrailingBytes(usize),
    #[error("invalid UTF-8 in a key: {0}")]
    InvalidUtf8(#[from] Utf8Error),
    #[error("string table index {0} out of range")]
    InvalidStringIndex(u32),
    #[error("embedded NUL in a VDF string")]
    EmbeddedNul,
    #[error("unknown Binary VDF type {0:#04x}")]
    UnknownType(u8),
    #[error("VDF nesting limit exceeded")]
    DepthLimitExceeded,
    #[error("empty VDF path")]
    EmptyPath,
    #[error("expected a map at key {key:?}")]
    ExpectedMap { key: String },
    #[error("value exceeds the 32-bit VDF size limit")]
    SizeOverflow,
    #[error("cannot allocate the shard data block: {0}")]
    Allocation(#[from] std::collections::TryReserveError),
    #[error("invalid v42 shard: {0}")]
    InvalidShard(&'static str),
    #[error("invalid monolithic AppInfo: {0}")]
    InvalidMonolithic(&'static str),
    #[error("duplicate AppID {appid} in monolithic AppInfo")]
    DuplicateAppId { appid: u32 },
    #[error("shard header CRC-32 mismatch")]
    HeaderCrcMismatch,
    #[error("shard index and strings CRC-32 mismatch")]
    IndexAndStringsCrcMismatch,
    #[error("invalid data range for app {appid}")]
    InvalidDataRange { appid: u32 },
    #[error("Binary VDF SHA-1 mismatch for app {appid}")]
    Sha1Mismatch { appid: u32 },
    #[error("app {appid} not found in shard")]
    AppNotFound { appid: u32 },
}

pub(crate) fn size32(size: usize) -> Result<u32, VdfError> {
    u32::try_from(size).map_err(|_| VdfError::SizeOverflow)
}
