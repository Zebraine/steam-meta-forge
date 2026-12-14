pub mod apply;
pub mod assets;
pub mod backup;
pub mod catalog;
pub mod diff;
pub mod error;
pub mod library;
pub mod metadata;
pub mod patch;
pub mod process;
pub mod profile;
pub mod steam_path;
pub mod text_vdf;
pub mod workspace;

pub use apply::{ApplyOptions, ApplyReport, apply_patches, atomic_write};
pub use assets::{AppArtwork, resolve_app_artwork, resolve_app_icon};
pub use backup::{
    BackupManifest, BackupShardRecord, RestoreReport, create_backup, list_backups, restore_backup,
};
pub use catalog::{AppCatalog, AppCatalogEntry, CatalogFilter, CatalogSort, PatchState};
pub use diff::{AppPlan, ApplyPlan, FieldChange, ShardPlan, diff_vdf, plan_apply};
pub use error::CoreError;
pub use library::{LibraryFolder, SteamLibraryIndex};
pub use metadata::{
    AppMetadataView, LaunchEntry, apply_launch_entries, extract_launch_entries, extract_metadata,
};
pub use patch::{AppPatch, PATCH_SCHEMA_VERSION, PatchOp, PatchSet, PatchValue, apply_app_patch};
pub use process::{detect_running_steam_pids, is_steam_process};
pub use profile::{AppConfigState, ProfileStore, ProfileSummary, validate_profile_id};
pub use smf_vdf::{V42Store, VdfMap, VdfValue};
pub use steam_path::{
    SteamInstallKind, SteamInstallation, discover_steam_installations, resolve_appinfo_dir,
    resolve_steam_installation,
};
pub use text_vdf::{TextVdfNode, parse_text_vdf};
pub use workspace::{AppDetail, SmfWorkspace};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests;
