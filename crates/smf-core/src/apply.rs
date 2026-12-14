use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Deserialize, Serialize};
use smf_vdf::{AppInfoStore, MonolithicAppInfo, Shard, V42Store};

use crate::{
    ArtworkPatch, ArtworkPlannedChange, CoreError, ManagedArtworkStore, PatchSet, SteamAccount,
    backup::BackupSource,
    diff::{plan_metadata, plan_monolithic},
    process::check_steam_stopped,
};

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    StagedWrite::bytes(path, bytes)?.commit()
}

// Keep temporary files beside their destinations, so each rename stays atomic.
// Dropping an unpublished write (including a failed batch) cleans up its file.
pub(crate) struct StagedWrite {
    temp: PathBuf,
    path: PathBuf,
}

impl StagedWrite {
    pub(crate) fn new(
        path: &Path,
        write: impl FnOnce(&mut File) -> Result<(), CoreError>,
    ) -> Result<Self, CoreError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // Respect the Windows read-only attribute without clearing it to force a rename.
        #[cfg(target_os = "windows")]
        if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is read-only", path.display()),
            )
            .into());
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            // Never broaden access to an existing cache. New backups stay private.
            let mode = match fs::metadata(path) {
                Ok(meta) => meta.permissions().mode() & 0o777,
                Err(err) if err.kind() == io::ErrorKind::NotFound => 0o600,
                Err(err) => return Err(err.into()),
            };
            options.mode(mode);
        }
        let (temp, mut file) = loop {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let temp = path.with_file_name(format!(".smf-{}-{seq}.tmp", std::process::id()));
            if temp == path {
                continue;
            }
            match options.open(&temp) {
                Ok(file) => break (temp, file),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err.into()),
            }
        };

        let staged = Self {
            temp,
            path: path.to_owned(),
        };
        let result = write(&mut file).and_then(|_| Ok(file.sync_all()?));
        drop(file);
        result?;
        Ok(staged)
    }

    pub(crate) fn bytes(path: &Path, bytes: &[u8]) -> Result<Self, CoreError> {
        Self::new(path, |file| Ok(file.write_all(bytes)?))
    }

    pub(crate) fn commit(mut self) -> Result<(), CoreError> {
        fs::rename(&self.temp, &self.path)?;
        self.temp.clear();
        Ok(())
    }
}

impl Drop for StagedWrite {
    fn drop(&mut self) {
        if !self.temp.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.temp);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyOptions {
    pub force_while_steam_running: bool,
    pub create_backup: bool,
    pub compact_strings: bool,
}

impl Default for ApplyOptions {
    fn default() -> Self {
        Self {
            force_while_steam_running: false,
            create_backup: true,
            compact_strings: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub applied_apps: Vec<u32>,
    pub touched_shards: Vec<u8>,
    #[serde(default)]
    pub touched_monolithic: bool,
    pub skipped_missing_apps: Vec<u32>,
    pub unchanged_apps: Vec<u32>,
    pub backup_id: Option<String>,
    #[serde(default)]
    pub artwork_changes: Vec<ArtworkPlannedChange>,
    #[serde(default)]
    pub artwork_account_id: Option<String>,
}

pub fn apply_patches_store(
    store: &AppInfoStore,
    patches: &PatchSet,
    backup_root: Option<&Path>,
    options: &ApplyOptions,
) -> Result<ApplyReport, CoreError> {
    apply_with_artwork(store, patches, backup_root, options, None)
}

pub fn apply_patches(
    store: &V42Store,
    patches: &PatchSet,
    backup_root: Option<&Path>,
    options: &ApplyOptions,
) -> Result<ApplyReport, CoreError> {
    apply_patches_store(
        &AppInfoStore::V42(store.clone()),
        patches,
        backup_root,
        options,
    )
}

pub(crate) fn apply_with_artwork(
    store: &AppInfoStore,
    patches: &PatchSet,
    backup_root: Option<&Path>,
    options: &ApplyOptions,
    artwork: Option<(&SteamAccount, &ManagedArtworkStore)>,
) -> Result<ApplyReport, CoreError> {
    check_steam_stopped(options.force_while_steam_running)?;
    let mut original_vdf = None;
    let mut monolithic = None;
    let mut plan = match store {
        AppInfoStore::Monolithic(store) if patches.metadata_patches().next().is_some() => {
            let original = fs::read(store.path())?;
            let source = MonolithicAppInfo::from_bytes(&original)?;
            if source.version() != store.version() {
                return Err(CoreError::AppInfoVersionMismatch {
                    expected: store.version(),
                    found: source.version(),
                });
            }
            let plan = plan_monolithic(&source, patches)?;
            if !plan.monolithic_apps.is_empty() {
                original_vdf = Some(original);
                monolithic = Some(source);
            }
            plan
        }
        _ => plan_metadata(store, patches)?,
    };
    if let Some((account, assets)) = artwork {
        plan.include_artwork(patches, account, assets)?;
    } else {
        patches.require_vdf_only()?;
    }

    let report = ApplyReport {
        applied_apps: plan.changed_apps().into_iter().collect(),
        touched_shards: plan.shards.keys().copied().collect(),
        touched_monolithic: !plan.monolithic_apps.is_empty(),
        skipped_missing_apps: plan.skipped_missing_apps,
        unchanged_apps: plan.unchanged_apps,
        artwork_changes: plan.artwork_changes,
        artwork_account_id: plan.artwork_account_id,
        backup_id: None,
    };
    if report.applied_apps.is_empty() {
        return Ok(report);
    }

    // Finish encoding and staging every file before publishing a single backup
    // and replacing any live file.
    let mut writes = Vec::new();
    let backup = match store {
        AppInfoStore::V42(store) => {
            for (index, changes) in plan.shards {
                let mut shard = store.load_shard(index)?;
                for app in changes.apps {
                    shard.set_app_vdf(app.appid, app.updated_vdf)?;
                }
                let bytes = if options.compact_strings {
                    shard.compact_to_bytes()?
                } else {
                    shard.to_bytes()?
                };
                Shard::from_bytes(&bytes)?;
                writes.push(StagedWrite::bytes(&store.shard_path(index), &bytes)?);
            }
            BackupSource::Shards(store, &report.touched_shards)
        }
        AppInfoStore::Monolithic(store) => {
            if let Some(mut source) = monolithic {
                for app in plan.monolithic_apps {
                    source.set_app_vdf(app.appid, app.updated_vdf)?;
                }
                // v40 uses inline keys and has no string table to compact.
                let bytes =
                    if options.compact_strings && source.header().string_table_offset.is_some() {
                        source.compact_to_bytes()?
                    } else {
                        source.to_bytes()?
                    };
                drop(source);
                MonolithicAppInfo::from_bytes(&bytes)?;
                writes.push(StagedWrite::bytes(store.path(), &bytes)?);
            }
            BackupSource::Monolithic(store, original_vdf.as_deref())
        }
    };

    if let Some((account, assets)) = artwork.filter(|_| !report.artwork_changes.is_empty()) {
        fs::create_dir_all(&account.grid_dir)?;
        for change in &report.artwork_changes {
            if let (ArtworkPatch::Set { sha256, format, .. }, Some(target)) =
                (&change.patch, &change.target_path)
            {
                let bytes = assets.verified_bytes(sha256, *format)?;
                writes.push(StagedWrite::bytes(target, &bytes)?);
            }
        }
    }
    let backup_id = if let Some(root) = backup_root.filter(|_| options.create_backup) {
        let grid = artwork.map(|(account, _)| (account, report.artwork_changes.as_slice()));
        Some(backup.create(&report.applied_apps, root, grid)?.id)
    } else {
        None
    };
    for write in writes {
        write.commit()?;
    }
    for change in &report.artwork_changes {
        for path in &change.remove_files {
            fs::remove_file(path)?;
        }
    }
    Ok(ApplyReport {
        backup_id,
        ..report
    })
}
