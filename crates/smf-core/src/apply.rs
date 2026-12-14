use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Deserialize, Serialize};
use smf_vdf::{AppInfoStore, MonolithicAppInfo, Shard, V42Store};

use crate::{
    CoreError, PatchSet, backup::backup_monolithic_bytes, create_backup, diff::plan_monolithic,
    plan_apply, process::check_steam_stopped,
};

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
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

    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(err) = result.and_then(|_| fs::rename(&temp, path)) {
        let _ = fs::remove_file(temp);
        return Err(err.into());
    }
    Ok(())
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
}

pub fn apply_patches_store(
    store: &AppInfoStore,
    patches: &PatchSet,
    backup_root: Option<&Path>,
    options: &ApplyOptions,
) -> Result<ApplyReport, CoreError> {
    let store = match store {
        AppInfoStore::V42(store) => return apply_patches(store, patches, backup_root, options),
        AppInfoStore::Monolithic(store) => store,
    };
    check_steam_stopped(options.force_while_steam_running)?;
    let original = fs::read(store.path())?;
    let mut source = MonolithicAppInfo::from_bytes(&original)?;
    if source.version() != store.version() {
        return Err(CoreError::AppInfoVersionMismatch {
            expected: store.version(),
            found: source.version(),
        });
    }
    let plan = plan_monolithic(&source, patches)?;
    let mut report = ApplyReport {
        skipped_missing_apps: plan.skipped_missing_apps,
        unchanged_apps: plan.unchanged_apps,
        ..ApplyReport::default()
    };
    if plan.monolithic_apps.is_empty() {
        return Ok(report);
    }

    for app in plan.monolithic_apps {
        source.set_app_vdf(app.appid, app.updated_vdf)?;
        report.applied_apps.push(app.appid);
    }
    // v40 uses inline keys, so compaction would just re-encode untouched siblings.
    let bytes = if options.compact_strings && source.header().string_table_offset.is_some() {
        source.compact_to_bytes()?
    } else {
        source.to_bytes()?
    };
    drop(source);
    MonolithicAppInfo::from_bytes(&bytes)?;
    if let Some(root) = backup_root.filter(|_| options.create_backup) {
        let backup = backup_monolithic_bytes(store, &original, &report.applied_apps, root)?;
        report.backup_id = Some(backup.id);
    }
    atomic_write(store.path(), &bytes)?;
    report.touched_monolithic = true;
    Ok(report)
}

pub fn apply_patches(
    store: &V42Store,
    patches: &PatchSet,
    backup_root: Option<&Path>,
    options: &ApplyOptions,
) -> Result<ApplyReport, CoreError> {
    check_steam_stopped(options.force_while_steam_running)?;
    let plan = plan_apply(store, patches)?;
    let mut report = ApplyReport {
        touched_shards: plan.shards.keys().copied().collect(),
        skipped_missing_apps: plan.skipped_missing_apps,
        unchanged_apps: plan.unchanged_apps,
        ..ApplyReport::default()
    };
    if plan.shards.is_empty() {
        return Ok(report);
    }

    // Finish encoding and validating every shard before creating any files.
    let mut ready = Vec::with_capacity(plan.shards.len());
    for (index, changes) in plan.shards {
        let mut shard = store.load_shard(index)?;
        for app in changes.apps {
            shard.set_app_vdf(app.appid, app.updated_vdf)?;
            report.applied_apps.push(app.appid);
        }
        let bytes = if options.compact_strings {
            shard.compact_to_bytes()?
        } else {
            shard.to_bytes()?
        };
        Shard::from_bytes(&bytes)?;
        ready.push((store.shard_path(index), bytes));
    }
    report.applied_apps.sort_unstable();
    if let Some(root) = backup_root.filter(|_| options.create_backup) {
        let backup = create_backup(store, &report.touched_shards, &report.applied_apps, root)?;
        report.backup_id = Some(backup.id);
    }
    for (path, bytes) in ready {
        atomic_write(&path, &bytes)?;
    }
    Ok(report)
}
