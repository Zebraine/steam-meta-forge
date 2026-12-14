mod app_paths;
pub mod apply;
pub mod artwork;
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
pub mod settings;
pub mod steam_path;
pub mod steam_users;
pub mod text_vdf;
pub mod workspace;

pub use app_paths::{default_backups_dir, default_config_dir};
pub use apply::{ApplyOptions, ApplyReport, apply_patches, apply_patches_store, atomic_write};
pub use artwork::{
    ArtworkFormat, ArtworkPatch, ArtworkPlannedChange, ArtworkPreview, ArtworkSlot,
    CustomGridArtwork, ManagedArtworkStore, plan_artwork_apply,
};
pub use assets::{AppArtwork, icon_target_path, resolve_app_artwork, resolve_app_icon};
pub use backup::{
    BackupArtworkRecord, BackupArtworkSlotRecord, BackupGridFileRecord, BackupIconRecord,
    BackupManifest, BackupMonolithicRecord, BackupShardRecord, RestoreReport, create_backup,
    create_monolithic_backup, list_backups, restore_backup, restore_backup_to_store,
};
pub use catalog::{
    AppCatalog, AppCatalogEntry, AppDlcInfo, CatalogFilter, CatalogSort, PatchState,
};
pub use diff::{
    AppPlan, ApplyPlan, FieldChange, ShardPlan, diff_vdf, plan_apply, plan_apply_store,
};
pub use error::CoreError;
pub use library::{LibraryFolder, SteamLibraryIndex};
pub use metadata::{
    AppMetadataView, LaunchEntry, apply_association_role, apply_launch_entries,
    extract_associations, extract_launch_entries, extract_metadata,
};
pub use patch::{AppPatch, PATCH_SCHEMA_VERSION, PatchOp, PatchSet, PatchValue, apply_app_patch};
pub use process::{detect_running_steam_pids, is_steam_process};
pub use profile::{
    AppConfigState, InterfaceSettings, ProfileStore, ProfileSummary, validate_profile_id,
};
pub use settings::{
    CustomThemeColors, ShortcutSettings, ThemeAppearance, ThemePreset, ThemeSettings, UiLanguage,
    normalize_hex_rgb, normalize_shortcut, parse_hex_rgb,
};
pub use smf_vdf::{
    AppInfoStore, AppInfoVersion, MonolithicAppInfo, MonolithicStore, V42Store, VdfMap, VdfValue,
};
pub use steam_path::{
    SteamInstallKind, SteamInstallation, discover_steam_installations, resolve_appinfo_dir,
    resolve_steam_installation,
};
pub use steam_users::{SteamAccount, discover_steam_accounts, resolve_steam_account};
pub use text_vdf::{TextVdfNode, parse_text_vdf};
pub use workspace::{AppDetail, SmfWorkspace};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests;
