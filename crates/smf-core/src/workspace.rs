use std::path::{Path, PathBuf};

use serde::Serialize;
use smf_vdf::{AppInfoStore, AppInfoVersion, shard_index_for_app};

use crate::{
    AppArtwork, AppCatalog, AppMetadataView, AppPatch, ApplyOptions, ApplyPlan, ApplyReport,
    ArtworkPlannedChange, BackupManifest, CoreError, CustomGridArtwork, FieldChange, PatchSet,
    ProfileStore, RestoreReport, SteamAccount, SteamInstallation, SteamLibraryIndex, VdfMap,
    apply::apply_with_artwork,
    artwork::ArtworkPreview,
    backup::restore_verified,
    diff::{ArtworkContext, plan_metadata},
    diff_vdf, extract_metadata, list_backups,
    patch::patched_vdf,
    resolve_app_artwork, resolve_steam_account,
};

#[derive(Serialize, Clone, Debug)]
pub struct AppDetail {
    pub appid: u32,
    pub shard: Option<u8>,
    pub version: AppInfoVersion,
    pub metadata: AppMetadataView,
    pub effective_metadata: AppMetadataView,
    pub artwork: AppArtwork,
    pub official_artwork: AppArtwork,
    pub custom_grid: CustomGridArtwork,
    pub active_account: Option<SteamAccount>,
    pub pending_artwork_changes: Vec<ArtworkPlannedChange>,
    pub installed: bool,
    pub install_folder: Option<PathBuf>,
    pub size_on_disk: Option<u64>,
    pub raw_vdf: VdfMap,
    pub effective_vdf: VdfMap,
    pub patch: Option<AppPatch>,
    pub pending_changes: Vec<FieldChange>,
}

#[derive(Clone, Debug)]
pub struct SmfWorkspace {
    pub installation: SteamInstallation,
    pub store: AppInfoStore,
    pub library: SteamLibraryIndex,
    pub profiles: ProfileStore,
    pub backups_dir: PathBuf,
    pub preferred_languages: Vec<String>,
}

impl SmfWorkspace {
    pub fn open(
        installation: SteamInstallation,
        config_root: impl AsRef<Path>,
        backups_dir: impl AsRef<Path>,
    ) -> Result<Self, CoreError> {
        let store = AppInfoStore::open(&installation.appinfo_path)?;
        let library = SteamLibraryIndex::load_optional_from_file(&installation.libraryfolders_vdf)?;
        let profiles = ProfileStore::open(config_root)?;
        let state = profiles.ensure_initialized()?;
        Ok(Self {
            installation,
            store,
            library,
            profiles,
            backups_dir: backups_dir.as_ref().to_owned(),
            preferred_languages: state.preferred_languages,
        })
    }

    fn languages(&self) -> Vec<&str> {
        self.preferred_languages
            .iter()
            .map(String::as_str)
            .collect()
    }

    pub fn active_account(&self) -> Result<Option<SteamAccount>, CoreError> {
        let state = self.profiles.load_state()?;
        resolve_steam_account(&self.installation.root, state.steam_account_id.as_deref())
    }

    pub fn load_catalog(&self, patches: &PatchSet) -> Result<AppCatalog, CoreError> {
        // Patch and AppInfo errors take precedence over account lookup errors.
        let (grid_dir, account_status) = match self.active_account() {
            Ok(account) => (account.map(|a| a.grid_dir), Ok(())),
            Err(err) => (None, Err(err)),
        };
        let catalog = AppCatalog::load_store_with_context(
            &self.store,
            patches,
            Some(&self.library),
            Some(&self.installation.librarycache_dir),
            &self.languages(),
            Some(self.profiles.artwork_store()),
            grid_dir,
        )?;
        account_status?;
        Ok(catalog)
    }

    pub fn load_app_detail(
        &self,
        appid: u32,
        patches: &PatchSet,
    ) -> Result<Option<AppDetail>, CoreError> {
        patches.validate()?;
        let Some((_, raw_vdf)) = self.store.load_app(appid)? else {
            return Ok(None);
        };
        let patch = patches.apps.get(&appid);
        let updated = match patch {
            Some(patch) => patched_vdf(&raw_vdf, patch)?,
            None => None,
        };
        let metadata = extract_metadata(appid, &raw_vdf);
        let (effective_vdf, effective_metadata, pending_changes) = match updated {
            Some(vdf) => {
                let effective = extract_metadata(appid, &vdf);
                let changes = diff_vdf(&raw_vdf, &vdf);
                (vdf, effective, changes)
            }
            None => (raw_vdf.clone(), metadata.clone(), Vec::new()),
        };
        let official = resolve_app_artwork(
            &self.installation.librarycache_dir,
            appid,
            &effective_vdf,
            &self.languages(),
        );
        let preview = ArtworkPreview::resolve(
            appid,
            official,
            &self.installation.librarycache_dir,
            effective_metadata.icon.as_deref(),
            self.active_account()?,
            patch,
            Some(&self.profiles.artwork_store()),
        )?;
        let folder = self.library.install_folder_for_app(appid);
        Ok(Some(AppDetail {
            appid,
            shard: self.store.is_sharded().then(|| shard_index_for_app(appid)),
            version: self.store.version(),
            metadata,
            effective_metadata,
            artwork: preview.artwork,
            official_artwork: preview.official_artwork,
            custom_grid: preview.custom_grid,
            active_account: preview.active_account,
            pending_artwork_changes: preview.pending_artwork_changes,
            installed: folder.is_some(),
            install_folder: folder.map(|f| f.path.clone()),
            size_on_disk: folder.and_then(|f| f.apps.get(&appid).copied()),
            raw_vdf,
            effective_vdf,
            patch: patch.cloned(),
            pending_changes,
        }))
    }

    fn artwork_context(&self, patches: &PatchSet) -> Result<Option<ArtworkContext<'_>>, CoreError> {
        if !patches.has_enabled_artwork() {
            return Ok(None);
        }
        let account = if patches.has_enabled_grid_artwork() {
            Some(self.active_account()?.ok_or_else(|| {
                CoreError::SteamAccountNotFound("grid artwork requires a Steam user account".into())
            })?)
        } else {
            None
        };
        Ok(Some(ArtworkContext {
            account,
            librarycache_dir: &self.installation.librarycache_dir,
            assets: self.profiles.artwork_store(),
        }))
    }

    pub fn plan_apply(&self, patches: &PatchSet) -> Result<ApplyPlan, CoreError> {
        plan_metadata(&self.store, patches)?
            .finish(patches, self.artwork_context(patches)?.as_ref())
    }

    pub fn apply_patches(
        &self,
        patches: &PatchSet,
        options: &ApplyOptions,
    ) -> Result<ApplyReport, CoreError> {
        apply_with_artwork(
            &self.store,
            patches,
            Some(&self.backups_dir),
            options,
            self.artwork_context(patches)?,
        )
    }

    pub fn list_backups(&self) -> Result<Vec<BackupManifest>, CoreError> {
        list_backups(&self.backups_dir)
    }

    pub fn restore_backup(&self, backup_id: &str, force: bool) -> Result<RestoreReport, CoreError> {
        if backup_id.is_empty()
            || !backup_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(CoreError::InvalidBackupId(backup_id.to_owned()));
        }
        let dir = self.backups_dir.join(backup_id);
        if dir.is_symlink() {
            return Err(CoreError::InvalidBackupId(backup_id.to_owned()));
        }
        restore_verified(
            &dir,
            self.store.location(),
            self.store.version(),
            Some(&self.installation),
            force,
        )
    }
}
