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

use crate::{
    ArtworkPlannedChange, ArtworkSlot, CoreError, SteamAccount,
    apply::StagedWrite,
    artwork::{check_grid_dir, grid_file_exists},
    atomic_write,
    process::check_steam_stopped,
    steam_path::{parent_dir, steam_root_from_appinfo_dir},
    steam_users::{grid_dir, valid_account_id},
};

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
pub struct BackupGridFileRecord {
    pub filename: String,
    pub backup_path: PathBuf,
    pub sha1_hex: String,
    pub size_bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BackupArtworkSlotRecord {
    pub appid: u32,
    pub slot: ArtworkSlot,
    pub previous_files: Vec<BackupGridFileRecord>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BackupArtworkRecord {
    pub account_id: String,
    pub grid_dir: PathBuf,
    pub slots: Vec<BackupArtworkSlotRecord>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<BackupArtworkRecord>,
}

impl BackupManifest {
    pub fn appinfo_version(&self) -> AppInfoVersion {
        self.monolithic
            .as_ref()
            .map_or(AppInfoVersion::V42, |record| record.version)
    }

    pub fn file_count(&self) -> usize {
        self.shards.len()
            + usize::from(self.monolithic.is_some())
            + self
                .artwork
                .iter()
                .flat_map(|a| &a.slots)
                .map(|s| s.previous_files.len())
                .sum::<usize>()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RestoreReport {
    pub backup_id: String,
    pub restored_shards: Vec<u8>,
    #[serde(default)]
    pub restored_monolithic: bool,
    #[serde(default)]
    pub restored_artwork_slots: usize,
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
        artwork: None,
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
    BackupSource::Shards(store, shards).create(affected_apps, backup_root, None)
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
    BackupSource::Monolithic(store, Some(&bytes)).create(affected_apps, backup_root, None)
}

pub(crate) enum BackupSource<'a> {
    Shards(&'a V42Store, &'a [u8]),
    // Apply passes the snapshot it parsed. Artwork-only applies omit the VDF.
    Monolithic(&'a MonolithicStore, Option<&'a [u8]>),
}

impl BackupSource<'_> {
    pub(crate) fn create(
        &self,
        affected_apps: &[u32],
        root: &Path,
        artwork: Option<(&SteamAccount, &[ArtworkPlannedChange])>,
    ) -> Result<BackupManifest, CoreError> {
        let source = match self {
            Self::Shards(store, _) => parent_dir(&store.shard_path(0)).to_owned(),
            Self::Monolithic(store, _) => parent_dir(store.path()).to_owned(),
        };
        publish_backup(&source, affected_apps, root, |dir, manifest| {
            match self {
                Self::Shards(store, shards) => {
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
                }
                Self::Monolithic(store, Some(bytes)) => {
                    atomic_write(&dir.join(MONOLITHIC), bytes)?;
                    manifest.monolithic = Some(BackupMonolithicRecord {
                        filename: MONOLITHIC.to_owned(),
                        version: store.version(),
                        sha1_hex: digest(bytes),
                        size_bytes: bytes.len() as u64,
                    });
                }
                Self::Monolithic(_, None) => {}
            }
            if let Some((account, changes)) = artwork.filter(|(_, changes)| !changes.is_empty()) {
                manifest.artwork = Some(backup_artwork(dir, account, changes)?);
            }
            Ok(())
        })
    }
}

fn backup_artwork(
    dir: &Path,
    account: &SteamAccount,
    changes: &[ArtworkPlannedChange],
) -> Result<BackupArtworkRecord, CoreError> {
    fs::create_dir(dir.join("artwork"))?;
    let mut slots = Vec::new();
    for change in changes {
        let mut previous_files = Vec::new();
        for path in &change.existing_files {
            let filename = path.file_name().unwrap().to_string_lossy().into_owned();
            let backup_path = Path::new("artwork").join(&filename);
            let bytes = fs::read(path)?;
            atomic_write(&dir.join(&backup_path), &bytes)?;
            previous_files.push(BackupGridFileRecord {
                filename,
                backup_path,
                sha1_hex: digest(&bytes),
                size_bytes: bytes.len() as u64,
            });
        }
        slots.push(BackupArtworkSlotRecord {
            appid: change.appid,
            slot: change.slot,
            previous_files,
        });
    }
    Ok(BackupArtworkRecord {
        account_id: account.account_id.clone(),
        grid_dir: account.grid_dir.clone(),
        slots,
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
    if (manifest.monolithic.is_some() || !manifest.shards.is_empty()) && found != version {
        return Err(CoreError::AppInfoVersionMismatch {
            expected: version,
            found,
        });
    }
    let mut verified = Vec::new();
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
        verified.push((target.to_owned(), bytes));
    }
    let mut seen = BTreeSet::new();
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

    let mut removals = Vec::new();
    let mut restored_artwork_slots = 0;
    if let Some(artwork) = &manifest.artwork {
        let appinfo_dir = if version == AppInfoVersion::V42 {
            target
        } else {
            parent_dir(target)
        };
        // Use the selected installation, never a writable path supplied by a manifest.
        let root = steam_root_from_appinfo_dir(appinfo_dir)?;
        verify_artwork(backup_dir, &root, artwork, &mut verified, &mut removals)?;
        restored_artwork_slots = artwork.slots.len();
    }

    // Stage only the bytes that passed verification, without reopening the backup.
    let mut writes = Vec::new();
    for (path, bytes) in verified {
        fs::create_dir_all(parent_dir(&path))?;
        writes.push(StagedWrite::bytes(&path, &bytes)?);
    }
    for write in writes {
        write.commit()?;
    }
    for path in removals {
        fs::remove_file(path)?;
    }
    Ok(RestoreReport {
        backup_id: manifest.id,
        restored_shards: seen.into_iter().collect(),
        restored_monolithic: manifest.monolithic.is_some(),
        restored_artwork_slots,
        affected_apps: manifest.affected_apps,
    })
}

fn verify_artwork(
    backup_dir: &Path,
    root: &Path,
    artwork: &BackupArtworkRecord,
    verified: &mut Vec<(PathBuf, Vec<u8>)>,
    removals: &mut Vec<PathBuf>,
) -> Result<(), CoreError> {
    if !valid_account_id(&artwork.account_id) || backup_dir.join("artwork").is_symlink() {
        return Err(CoreError::InvalidBackup(
            "invalid artwork account or directory".into(),
        ));
    }
    let grid = grid_dir(root, &artwork.account_id);
    check_grid_dir(&grid)?;
    let mut seen = BTreeSet::new();
    for slot in &artwork.slots {
        if !seen.insert((slot.appid, slot.slot)) {
            return Err(CoreError::InvalidBackup("duplicate artwork slot".into()));
        }
        let mut absent = BTreeSet::from(slot.slot.grid_filenames(slot.appid));
        for record in &slot.previous_files {
            let name = &record.filename;
            let relative = Path::new("artwork").join(name);
            if !absent.remove(name) || record.backup_path != relative {
                return Err(CoreError::InvalidBackup(format!(
                    "invalid artwork file {name}"
                )));
            }
            let source = backup_dir.join(relative);
            if !source.symlink_metadata()?.is_file() {
                return Err(CoreError::InvalidBackup(format!(
                    "invalid artwork backup {name}"
                )));
            }
            let bytes = fs::read(source)?;
            if bytes.len() as u64 != record.size_bytes || digest(&bytes) != record.sha1_hex {
                return Err(CoreError::InvalidBackup(format!(
                    "{name} size or SHA-1 mismatch"
                )));
            }
            let target = grid.join(name);
            grid_file_exists(&target)?;
            verified.push((target, bytes));
        }
        for name in absent {
            let target = grid.join(name);
            if grid_file_exists(&target)? {
                removals.push(target);
            }
        }
    }
    Ok(())
}
