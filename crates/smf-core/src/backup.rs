use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use smf_vdf::{
    AppInfoStore, AppInfoVersion, MonolithicAppInfo, MonolithicStore, Shard, V42Store,
    shard_filename,
};

use crate::{CoreError, atomic_write, process::check_steam_stopped};

const BACKUP_SCHEMA_VERSION: u32 = 1;
const MANIFEST: &str = "manifest.json";
const MONOLITHIC: &str = "appinfo.vdf";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BackupShardRecord {
    pub shard: u8,
    pub filename: String,
    pub sha1_hex: String,
    pub size_bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BackupMonolithicRecord {
    pub filename: String,
    pub version: AppInfoVersion,
    pub sha1_hex: String,
    pub size_bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BackupManifest {
    pub schema_version: u32,
    pub id: String,
    pub created_at_unix: u64,
    pub source_appinfo_dir: PathBuf,
    pub affected_apps: Vec<u32>,
    #[serde(default)]
    pub shards: Vec<BackupShardRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monolithic: Option<BackupMonolithicRecord>,
}

impl BackupManifest {
    pub fn appinfo_version(&self) -> AppInfoVersion {
        self.monolithic
            .as_ref()
            .map_or(AppInfoVersion::V42, |record| record.version)
    }

    pub fn file_count(&self) -> usize {
        self.shards.len() + usize::from(self.monolithic.is_some())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RestoreReport {
    pub backup_id: String,
    pub restored_shards: Vec<u8>,
    #[serde(default)]
    pub restored_monolithic: bool,
    pub affected_apps: Vec<u32>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

fn reserve_directory(root: &Path, timestamp: u64) -> io::Result<String> {
    fs::create_dir_all(root)?;
    // create_dir arbitrates collisions across processes as well as threads.
    let mut seq = 0u64;
    loop {
        let id = format!("{timestamp}-{seq:06}");
        match fs::create_dir(root.join(&id)) {
            Ok(()) => return Ok(id),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => seq += 1,
            Err(err) => return Err(err),
        }
    }
}

fn publish_backup(
    source_appinfo_dir: &Path,
    affected_apps: &[u32],
    backup_root: &Path,
    write_files: impl FnOnce(&Path, &mut BackupManifest) -> Result<(), CoreError>,
) -> Result<BackupManifest, CoreError> {
    let created_at_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let id = reserve_directory(backup_root, created_at_unix)?;
    let dir = backup_root.join(&id);
    let mut manifest = BackupManifest {
        schema_version: BACKUP_SCHEMA_VERSION,
        id,
        created_at_unix,
        source_appinfo_dir: source_appinfo_dir.to_owned(),
        affected_apps: affected_apps.to_vec(),
        shards: Vec::new(),
        monolithic: None,
    };
    // Publish the manifest last, so listing never shows an incomplete backup.
    let result = (|| {
        write_files(&dir, &mut manifest)?;
        atomic_write(&dir.join(MANIFEST), &serde_json::to_vec_pretty(&manifest)?)
    })();
    if let Err(err) = result {
        let _ = fs::remove_dir_all(dir);
        return Err(err);
    }
    Ok(manifest)
}

pub fn create_backup(
    store: &V42Store,
    shards: &[u8],
    affected_apps: &[u32],
    backup_root: &Path,
) -> Result<BackupManifest, CoreError> {
    let path = store.shard_path(0);
    publish_backup(
        path.parent().unwrap(),
        affected_apps,
        backup_root,
        |dir, manifest| {
            for shard in shards.iter().copied().collect::<BTreeSet<_>>() {
                let filename = shard_filename(shard);
                let bytes = fs::read(store.shard_path(shard))?;
                atomic_write(&dir.join(&filename), &bytes)?;
                manifest.shards.push(BackupShardRecord {
                    shard,
                    filename,
                    sha1_hex: digest(&bytes),
                    size_bytes: bytes.len() as u64,
                });
            }
            Ok(())
        },
    )
}

pub fn create_monolithic_backup(
    store: &MonolithicStore,
    affected_apps: &[u32],
    backup_root: &Path,
) -> Result<BackupManifest, CoreError> {
    let bytes = fs::read(store.path())?;
    let found = MonolithicAppInfo::from_bytes(&bytes)?.version();
    if found != store.version() {
        return Err(CoreError::AppInfoVersionMismatch {
            expected: store.version(),
            found,
        });
    }
    backup_monolithic_bytes(store, &bytes, affected_apps, backup_root)
}

// Apply passes the exact snapshot it parsed, without reading the cache a second time.
pub(crate) fn backup_monolithic_bytes(
    store: &MonolithicStore,
    bytes: &[u8],
    affected_apps: &[u32],
    backup_root: &Path,
) -> Result<BackupManifest, CoreError> {
    let source = crate::steam_path::parent_dir(store.path());
    publish_backup(source, affected_apps, backup_root, |dir, manifest| {
        atomic_write(&dir.join(MONOLITHIC), bytes)?;
        manifest.monolithic = Some(BackupMonolithicRecord {
            filename: MONOLITHIC.to_owned(),
            version: store.version(),
            sha1_hex: digest(bytes),
            size_bytes: bytes.len() as u64,
        });
        Ok(())
    })
}

fn read_manifest(dir: &Path) -> Result<BackupManifest, CoreError> {
    let bytes = fs::read(dir.join(MANIFEST)).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => CoreError::BackupNotFound(dir.to_owned()),
        _ => err.into(),
    })?;
    let manifest: BackupManifest = serde_json::from_slice(&bytes)?;
    if manifest.schema_version != BACKUP_SCHEMA_VERSION {
        return Err(CoreError::InvalidBackup(format!(
            "unsupported backup schema version {}",
            manifest.schema_version
        )));
    }
    if manifest.monolithic.is_some() && !manifest.shards.is_empty() {
        return Err(CoreError::InvalidBackup(
            "manifest mixes shards and appinfo.vdf".into(),
        ));
    }
    Ok(manifest)
}

pub fn list_backups(backup_root: &Path) -> Result<Vec<BackupManifest>, CoreError> {
    let dirs = match fs::read_dir(backup_root) {
        Ok(dirs) => dirs,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut backups = Vec::new();
    for entry in dirs {
        let entry = entry?;
        if entry.file_type()?.is_dir() && entry.path().join(MANIFEST).try_exists()? {
            backups.push(read_manifest(&entry.path())?);
        }
    }
    backups.sort_by(|a, b| (b.created_at_unix, &b.id).cmp(&(a.created_at_unix, &a.id)));
    Ok(backups)
}

pub fn restore_backup(
    backup_dir: &Path,
    target_appinfo_dir: &Path,
    force_while_steam_running: bool,
) -> Result<RestoreReport, CoreError> {
    if target_appinfo_dir.is_file()
        || target_appinfo_dir.ends_with(MONOLITHIC)
        || target_appinfo_dir.join(MONOLITHIC).is_file()
    {
        let store = AppInfoStore::open(target_appinfo_dir)?;
        return restore_backup_to_store(backup_dir, &store, force_while_steam_running);
    }
    // The original API also supports restoring shards to a missing or empty directory.
    check_steam_stopped(force_while_steam_running)?;
    let manifest = read_manifest(backup_dir)?;
    restore_verified(
        backup_dir,
        manifest,
        target_appinfo_dir,
        AppInfoVersion::V42,
    )
}

pub fn restore_backup_to_store(
    backup_dir: &Path,
    store: &AppInfoStore,
    force_while_steam_running: bool,
) -> Result<RestoreReport, CoreError> {
    check_steam_stopped(force_while_steam_running)?;
    let manifest = read_manifest(backup_dir)?;
    restore_verified(backup_dir, manifest, store.location(), store.version())
}

fn restore_verified(
    backup_dir: &Path,
    manifest: BackupManifest,
    target: &Path,
    version: AppInfoVersion,
) -> Result<RestoreReport, CoreError> {
    let found = manifest.appinfo_version();
    if found != version {
        return Err(CoreError::AppInfoVersionMismatch {
            expected: version,
            found,
        });
    }
    if let Some(record) = &manifest.monolithic {
        if record.filename != MONOLITHIC
            || !matches!(record.version, AppInfoVersion::V40 | AppInfoVersion::V41)
        {
            return Err(CoreError::InvalidBackup(
                "invalid appinfo.vdf filename or version".into(),
            ));
        }
        let bytes = fs::read(backup_dir.join(MONOLITHIC))?;
        if bytes.len() as u64 != record.size_bytes || digest(&bytes) != record.sha1_hex {
            return Err(CoreError::InvalidBackup(
                "appinfo.vdf size or SHA-1 mismatch".into(),
            ));
        }
        let parsed = MonolithicAppInfo::from_bytes(&bytes)
            .map_err(|err| CoreError::InvalidBackup(err.to_string()))?;
        if parsed.version() != record.version {
            return Err(CoreError::InvalidBackup(
                "appinfo.vdf version does not match manifest".into(),
            ));
        }
        atomic_write(target, &bytes)?;
        return Ok(RestoreReport {
            backup_id: manifest.id,
            restored_shards: Vec::new(),
            restored_monolithic: true,
            affected_apps: manifest.affected_apps,
        });
    }
    let mut seen = BTreeSet::new();
    let mut verified = Vec::with_capacity(manifest.shards.len());
    for record in &manifest.shards {
        let shard = record.shard;
        let corrupt = |reason: String| CoreError::BackupCorrupted { shard, reason };
        let filename = shard_filename(shard);
        if record.filename != filename || !seen.insert(shard) {
            return Err(corrupt("invalid filename or duplicate shard".into()));
        }
        let bytes = fs::read(backup_dir.join(&filename)).map_err(|err| corrupt(err.to_string()))?;
        if bytes.len() as u64 != record.size_bytes || digest(&bytes) != record.sha1_hex {
            return Err(corrupt("size or SHA-1 mismatch".into()));
        }
        let parsed = Shard::from_bytes(&bytes).map_err(|err| corrupt(err.to_string()))?;
        if parsed.header().shard_index != u32::from(shard) {
            return Err(corrupt("shard index does not match manifest".into()));
        }
        verified.push((target.join(filename), bytes));
    }

    // Write only the bytes that passed verification, without reopening the backup.
    fs::create_dir_all(target)?;
    for (path, bytes) in verified {
        atomic_write(&path, &bytes)?;
    }
    Ok(RestoreReport {
        backup_id: manifest.id,
        restored_shards: seen.into_iter().collect(),
        restored_monolithic: false,
        affected_apps: manifest.affected_apps,
    })
}
