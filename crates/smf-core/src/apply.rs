use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use serde::Serialize;
use smf_vdf::{Shard, V42Store};

use crate::{CoreError, PatchSet, create_backup, plan_apply, process::check_steam_stopped};

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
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

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub applied_apps: Vec<u32>,
    pub touched_shards: Vec<u8>,
    pub skipped_missing_apps: Vec<u32>,
    pub unchanged_apps: Vec<u32>,
    pub backup_id: Option<String>,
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
