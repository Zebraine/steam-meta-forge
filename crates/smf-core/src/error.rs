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
    #[error("invalid AppInfo backup: {0}")]
    InvalidBackup(String),
    #[error("AppInfo format mismatch: expected {expected:?}, found {found:?}")]
    AppInfoVersionMismatch {
        expected: smf_vdf::AppInfoVersion,
        found: smf_vdf::AppInfoVersion,
    },
    #[error("backup not found at {}", .0.display())]
    BackupNotFound(PathBuf),
    #[error("Steam appinfo cache not found")]
    SteamNotFound,
    #[error("Steam account not found: {0}")]
    SteamAccountNotFound(String),
    #[error("invalid artwork: {0}")]
    InvalidArtwork(String),
    #[error("invalid artwork image: {0}")]
    Image(#[from] image::ImageError),
    #[error("profile bundle: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("invalid text VDF: {0}")]
    InvalidTextVdf(String),
    #[error("invalid profile ID: {0:?}")]
    InvalidProfileId(String),
    #[error("profile not found: {0}")]
    ProfileNotFound(String),
    #[error("profile already exists: {0}")]
    ProfileAlreadyExists(String),
    #[error("cannot delete profile: {0}")]
    CannotDeleteProfile(String),
    #[error("unsupported config schema version {version}")]
    UnsupportedConfigSchema { version: u32 },
    #[error("invalid setting: {0}")]
    InvalidSetting(String),
    #[error("invalid backup ID: {0:?}")]
    InvalidBackupId(String),
}
