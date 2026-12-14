use std::fs;

use sha1::{Digest, Sha1};
use smf_vdf::{KeyEncoding, MAGIC_V40, MAGIC_V41, encode_binary};
use tempfile::{TempDir, tempdir};

use super::{NAME, cache, text};
use crate::{
    AppInfoStore, AppInfoVersion, ApplyOptions, CoreError, MonolithicAppInfo, PatchSet, PatchValue,
    SmfWorkspace, VdfMap, create_backup, create_monolithic_backup, resolve_steam_installation,
    restore_backup, restore_backup_to_store,
};

// Unsorted AppIDs, opaque header bytes, and noncanonical terminators make
// accidental re-encoding of an untouched record observable.
fn fixture(magic: u32) -> Vec<u8> {
    let mut bytes = magic.to_le_bytes().to_vec();
    bytes.extend(1u32.to_le_bytes());
    let encoding = if magic == MAGIC_V41 {
        bytes.extend([0; 8]);
        KeyEncoding::StringTable
    } else {
        KeyEncoding::Inline
    };
    let mut keys = vec!["unused".to_owned()];
    for id in [299u32, 87, 286] {
        let mut map = VdfMap::new();
        map.set_path(NAME, text(&format!("Game {id}"))).unwrap();
        let mut payload = encode_binary(&map, encoding, &mut keys).unwrap();
        *payload.last_mut().unwrap() = 0x0b;
        bytes.extend(id.to_le_bytes());
        bytes.extend((60 + payload.len() as u32).to_le_bytes());
        bytes.extend([id as u8; 40]);
        bytes.extend(Sha1::digest(&payload));
        bytes.extend(payload);
    }
    bytes.extend(0u32.to_le_bytes());
    if magic == MAGIC_V41 {
        let offset = bytes.len() as u64;
        bytes[8..16].copy_from_slice(&offset.to_le_bytes());
        bytes.extend((keys.len() as u32).to_le_bytes());
        for key in keys {
            bytes.extend(key.as_bytes());
            bytes.push(0);
        }
    }
    bytes
}

pub(super) fn workspace(magic: u32) -> (TempDir, SmfWorkspace) {
    let temp = tempdir().unwrap();
    let root = temp.path().join("Steam");
    let cache = root.join("appcache");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("appinfo.vdf"), fixture(magic)).unwrap();
    let install = resolve_steam_installation(Some(&root)).unwrap();
    let ws = SmfWorkspace::open(
        install,
        temp.path().join("cfg"),
        temp.path().join("backups"),
    )
    .unwrap();
    (temp, ws)
}

fn options() -> ApplyOptions {
    ApplyOptions {
        force_while_steam_running: true,
        ..Default::default()
    }
}

fn round_trip(magic: u32) {
    let (_temp, ws) = workspace(magic);
    let version = AppInfoVersion::from_magic(magic);
    assert_eq!(ws.store.version(), version);
    let path = ws.store.location();
    let original = fs::read(path).unwrap();
    let source = MonolithicAppInfo::from_bytes(&original).unwrap();
    let mut patches = PatchSet::default();
    patches.set_field(286, NAME, PatchValue::String("Edited".into()));
    patches.set_field(
        87,
        ["appinfo", "common", "icon"],
        PatchValue::String("cover".into()),
    );
    patches.set_field(299, NAME, PatchValue::String("Disabled".into()));
    patches.set_app_enabled(299, false);
    patches.remove_field(999, NAME);

    let catalog = ws.load_catalog(&patches).unwrap();
    assert_eq!(catalog.entries().len(), 3);
    assert!(catalog.entries().iter().all(|app| app.shard.is_none()));
    assert_eq!(catalog.entries()[1].display_name(), Some("Game 286"));
    let detail = ws.load_app_detail(286, &patches).unwrap().unwrap();
    assert_eq!(detail.version, version);
    assert_eq!(detail.shard, None);
    assert_eq!(detail.effective_metadata.name.as_deref(), Some("Edited"));
    assert!(ws.load_app_detail(999, &patches).unwrap().is_none());
    let plan = ws.plan_apply(&patches).unwrap();
    assert_eq!(plan.version, version);
    assert_eq!(plan.total_changed_shards(), 0);
    assert_eq!(plan.total_changed_apps(), 2);
    assert_eq!(plan.total_changed_files(), 1);
    assert_eq!(plan.monolithic_apps[1].shard, None);
    assert_eq!(plan.monolithic_apps[1].changes, detail.pending_changes);
    assert_eq!(plan.skipped_missing_apps, [999]);
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(!ws.backups_dir.exists());

    let report = ws.apply_patches(&patches, &options()).unwrap();
    assert_eq!(report.applied_apps, [87, 286]);
    assert!(report.touched_monolithic && report.touched_shards.is_empty());
    let changed = fs::read(path).unwrap();
    let edited = MonolithicAppInfo::from_bytes(&changed).unwrap();
    assert_eq!(edited.app(299), source.app(299));
    assert_eq!(
        edited.parse_app(286).unwrap().unwrap(),
        detail.effective_vdf
    );
    assert_eq!(
        ws.load_app_detail(299, &patches)
            .unwrap()
            .unwrap()
            .metadata
            .name
            .as_deref(),
        Some("Game 299")
    );

    let backups = ws.list_backups().unwrap();
    assert_eq!(backups.len(), 1);
    let backup = &backups[0];
    assert_eq!(backup.id, report.backup_id.unwrap());
    assert_eq!(backup.affected_apps, [87, 286]);
    assert!(backup.shards.is_empty());
    let record = backup.monolithic.as_ref().unwrap();
    assert_eq!(record.filename, "appinfo.vdf");
    assert_eq!(record.version, version);
    assert_eq!(record.size_bytes, original.len() as u64);
    assert_eq!(record.sha1_hex, format!("{:x}", Sha1::digest(&original)));
    let next = ws.plan_apply(&patches).unwrap();
    assert!(next.is_empty());
    assert_eq!(next.total_changed_files(), 0);
    let again = ws.apply_patches(&patches, &options()).unwrap();
    assert_eq!(again.unchanged_apps, [87, 286]);
    assert!(!again.touched_monolithic && again.backup_id.is_none());
    assert_eq!(fs::read(path).unwrap(), changed);
    assert_eq!(ws.list_backups().unwrap(), backups);
    let restored = ws.restore_backup(&backup.id, true).unwrap();
    assert!(restored.restored_monolithic && restored.restored_shards.is_empty());
    assert_eq!(restored.affected_apps, [87, 286]);
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn v40_workspace_round_trip() {
    round_trip(MAGIC_V40);
}

#[test]
fn v41_workspace_round_trip() {
    round_trip(MAGIC_V41);
}

#[test]
fn compact_flag_preserves_unrelated_v40_records_with_inline_keys() {
    let (_temp, ws) = workspace(MAGIC_V40);
    let store = ws.store.monolithic().unwrap();
    let before = store.load().unwrap();
    let mut patches = PatchSet::default();
    patches.remove_field(87, NAME);
    let opts = ApplyOptions {
        compact_strings: true,
        ..options()
    };
    ws.apply_patches(&patches, &opts).unwrap();
    let after = store.load().unwrap();
    assert_ne!(before.app(87), after.app(87));
    assert_eq!(before.app(299), after.app(299));
}

#[test]
fn backup_formats_cannot_overwrite_each_other_and_old_shard_manifests_still_restore() {
    let (_temp, ws) = workspace(MAGIC_V41);
    let (_other, v40) = workspace(MAGIC_V40);
    let (_shards, store) = cache();
    let root = &ws.backups_dir;
    let mono = create_monolithic_backup(ws.store.monolithic().unwrap(), &[286], root).unwrap();
    let shard = create_backup(&store, &[0], &[286], root).unwrap();
    let old = fs::read_to_string(root.join(&shard.id).join("manifest.json")).unwrap();
    assert!(!old.contains("monolithic"));
    let target = AppInfoStore::V42(store.clone());
    let original = fs::read(store.shard_path(0)).unwrap();
    fs::write(store.shard_path(0), b"unrestored").unwrap();
    for (id, destination) in [
        (&mono.id, &target),
        (&shard.id, &ws.store),
        (&mono.id, &v40.store),
    ] {
        assert!(matches!(
            restore_backup_to_store(&root.join(id), destination, true),
            Err(CoreError::AppInfoVersionMismatch { .. })
        ));
    }
    assert_eq!(fs::read(ws.store.location()).unwrap(), fixture(MAGIC_V41));
    assert_eq!(fs::read(v40.store.location()).unwrap(), fixture(MAGIC_V40));
    assert_eq!(fs::read(store.shard_path(0)).unwrap(), b"unrestored");
    assert!(!target.location().join("appinfo.vdf").exists());
    let report = restore_backup_to_store(&root.join(shard.id), &target, true).unwrap();
    assert!(!report.restored_monolithic);
    assert_eq!(report.restored_shards, [0]);
    assert_eq!(fs::read(store.shard_path(0)).unwrap(), original);
}

#[test]
fn damaged_monolithic_backups_never_overwrite_the_cache() {
    let (_temp, ws) = workspace(MAGIC_V41);
    let mut patches = PatchSet::default();
    patches.remove_field(87, NAME);
    ws.apply_patches(&patches, &options()).unwrap();
    let changed = fs::read(ws.store.location()).unwrap();
    let backup = ws.list_backups().unwrap().pop().unwrap();
    let dir = ws.backups_dir.join(&backup.id);
    let manifest = dir.join("manifest.json");
    let file = dir.join("appinfo.vdf");
    let original = fs::read(&file).unwrap();
    for case in ["filename", "size", "digest", "payload", "version", "mixed"] {
        let mut invalid = backup.clone();
        let record = invalid.monolithic.as_mut().unwrap();
        let mut bytes = original.clone();
        match case {
            "filename" => record.filename = "../appinfo.vdf".into(),
            "size" => record.size_bytes += 1,
            "digest" => record.sha1_hex.clear(),
            "payload" | "version" => {
                if case == "payload" {
                    bytes[88] ^= 1;
                } else {
                    bytes = fixture(MAGIC_V40);
                }
                record.size_bytes = bytes.len() as u64;
                record.sha1_hex = format!("{:x}", Sha1::digest(&bytes));
            }
            "mixed" => invalid.shards.push(crate::BackupShardRecord {
                shard: 0,
                filename: "appinfo_00.vdf".into(),
                size_bytes: 0,
                sha1_hex: String::new(),
            }),
            _ => unreachable!(),
        }
        fs::write(&file, bytes).unwrap();
        fs::write(&manifest, serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert!(ws.restore_backup(&backup.id, true).is_err(), "{case}");
        assert_eq!(fs::read(ws.store.location()).unwrap(), changed);
    }
    let mut legacy = serde_json::to_value(&backup).unwrap();
    legacy.as_object_mut().unwrap().remove("shards");
    fs::write(manifest, serde_json::to_vec(&legacy).unwrap()).unwrap();
    for target in [&ws.installation.appinfo_path, &ws.installation.appinfo_dir] {
        fs::write(ws.store.location(), &changed).unwrap();
        assert!(
            restore_backup(&dir, target, true)
                .unwrap()
                .restored_monolithic
        );
        assert_eq!(fs::read(ws.store.location()).unwrap(), original);
    }
}

#[test]
fn encoding_and_backup_failures_precede_replacement_and_compaction_is_optional() {
    let (temp, mut ws) = workspace(MAGIC_V41);
    let mut patches = PatchSet::default();
    patches.set_field(87, NAME, PatchValue::String("bad\0value".into()));
    assert!(ws.apply_patches(&patches, &options()).is_err());
    assert!(!ws.backups_dir.exists());
    ws.backups_dir = temp.path().join("file");
    fs::write(&ws.backups_dir, []).unwrap();
    patches.remove_field(87, NAME);
    assert!(ws.apply_patches(&patches, &options()).is_err());
    assert_eq!(fs::read(ws.store.location()).unwrap(), fixture(MAGIC_V41));
    let opts = ApplyOptions {
        compact_strings: true,
        create_backup: false,
        ..options()
    };
    let report = ws.apply_patches(&patches, &opts).unwrap();
    assert!(report.backup_id.is_none() && report.touched_monolithic);
    let source = ws.store.monolithic().unwrap().load().unwrap();
    assert!(!source.string_table().iter().any(|key| key == "unused"));
}
