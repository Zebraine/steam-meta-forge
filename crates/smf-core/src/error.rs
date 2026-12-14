use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error(transparent)]
    Vdf(#[from] smf_vdf::VdfError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("Steam is running (PIDs: {pids:?})")]
    SteamRunning { pids: Vec<u32> },
    #[error("invalid patch: {0}")]
    InvalidPatch(String),
    #[error("unsupported patch schema version {version}")]
    UnsupportedPatchSchema { version: u32 },
    #[error("backup shard {shard:02x} is corrupt: {reason}")]
    BackupCorrupted { shard: u8, reason: String },
    #[error("backup not found at {}", .0.display())]
    BackupNotFound(PathBuf),
    #[error("Steam appinfo directory not found")]
    SteamNotFound,
}
