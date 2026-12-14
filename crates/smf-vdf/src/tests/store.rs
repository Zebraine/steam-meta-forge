use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::shard::fixture;
use crate::{
    AppInfoSource, AppInfoVersion, MAGIC_V40, MAGIC_V41, MAGIC_V42, V42Store, VdfError,
    detect_appinfo_source,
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
