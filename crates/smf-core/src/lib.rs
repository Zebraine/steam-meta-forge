pub mod apply;
pub mod backup;
pub mod diff;
pub mod error;
pub mod metadata;
pub mod patch;
pub mod process;
pub mod steam_path;

pub use apply::{ApplyOptions, ApplyReport, apply_patches, atomic_write};
pub use backup::{
    BackupManifest, BackupShardRecord, RestoreReport, create_backup, list_backups, restore_backup,
};
pub use diff::{AppPlan, ApplyPlan, FieldChange, ShardPlan, diff_vdf, plan_apply};
pub use error::CoreError;
pub use metadata::{
    AppMetadataView, LaunchEntry, apply_launch_entries, extract_launch_entries, extract_metadata,
};
pub use patch::{AppPatch, PATCH_SCHEMA_VERSION, PatchOp, PatchSet, PatchValue, apply_app_patch};
pub use process::{detect_running_steam_pids, is_steam_process};
pub use smf_vdf::{V42Store, VdfMap, VdfValue};
pub use steam_path::{SteamInstallation, resolve_appinfo_dir};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests;
