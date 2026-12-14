use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

use sha1::{Digest, Sha1};
use smf_vdf::{V42Store, VdfError};
use tempfile::tempdir;

use super::{NAME, cache, fixture, text};
use crate::{
    ApplyOptions, ApplyReport, CoreError, PatchSet, PatchValue, apply_patches, atomic_write,
    create_backup, list_backups, plan_apply, restore_backup,
};

fn options() -> ApplyOptions {
    ApplyOptions {
        force_while_steam_running: true,
        ..ApplyOptions::default()
    }
}

fn edits() -> PatchSet {
    let mut patches = PatchSet::new("test");
    patches.set_field(286, NAME, PatchValue::String("New title".into()));
    patches.set_field(
        286,
        ["appinfo", "common", "icon"],
        PatchValue::String("cover".into()),
    );
    patches.set_field(87, NAME, PatchValue::String("Second".into()));
    patches.remove_field(375, NAME);
    patches
}

fn snapshot(store: &V42Store) -> [Vec<u8>; 3] {
    [0, 2, 3].map(|shard| fs::read(store.shard_path(shard)).unwrap())
}

#[test]
fn apply_preserves_siblings_and_unrelated_shards_then_restores_original_bytes() {
    let (temp, store) = cache();
    let root = temp.path().join("backups");
    let patches = edits();
    let original = snapshot(&store);
    let sibling = store.load_shard(0).unwrap().app(299).unwrap().clone();
    let report = apply_patches(&store, &patches, Some(&root), &options()).unwrap();
    assert_eq!(report.applied_apps, [87, 286]);
    assert_eq!(report.touched_shards, [0, 2]);
    assert_eq!(report.skipped_missing_apps, [375]);
    assert!(report.unchanged_apps.is_empty());
    let id = report.backup_id.unwrap();
    let changed = snapshot(&store);
    assert_ne!(changed[0], original[0]);
    assert_ne!(changed[1], original[1]);
    assert_eq!(changed[2], original[2]);
    let shard = store.load_shard(0).unwrap();
    assert_eq!(shard.app(299), Some(&sibling));
    assert_eq!(
        shard.parse_app(286).unwrap().unwrap().get_path(NAME),
        Some(&text("New title"))
    );
    assert_eq!(
        store.load_app(87).unwrap().unwrap().1.get_path(NAME),
        Some(&text("Second"))
    );

    let backups = list_backups(&root).unwrap();
    assert_eq!(backups.len(), 1);
    let manifest = &backups[0];
    assert_eq!(manifest.id, id);
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.affected_apps, report.applied_apps);
    assert_eq!(manifest.source_appinfo_dir, temp.path().join("appinfo"));
    assert_eq!(manifest.shards.len(), 2);
    let dir = root.join(&id);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
    for (i, record) in manifest.shards.iter().enumerate() {
        assert_eq!(record.shard, report.touched_shards[i]);
        assert_eq!(fs::read(dir.join(&record.filename)).unwrap(), original[i]);
        assert_eq!(record.size_bytes, original[i].len() as u64);
        assert_eq!(record.sha1_hex, format!("{:x}", Sha1::digest(&original[i])));
    }

    let plan = plan_apply(&store, &patches).unwrap();
    assert!(plan.is_empty());
    assert_eq!(plan.unchanged_apps, [87, 286]);
    let old_time = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for index in [0, 2] {
        fs::File::options()
            .write(true)
            .open(store.shard_path(index))
            .unwrap()
            .set_modified(old_time)
            .unwrap();
    }
    let second = apply_patches(&store, &patches, Some(&root), &options()).unwrap();
    assert_eq!(
        second,
        ApplyReport {
            unchanged_apps: vec![87, 286],
            skipped_missing_apps: vec![375],
            ..ApplyReport::default()
        }
    );
    for index in [0, 2] {
        assert_eq!(
            fs::metadata(store.shard_path(index))
                .unwrap()
                .modified()
                .unwrap(),
            old_time
        );
    }
    assert_eq!(snapshot(&store), changed);
    assert_eq!(list_backups(&root).unwrap(), backups);

    let restored = restore_backup(&dir, &manifest.source_appinfo_dir, true).unwrap();
    assert_eq!(restored.backup_id, id);
    assert_eq!(restored.restored_shards, [0, 2]);
    assert_eq!(restored.affected_apps, [87, 286]);
    assert_eq!(snapshot(&store), original);
}

#[test]
fn last_shard_encoding_failure_precedes_all_writes_and_backup_creation() {
    let (temp, store) = cache();
    let original = snapshot(&store);
    let root = temp.path().join("backups");
    let mut patches = edits();
    patches.set_field(87, NAME, PatchValue::String("bad\0name".into()));
    assert!(matches!(
        apply_patches(&store, &patches, Some(&root), &options()),
        Err(CoreError::Vdf(VdfError::EmbeddedNul))
    ));
    assert_eq!(snapshot(&store), original);
    assert!(!root.exists());
}

#[test]
fn failed_backup_leaves_the_cache_untouched_and_a_missing_root_is_optional() {
    let (temp, store) = cache();
    let original = snapshot(&store);
    let file = temp.path().join("file");
    fs::write(&file, b"unrelated").unwrap();
    assert!(matches!(
        apply_patches(&store, &edits(), Some(&file), &options()),
        Err(CoreError::Io(_))
    ));
    assert_eq!(snapshot(&store), original);
    assert_eq!(fs::read(&file).unwrap(), b"unrelated");
    let report = apply_patches(&store, &edits(), None, &options()).unwrap();
    assert!(report.backup_id.is_none());
    assert_eq!(report.touched_shards, [0, 2]);
}

#[test]
fn compact_mode_is_opt_in_and_backup_can_be_disabled() {
    let (temp, store) = cache();
    let root = temp.path().join("backups");
    assert_eq!(
        ApplyOptions::default(),
        ApplyOptions {
            force_while_steam_running: false,
            create_backup: true,
            compact_strings: false,
        }
    );
    let sibling = store.load_app(299).unwrap().unwrap().1;
    let opts = ApplyOptions {
        create_backup: false,
        compact_strings: true,
        ..options()
    };
    let report = apply_patches(&store, &edits(), Some(&root), &opts).unwrap();
    assert!(report.backup_id.is_none());
    assert!(!root.exists());
    let shard = store.load_shard(0).unwrap();
    assert!(!shard.string_table().iter().any(|s| s == "unused"));
    assert_eq!(shard.parse_app(299).unwrap(), Some(sibling));
}

fn expect_corrupt(dir: &Path, target: &Path, shard: u8) {
    assert!(matches!(
        restore_backup(dir, target, true),
        Err(CoreError::BackupCorrupted { shard: bad, .. }) if bad == shard
    ));
}

#[test]
fn damaged_last_shard_cannot_partially_restore_even_with_a_recomputed_sha1() {
    let (temp, store) = cache();
    let root = temp.path().join("backups");
    apply_patches(&store, &edits(), Some(&root), &options()).unwrap();
    let mut manifest = list_backups(&root).unwrap().pop().unwrap();
    let dir = root.join(&manifest.id);
    let target = &manifest.source_appinfo_dir;
    let changed = snapshot(&store);
    let second = &mut manifest.shards[1];
    let path = dir.join(&second.filename);
    let mut bytes = fs::read(&path).unwrap();
    bytes[40] ^= 1;
    fs::write(&path, &bytes).unwrap();
    expect_corrupt(&dir, target, 2);
    assert_eq!(snapshot(&store), changed);
    for invalid in [bytes, fixture(3, &[142])] {
        fs::write(&path, &invalid).unwrap();
        manifest.shards[1].sha1_hex = format!("{:x}", Sha1::digest(&invalid));
        manifest.shards[1].size_bytes = invalid.len() as u64;
        fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        expect_corrupt(&dir, target, 2);
        assert_eq!(snapshot(&store), changed);
    }
}

#[test]
fn backup_ids_are_unique_and_incomplete_backups_are_not_listed() {
    let (temp, store) = cache();
    let root = temp.path().join("backups");
    assert!(list_backups(&root).unwrap().is_empty());
    assert!(matches!(
        restore_backup(&root, temp.path(), true),
        Err(CoreError::BackupNotFound(_))
    ));
    let first = create_backup(&store, &[0, 0], &[286], &root).unwrap();
    let second = create_backup(&store, &[2], &[87], &root).unwrap();
    assert_eq!(first.shards.len(), 1);
    assert_ne!(first.id, second.id);
    assert!(create_backup(&store, &[0, 1], &[286], &root).is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    fs::create_dir(root.join("unfinished")).unwrap();
    assert_eq!(list_backups(&root).unwrap(), [second, first]);
}

#[test]
fn invalid_manifest_names_and_duplicates_are_rejected_before_creating_targets() {
    let (temp, store) = cache();
    let root = temp.path().join("backups");
    let mut backup = create_backup(&store, &[0], &[286], &root).unwrap();
    let dir = root.join(&backup.id);
    let target = temp.path().join("new");
    backup.shards.push(backup.shards[0].clone());
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(&backup).unwrap(),
    )
    .unwrap();
    expect_corrupt(&dir, &target, 0);
    backup.shards.pop();
    backup.shards[0].filename = "../file".into();
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(&backup).unwrap(),
    )
    .unwrap();
    expect_corrupt(&dir, &target, 0);
    assert!(!target.exists());
}

#[test]
fn atomic_write_replaces_existing_files_and_cleans_up_on_failed_rename() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("out");
    atomic_write(&path, b"longer").unwrap();
    atomic_write(&path, b"x").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"x");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    let dir = temp.path().join("directory");
    fs::create_dir(&dir).unwrap();
    assert!(matches!(atomic_write(&dir, b"data"), Err(CoreError::Io(_))));
    assert!(dir.is_dir());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
}

#[cfg(target_os = "windows")]
#[test]
fn atomic_write_preserves_read_only_targets_without_leaving_temporary_files() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("out");
    fs::write(&path, b"original").unwrap();
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut readonly = writable.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();

    assert!(matches!(
        atomic_write(&path, b"replacement"),
        Err(CoreError::Io(e)) if e.kind() == std::io::ErrorKind::PermissionDenied
    ));
    assert_eq!(fs::read(&path).unwrap(), b"original");
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    fs::set_permissions(&path, writable).unwrap();
    atomic_write(&path, b"replacement").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"replacement");
}
