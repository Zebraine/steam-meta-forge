use std::{
    io,
    path::{Path, PathBuf},
};

use serde::Serialize;
use smf_vdf::{VdfError, shard_index_for_app};

use crate::{
    AppArtwork, AppCatalog, AppMetadataView, AppPatch, ApplyOptions, ApplyPlan, ApplyReport,
    BackupManifest, CoreError, FieldChange, PatchSet, ProfileStore, RestoreReport,
    SteamInstallation, SteamLibraryIndex, V42Store, VdfMap, apply_patches, diff_vdf,
    extract_metadata, list_backups, patch::patched_vdf, plan_apply, resolve_app_artwork,
    restore_backup,
};

#[derive(Serialize, Clone, Debug)]
pub struct AppDetail {
    pub appid: u32,
    pub shard: u8,
    pub metadata: AppMetadataView,
    pub effective_metadata: AppMetadataView,
    pub artwork: AppArtwork,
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
    pub store: V42Store,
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
        let store = V42Store::open(&installation.appinfo_dir)?;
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

    pub fn load_catalog(&self, patches: &PatchSet) -> Result<AppCatalog, CoreError> {
        AppCatalog::load(
            &self.store,
            patches,
            Some(&self.library),
            Some(&self.installation.librarycache_dir),
            &self.languages(),
        )
    }

    pub fn load_app_detail(
        &self,
        appid: u32,
        patches: &PatchSet,
    ) -> Result<Option<AppDetail>, CoreError> {
        patches.validate()?;
        let raw_vdf = match self.store.load_app(appid) {
            Ok(Some((_, vdf))) => vdf,
            Ok(None) => return Ok(None),
            Err(VdfError::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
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
        let artwork = resolve_app_artwork(
            &self.installation.librarycache_dir,
            appid,
            &effective_vdf,
            &self.languages(),
        );
        let folder = self.library.install_folder_for_app(appid);
        Ok(Some(AppDetail {
            appid,
            shard: shard_index_for_app(appid),
            metadata,
            effective_metadata,
            artwork,
            installed: folder.is_some(),
            install_folder: folder.map(|f| f.path.clone()),
            size_on_disk: folder.and_then(|f| f.apps.get(&appid).copied()),
            raw_vdf,
            effective_vdf,
            patch: patch.cloned(),
            pending_changes,
        }))
    }

    pub fn plan_apply(&self, patches: &PatchSet) -> Result<ApplyPlan, CoreError> {
        plan_apply(&self.store, patches)
    }

    pub fn apply_patches(
        &self,
        patches: &PatchSet,
        options: &ApplyOptions,
    ) -> Result<ApplyReport, CoreError> {
        apply_patches(&self.store, patches, Some(&self.backups_dir), options)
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
        restore_backup(&dir, &self.installation.appinfo_dir, force)
    }
}
