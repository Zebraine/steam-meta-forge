use sha1::{Digest, Sha1};

use crate::{
    AppInfoVersion, AppPayload, MAGIC_V40, MAGIC_V41, MAGIC_V42, MonolithicAppInfo,
    MonolithicHeader, VdfError, VdfMap, VdfValue,
};

// Build the wire layout independently from both production encoders.
pub(super) fn fixture(magic: u32, keys: &[&str], apps: &[(u32, &[u8])]) -> Vec<u8> {
    let mut bytes = magic.to_le_bytes().to_vec();
    bytes.extend(3u32.to_le_bytes());
    if magic == MAGIC_V41 {
        bytes.extend([0; 8]);
    }
    for &(appid, payload) in apps {
        bytes.extend(appid.to_le_bytes());
        bytes.extend((60 + payload.len() as u32).to_le_bytes());
        bytes.extend(0x1234_5678u32.to_le_bytes());
        bytes.extend(0x1234_abcdu32.to_le_bytes());
        bytes.extend(0x0123_4567_89ab_cdefu64.to_le_bytes());
        bytes.extend([appid as u8; 20]);
        bytes.extend((appid + 1).to_le_bytes());
        bytes.extend(Sha1::digest(payload));
        bytes.extend(payload);
    }
    bytes.extend(0u32.to_le_bytes());
    if magic == MAGIC_V41 {
        let offset = bytes.len() as i64;
        bytes[8..16].copy_from_slice(&offset.to_le_bytes());
        bytes.extend((keys.len() as u32).to_le_bytes());
        for key in keys {
            bytes.extend(key.as_bytes());
            bytes.push(0);
        }
    }
    bytes
}

const KEYS: [&str; 5] = ["title", "unused", "name", "name", "孤立"];

fn multi(magic: u32) -> Vec<u8> {
    match magic {
        MAGIC_V40 => fixture(
            magic,
            &[],
            &[
                (299, b"\x01title\0original\0\x0b"),
                (286, b"\x01name\0\xff\0\x0b"),
            ],
        ),
        MAGIC_V41 => fixture(
            magic,
            &KEYS,
            &[
                (299, b"\x01\0\0\0\0original\0\x0b"),
                (286, b"\x01\x03\0\0\0\xff\0\x0b"),
            ],
        ),
        _ => unreachable!(),
    }
}

fn table_offset(bytes: &[u8]) -> usize {
    i64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize
}

fn record(bytes: &[u8], start: usize) -> &[u8] {
    let size = u32::from_le_bytes(bytes[start + 4..start + 8].try_into().unwrap());
    &bytes[start..start + 8 + size as usize]
}

#[test]
fn empty_caches_have_exact_headers_and_terminators() {
    for (magic, version, offset, len) in [
        (MAGIC_V40, AppInfoVersion::V40, None, 12),
        (MAGIC_V41, AppInfoVersion::V41, Some(20), 24),
    ] {
        let bytes = fixture(magic, &[], &[]);
        assert_eq!(bytes.len(), len);
        let source = MonolithicAppInfo::from_bytes(&bytes).unwrap();
        assert_eq!(
            *source.header(),
            MonolithicHeader {
                version,
                universe: 3,
                string_table_offset: offset,
            }
        );
        assert_eq!(source.version(), version);
        assert!(source.entries().is_empty());
        assert!(source.string_table().is_empty());
        assert_eq!(source.to_bytes().unwrap(), bytes);
        assert_eq!(source.compact_to_bytes().unwrap(), bytes);
    }
}

#[test]
fn both_formats_preserve_file_order_all_metadata_and_noncanonical_payloads() {
    for magic in [MAGIC_V40, MAGIC_V41] {
        let bytes = multi(magic);
        let mut source = MonolithicAppInfo::from_bytes(&bytes).unwrap();
        assert_eq!(
            source.entries().iter().map(|e| e.appid).collect::<Vec<_>>(),
            [299, 286]
        );
        for entry in source.entries() {
            assert_eq!(entry.info_state, 0x1234_5678);
            assert_eq!(entry.text_vdf_sha1, [entry.appid as u8; 20]);
            let info = entry.info();
            assert_eq!(info.appid, entry.appid);
            assert_eq!(info.last_updated, Some(0x1234_abcd));
            assert_eq!(info.access_token, Some(0x0123_4567_89ab_cdef));
            assert_eq!(info.change_number, Some(entry.appid + 1));
            let AppPayload::Raw(payload) = &entry.payload else {
                panic!("expected raw payload")
            };
            assert_eq!(info.binary_vdf_sha1[..], Sha1::digest(payload)[..]);
        }
        assert_eq!(
            source.parse_app(286).unwrap().unwrap().get("name"),
            Some(&VdfValue::RawString(vec![0xff]))
        );
        assert!(source.parse_app(999).unwrap().is_none());
        assert!(matches!(
            source.set_app_vdf(999, VdfMap::new()),
            Err(VdfError::AppNotFound { appid: 999 })
        ));
        assert_eq!(source.to_bytes().unwrap(), bytes);
    }
}

#[test]
fn edits_recompute_size_and_digest_but_leave_sibling_records_byte_identical() {
    for (magic, start) in [(MAGIC_V40, 8), (MAGIC_V41, 16)] {
        let bytes = multi(magic);
        let mut source = MonolithicAppInfo::from_bytes(&bytes).unwrap();
        let mut map = source.parse_app(299).unwrap().unwrap();
        assert_eq!(map.get("title").unwrap().as_str(), Some("original"));
        map.set("title", VdfValue::String("modified and longer".into()));
        map.set_path(&["group", "new"], VdfValue::Int32(3)).unwrap();
        map.set("new", VdfValue::String("inline".into()));
        source.set_app_vdf(299, map.clone()).unwrap();
        assert_eq!(source.parse_app(299).unwrap(), Some(map.clone()));
        assert!(matches!(
            source.app(299).unwrap().payload,
            AppPayload::Modified(_)
        ));

        let saved = source.to_bytes().unwrap();
        assert_eq!(saved, source.to_bytes().unwrap());
        let old = record(&bytes, start);
        let new = record(&saved, start);
        assert!(new.len() > old.len());
        assert_eq!(&old[8..48], &new[8..48]);
        assert_ne!(&old[48..68], &new[48..68]);
        assert_eq!(&new[48..68], &Sha1::digest(&new[68..])[..]);
        let sibling = record(&saved, start + new.len());
        assert_eq!(sibling, record(&bytes, start + old.len()));
        let loaded = MonolithicAppInfo::from_bytes(&saved).unwrap();
        assert_eq!(source.app(286), loaded.app(286));
        assert_eq!(loaded.parse_app(299).unwrap(), Some(map));
        assert_eq!(loaded.to_bytes().unwrap(), saved);
        if magic == MAGIC_V41 {
            assert_eq!(&loaded.string_table()[..KEYS.len()], KEYS);
            assert_eq!(&loaded.string_table()[KEYS.len()..], ["group", "new"]);
            assert_eq!(table_offset(&saved), start + new.len() + sibling.len() + 4);
            assert_eq!(
                table_offset(&saved),
                table_offset(&bytes) + new.len() - old.len()
            );
            assert!(new[68..].starts_with(b"\x01\0\0\0\0modified and longer\0"));
        } else {
            assert!(loaded.string_table().is_empty());
            assert!(new[68..].starts_with(b"\x01title\0modified and longer\0"));
            assert_eq!(saved.len(), start + new.len() + sibling.len() + 4);
        }
    }
}

#[test]
fn v40_round_trips_every_inline_value_type() {
    use VdfValue::*;
    let mut source = MonolithicAppInfo::from_bytes(&multi(MAGIC_V40)).unwrap();
    let mut map = VdfMap::new();
    map.set_path(&["目录", "name"], String("游戏".into()))
        .unwrap();
    map.entries_mut().extend([
        ("raw".into(), RawString(vec![0x80, 0xff])),
        ("i".into(), Int32(i32::MIN)),
        ("f".into(), Float32(f32::from_bits(0x7fa1_2345))),
        ("f".into(), Float32(-0.0)),
        ("p".into(), Pointer(0xdead_beef)),
        ("w".into(), WideString(vec![0x4e2d, 0xd800, 0x0100])),
        ("c".into(), Color([0, 128, 64, 255])),
        ("u".into(), Uint64(u64::MAX)),
    ]);
    source.set_app_vdf(299, map.clone()).unwrap();
    let bytes = source.to_bytes().unwrap();
    let loaded = MonolithicAppInfo::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.parse_app(299).unwrap(), Some(map));
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
}

#[test]
fn compaction_reencodes_all_apps_and_removes_orphaned_and_duplicate_keys() {
    for magic in [MAGIC_V40, MAGIC_V41] {
        let mut source = MonolithicAppInfo::from_bytes(&multi(magic)).unwrap();
        let mut map = VdfMap::new();
        map.set("name", VdfValue::String("changed".into()));
        source.set_app_vdf(299, map).unwrap();
        let compact = MonolithicAppInfo::from_bytes(&source.compact_to_bytes().unwrap()).unwrap();
        if magic == MAGIC_V41 {
            assert_eq!(compact.string_table(), ["name"]);
            assert_eq!(source.string_table(), KEYS);
        } else {
            assert!(compact.string_table().is_empty());
        }
        // The untouched sibling's alternate end marker must be normalized too.
        assert_ne!(source.app(286), compact.app(286));
        for appid in [299, 286] {
            assert_eq!(
                compact.parse_app(appid).unwrap(),
                source.parse_app(appid).unwrap()
            );
        }
        assert_eq!(
            compact.compact_to_bytes().unwrap(),
            compact.to_bytes().unwrap()
        );
    }
}

#[test]
fn v41_new_keys_are_shared_across_app_edits_in_file_order() {
    let mut source = MonolithicAppInfo::from_bytes(&multi(MAGIC_V41)).unwrap();
    for (id, key) in [(286, "last"), (299, "first")] {
        let mut map = VdfMap::new();
        map.set(key, VdfValue::Int32(42));
        map.set("shared", VdfValue::Int32(-1));
        source.set_app_vdf(id, map).unwrap();
    }
    let loaded = MonolithicAppInfo::from_bytes(&source.to_bytes().unwrap()).unwrap();
    assert_eq!(
        &loaded.string_table()[KEYS.len()..],
        ["first", "shared", "last"]
    );
    for id in [299, 286] {
        assert_eq!(loaded.parse_app(id).unwrap(), source.parse_app(id).unwrap());
    }
}

#[test]
fn v41_absolute_offset_preserves_padding_before_the_table() {
    let mut bytes = multi(MAGIC_V41);
    let offset = table_offset(&bytes);
    bytes.splice(offset..offset, [0x22, 0x33]);
    bytes[8..16].copy_from_slice(&(offset as i64 + 2).to_le_bytes());
    let source = MonolithicAppInfo::from_bytes(&bytes).unwrap();
    assert_eq!(source.string_table(), KEYS);
    assert_eq!(source.to_bytes().unwrap(), bytes);
}

#[test]
fn magic_sizes_duplicates_and_digests_are_checked_on_load() {
    assert!(matches!(
        MonolithicAppInfo::from_bytes(&[0; 4]),
        Err(VdfError::InvalidMagic(0))
    ));
    assert!(matches!(
        MonolithicAppInfo::from_bytes(&MAGIC_V42.to_le_bytes()),
        Err(VdfError::UnsupportedVersion {
            version: AppInfoVersion::V42
        })
    ));
    for (magic, start) in [(MAGIC_V40, 8), (MAGIC_V41, 16)] {
        let bytes = multi(magic);
        for size in [59u32, u32::MAX] {
            let mut bad = bytes.clone();
            bad[start + 4..start + 8].copy_from_slice(&size.to_le_bytes());
            assert!(matches!(
                MonolithicAppInfo::from_bytes(&bad),
                Err(VdfError::InvalidDataRange { appid: 299 })
            ));
        }
        let second = start + record(&bytes, start).len();
        let mut duplicate = bytes.clone();
        duplicate[second..second + 4].copy_from_slice(&299u32.to_le_bytes());
        assert!(matches!(
            MonolithicAppInfo::from_bytes(&duplicate),
            Err(VdfError::DuplicateAppId { appid: 299 })
        ));
        for pos in [second + 48, second + 68] {
            let mut bad = bytes.clone();
            bad[pos] ^= 1;
            assert!(matches!(
                MonolithicAppInfo::from_bytes(&bad),
                Err(VdfError::Sha1Mismatch { appid: 286 })
            ));
        }
    }
}

#[test]
fn every_truncation_and_trailing_junk_are_rejected() {
    for magic in [MAGIC_V40, MAGIC_V41] {
        let mut bytes = multi(magic);
        for end in 0..bytes.len() {
            assert!(
                MonolithicAppInfo::from_bytes(&bytes[..end]).is_err(),
                "accepted prefix of {end} bytes"
            );
        }
        bytes.extend([1, 2, 3]);
        assert!(matches!(
            MonolithicAppInfo::from_bytes(&bytes),
            Err(VdfError::TrailingBytes(3))
        ));
    }
}

#[test]
fn v41_rejects_invalid_offsets_table_overlap_and_malformed_strings() {
    let bytes = multi(MAGIC_V41);
    let table = table_offset(&bytes);
    for offset in [
        -1,
        0,
        19,
        bytes.len() as i64 - 3,
        bytes.len() as i64 + 1,
        i64::MAX,
    ] {
        let mut bad = bytes.clone();
        bad[8..16].copy_from_slice(&offset.to_le_bytes());
        assert!(matches!(
            MonolithicAppInfo::from_bytes(&bad),
            Err(VdfError::InvalidMonolithic(_))
        ));
    }
    let mut bad = bytes.clone();
    bad[8..16].copy_from_slice(&(table as i64 - 5).to_le_bytes());
    assert!(matches!(
        MonolithicAppInfo::from_bytes(&bad),
        Err(VdfError::InvalidDataRange { appid: 286 })
    ));
    let mut bad = bytes.clone();
    bad[table..table + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        MonolithicAppInfo::from_bytes(&bad),
        Err(VdfError::Truncated)
    ));
    let mut bad = bytes;
    bad[table + 4] = 0xff;
    assert!(matches!(
        MonolithicAppInfo::from_bytes(&bad),
        Err(VdfError::InvalidUtf8(_))
    ));
}

#[test]
fn v41_bad_string_indices_are_reported_when_decoding_the_payload() {
    let bytes = fixture(MAGIC_V41, &["valid"], &[(1, b"\x01\x01\0\0\0x\0\x08")]);
    let source = MonolithicAppInfo::from_bytes(&bytes).unwrap();
    assert_eq!(source.to_bytes().unwrap(), bytes);
    assert!(matches!(
        source.parse_app(1),
        Err(VdfError::InvalidStringIndex(1))
    ));
    assert!(matches!(
        source.compact_to_bytes(),
        Err(VdfError::InvalidStringIndex(1))
    ));
}

#[test]
fn minimum_size_records_are_opaque_until_decoded() {
    for magic in [MAGIC_V40, MAGIC_V41] {
        let bytes = fixture(magic, &[], &[(1, &[]), (2, &[8])]);
        let mut source = MonolithicAppInfo::from_bytes(&bytes).unwrap();
        assert_eq!(source.to_bytes().unwrap(), bytes);
        assert!(matches!(source.parse_app(1), Err(VdfError::Truncated)));
        let mut map = VdfMap::new();
        map.set("key", VdfValue::Int32(1));
        source.set_app_vdf(2, map).unwrap();
        let saved = MonolithicAppInfo::from_bytes(&source.to_bytes().unwrap()).unwrap();
        assert_eq!(source.app(1), saved.app(1));
        assert!(matches!(
            source.compact_to_bytes(),
            Err(VdfError::Truncated)
        ));
    }
}
