use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::{monolithic::fixture as monolithic_fixture, shard::fixture};
use crate::{
    AppInfoSource, AppInfoStore, AppInfoVersion, MAGIC_V40, MAGIC_V41, MAGIC_V42, MonolithicStore,
    V42Store, VdfError, detect_appinfo_source, shard_index_for_app,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "smf-vdf-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn detection_reads_magic_and_prioritizes_the_nearest_shard_directory() {
    let temp = TempDir::new();
    let dir = &temp.0;
    let mono = dir.join("appinfo.vdf");
    assert!(matches!(
        detect_appinfo_source(dir),
        Err(VdfError::SourceNotFound(_))
    ));
    for (magic, source) in [
        (MAGIC_V40, AppInfoSource::V40Monolithic(mono.clone())),
        (MAGIC_V41, AppInfoSource::V41Monolithic(mono.clone())),
    ] {
        fs::write(&mono, magic.to_le_bytes()).unwrap();
        assert_eq!(detect_appinfo_source(&mono).unwrap(), source);
        assert_eq!(detect_appinfo_source(dir).unwrap(), source);
    }
    let nested = dir.join("appinfo");
    fs::create_dir(&nested).unwrap();
    let zero = nested.join("appinfo_00.vdf");
    fs::write(&zero, MAGIC_V42.to_le_bytes()).unwrap();
    assert_eq!(
        detect_appinfo_source(&zero).unwrap(),
        AppInfoSource::V42SingleShard(zero.clone())
    );
    assert_eq!(
        detect_appinfo_source(dir).unwrap(),
        AppInfoSource::V42ShardDir(nested)
    );
    fs::write(dir.join("appinfo_00.vdf"), MAGIC_V42.to_le_bytes()).unwrap();
    assert_eq!(
        detect_appinfo_source(dir).unwrap(),
        AppInfoSource::V42ShardDir(dir.clone())
    );
    fs::write(&zero, [1, 2, 3, 4]).unwrap();
    assert!(matches!(
        detect_appinfo_source(&zero),
        Err(VdfError::InvalidMagic(0x0403_0201))
    ));
    assert_eq!(
        AppInfoVersion::from_magic(123),
        AppInfoVersion::Unknown(123)
    );
    fs::write(&zero, [1, 2, 3]).unwrap();
    assert!(detect_appinfo_source(&zero).is_err());
}

#[test]
fn store_routes_apps_and_lists_sorted_unique_ids_across_sparse_shards() {
    let temp = TempDir::new();
    let store = V42Store::open(&temp.0).unwrap();
    assert_eq!(store.shard_path(0xff), temp.0.join("appinfo_ff.vdf"));
    assert!(store.list_shards_present().is_empty());
    assert!(store.list_app_ids().unwrap().is_empty());
    fs::write(
        store.shard_path(0),
        fixture(0, &[], &[(367450, 64, &[8]), (379430, 72, &[8])]),
    )
    .unwrap();
    fs::write(
        store.shard_path(2),
        fixture(
            2,
            &["name"],
            &[(3328570, 68, b"\x01\0\0\0\0synthetic\0\x08")],
        ),
    )
    .unwrap();
    fs::write(
        store.shard_path(255),
        fixture(255, &[], &[(100, 0, &[8]), (379430, 0, &[8])]),
    )
    .unwrap();
    assert_eq!(store.list_shards_present(), [0, 2, 255]);
    assert_eq!(
        store.list_app_ids().unwrap(),
        [100, 367450, 379430, 3328570]
    );
    assert_eq!(
        store
            .load_shard_for_app(367450)
            .unwrap()
            .header()
            .shard_index,
        0
    );
    let (info, map) = store.load_app(3328570).unwrap().unwrap();
    assert_eq!(info.appid, 3328570);
    assert_eq!(info.change_number, Some(3328571));
    assert_eq!(info.last_updated, Some(0x1234_abcd));
    assert_eq!(info.access_token, Some(0x0123_4567_89ab_cdef));
    assert_eq!(map.get("name").unwrap().as_str(), Some("synthetic"));
    assert!(store.load_app(286).unwrap().is_none());
    assert!(V42Store::open(store.shard_path(0)).is_err());
}

#[test]
fn catalog_skips_payload_validation_but_checks_header_and_shard_identity() {
    let temp = TempDir::new();
    let store = V42Store::open(&temp.0).unwrap();
    let mut bytes = fixture(0, &[], &[(286, 16, &[8])]);
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(store.shard_path(0), &bytes).unwrap();
    assert_eq!(store.list_app_ids().unwrap(), [286]);
    assert!(matches!(
        store.load_shard(0),
        Err(VdfError::Sha1Mismatch { appid: 286 })
    ));
    bytes[40] ^= 1;
    fs::write(store.shard_path(0), &bytes).unwrap();
    assert!(matches!(
        store.list_app_ids(),
        Err(VdfError::HeaderCrcMismatch)
    ));
    fs::write(store.shard_path(0), fixture(1, &[], &[])).unwrap();
    assert!(matches!(
        store.list_app_ids(),
        Err(VdfError::InvalidShard(_))
    ));
    assert!(matches!(
        store.load_shard(0),
        Err(VdfError::InvalidShard(_))
    ));
}

#[test]
fn steam_root_and_appcache_prefer_sparse_shards_but_direct_files_keep_their_version() {
    let temp = TempDir::new();
    let root = &temp.0;
    let cache = root.join("appcache");
    let dir = cache.join("appinfo");
    fs::create_dir_all(&dir).unwrap();
    let mono = cache.join("appinfo.vdf");
    fs::write(&mono, monolithic_fixture(MAGIC_V41, &[], &[])).unwrap();
    for path in [root, &cache, &mono] {
        assert_eq!(
            detect_appinfo_source(path).unwrap(),
            AppInfoSource::V41Monolithic(mono.clone())
        );
        assert_eq!(AppInfoStore::open(path).unwrap().location(), mono);
    }
    let shard = dir.join("appinfo_02.vdf");
    fs::write(&shard, fixture(2, &[], &[(3328570, 16, &[8])])).unwrap();
    for path in [root, &cache, &dir, &shard] {
        let store = AppInfoStore::open(path).unwrap();
        assert_eq!(store.location(), dir);
        assert_eq!(store.version(), AppInfoVersion::V42);
        assert_eq!(store.list_app_ids().unwrap(), [3328570]);
        assert!(store.load_app(3328570).unwrap().is_some());
    }
    assert_eq!(
        AppInfoStore::open(&mono).unwrap().version(),
        AppInfoVersion::V41
    );
    assert!(matches!(
        MonolithicStore::open(shard),
        Err(VdfError::UnsupportedVersion {
            version: AppInfoVersion::V42
        })
    ));
}

#[test]
fn unified_store_reads_and_visits_the_same_apps_across_all_three_versions() {
    let temp = TempDir::new();
    let dir = &temp.0;
    let v40 = dir.join("v40.vdf");
    let v41 = dir.join("v41.vdf");
    let a = b"\x01\0\0\0\0first\0\x08";
    let b = b"\x01\0\0\0\0second\0\x08";
    fs::write(
        &v40,
        monolithic_fixture(
            MAGIC_V40,
            &[],
            &[
                (3328570, b"\x01name\0second\0\x08"),
                (286, b"\x01name\0first\0\x08"),
            ],
        ),
    )
    .unwrap();
    fs::write(
        &v41,
        monolithic_fixture(MAGIC_V41, &["name"], &[(3328570, b), (286, a)]),
    )
    .unwrap();
    fs::write(
        dir.join("appinfo_00.vdf"),
        fixture(0, &["name"], &[(286, 16, a)]),
    )
    .unwrap();
    fs::write(
        dir.join("appinfo_02.vdf"),
        fixture(2, &["name"], &[(3328570, 16, b)]),
    )
    .unwrap();

    for (path, version) in [
        (dir, AppInfoVersion::V42),
        (&v41, AppInfoVersion::V41),
        (&v40, AppInfoVersion::V40),
    ] {
        let store = AppInfoStore::open(path).unwrap();
        let sharded = version == AppInfoVersion::V42;
        assert_eq!(store.version(), version);
        assert_eq!(store.is_sharded(), sharded);
        assert_eq!(store.v42().is_some(), sharded);
        assert_eq!(store.monolithic().is_some(), !sharded);
        assert_eq!(store.location(), path);
        assert_eq!(store.list_app_ids().unwrap(), [286, 3328570]);
        assert!(store.load_app(1).unwrap().is_none());
        let mut mapped = store
            .map_apps_parallel(|context, map| Ok((context, map)))
            .unwrap()
            .into_iter();
        let mut visited = vec![];
        store
            .for_each_app(|context, map| {
                let id = context.info.appid;
                visited.push(id);
                assert_eq!(context.shard, sharded.then(|| shard_index_for_app(id)));
                assert_eq!(context.info.change_number, Some(id + 1));
                assert_eq!(context.info.last_updated, Some(0x1234_abcd));
                assert_eq!(context.info.access_token, Some(0x0123_4567_89ab_cdef));
                let name = if id == 286 { "first" } else { "second" };
                assert_eq!(map.get("name").unwrap().as_str(), Some(name));
                let (mapped_context, mapped_map) = mapped.next().unwrap();
                assert_eq!(mapped_context, context);
                assert_eq!(mapped_map, map);
                assert_eq!(store.load_app(id)?, Some((context.info, map)));
                Ok(())
            })
            .unwrap();
        assert!(mapped.next().is_none());
        assert_eq!(
            visited,
            if sharded {
                [286, 3328570]
            } else {
                [3328570, 286]
            }
        );

        let mut calls = 0;
        let result = store.for_each_app(|_, _| {
            calls += 1;
            Err(VdfError::EmptyPath)
        });
        assert!(matches!(result, Err(VdfError::EmptyPath)));
        assert_eq!(calls, 1);
        assert!(matches!(
            store.map_apps_parallel::<(), _>(|_, _| Err(VdfError::EmptyPath)),
            Err(VdfError::EmptyPath)
        ));
    }
}

#[test]
fn parallel_scan_preserves_shard_and_entry_order_and_returns_the_first_error() {
    let temp = TempDir::new();
    let shards = V42Store::open(&temp.0).unwrap();
    for index in [0, 31, 32, 127, 128, 191, 255] {
        let mut ids = (1..).filter(|&id| shard_index_for_app(id) == index);
        let apps = [(); 2].map(|_| (ids.next().unwrap(), 16, &[8][..]));
        fs::write(shards.shard_path(index), fixture(index, &[], &apps)).unwrap();
    }
    let store = AppInfoStore::V42(shards.clone());
    let mut expected = Vec::new();
    store
        .for_each_app(|context, map| {
            expected.push((context, map));
            Ok(())
        })
        .unwrap();
    assert_eq!(expected.len(), 14);
    assert_eq!(
        store
            .map_apps_parallel(|context, map| Ok((context, map)))
            .unwrap(),
        expected
    );

    // The later range can fail immediately while an earlier range is still reading.
    fs::write(shards.shard_path(128), fixture(129, &[], &[])).unwrap();
    let mut corrupt = fs::read(shards.shard_path(31)).unwrap();
    *corrupt.last_mut().unwrap() ^= 1;
    fs::write(shards.shard_path(31), corrupt).unwrap();
    let scan = || store.map_apps_parallel(|_, _| Ok(()));
    assert!(matches!(
        scan(),
        Err(VdfError::Sha1Mismatch { appid }) if appid == expected[3].0.info.appid
    ));
    fs::remove_file(shards.shard_path(31)).unwrap();
    assert!(matches!(scan(), Err(VdfError::InvalidShard(_))));
}

#[test]
fn monolithic_fast_scan_skips_payloads_but_validates_entry_boundaries() {
    let temp = TempDir::new();
    let path = temp.0.join("appinfo.vdf");
    assert!(matches!(MonolithicStore::open(&path), Err(VdfError::Io(_))));
    fs::write(&path, [0; 4]).unwrap();
    assert!(matches!(
        MonolithicStore::open(&path),
        Err(VdfError::InvalidMagic(0))
    ));
    for (magic, start) in [(MAGIC_V40, 8), (MAGIC_V41, 16)] {
        let mut bytes = monolithic_fixture(magic, &[], &[(42, &[8; 32768]), (1, &[8])]);
        bytes[start + 68] ^= 1;
        fs::write(&path, &bytes).unwrap();
        let store = MonolithicStore::open(&path).unwrap();
        assert_eq!(store.path(), path);
        assert_eq!(store.version(), AppInfoVersion::from_magic(magic));
        assert_eq!(store.list_app_ids().unwrap(), [1, 42]);
        assert!(matches!(
            store.load(),
            Err(VdfError::Sha1Mismatch { appid: 42 })
        ));
        bytes[start + 4..start + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        fs::write(&path, bytes).unwrap();
        assert!(matches!(
            store.list_app_ids(),
            Err(VdfError::InvalidDataRange { appid: 42 })
        ));
    }
}

#[test]
fn fast_id_lists_are_unique_while_full_loads_reject_duplicate_records() {
    let temp = TempDir::new();
    let path = temp.0.join("appinfo.vdf");
    for magic in [MAGIC_V40, MAGIC_V41] {
        let bytes = monolithic_fixture(magic, &[], &[(9, &[8]), (1, &[8]), (9, &[8])]);
        fs::write(&path, bytes).unwrap();
        let store = MonolithicStore::open(&path).unwrap();
        assert_eq!(store.list_app_ids().unwrap(), [1, 9]);
        assert!(matches!(
            store.load(),
            Err(VdfError::DuplicateAppId { appid: 9 })
        ));
    }
}
