use sha1::{Digest, Sha1};

use crate::{
    AppInfoVersion, AppPayload, MAGIC_V40, MAGIC_V41, Shard, VdfError, VdfMap, VdfValue,
    shard_filename, shard_index_for_app,
};

fn word(bytes: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap())
}

fn put(bytes: &mut [u8], pos: usize, value: u32) {
    bytes[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
}

fn data_start(bytes: &[u8]) -> usize {
    44 + word(bytes, 20) as usize + word(bytes, 28) as usize
}

fn refresh_crcs(bytes: &mut [u8]) {
    let combined = crc32fast::hash(&bytes[44..data_start(bytes)]);
    put(bytes, 36, combined);
    let header = crc32fast::hash(&bytes[..40]);
    put(bytes, 40, header);
}

// Hand-assemble fixtures without invoking either production encoder.
pub(super) fn fixture(shard: u8, keys: &[&str], apps: &[(u32, usize, &[u8])]) -> Vec<u8> {
    let mut bytes = vec![0; 44];
    let mut data = vec![];
    for &(appid, meta_size, payload) in apps {
        bytes.extend(appid.to_le_bytes());
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend((20 + payload.len() as u32).to_le_bytes());
        bytes.extend((meta_size as u32).to_le_bytes());
        let mut meta = vec![0; 16];
        put(&mut meta, 0, appid + 1);
        put(&mut meta, 4, 0x1234_abcd);
        meta[8..].copy_from_slice(&0x0123_4567_89ab_cdef_u64.to_le_bytes());
        meta.resize(meta_size, appid as u8);
        bytes.extend(meta);
        data.extend(Sha1::digest(payload));
        data.extend(payload);
    }
    let table_start = bytes.len();
    for key in keys {
        bytes.extend(key.as_bytes());
        bytes.push(0);
    }
    let table_size = bytes.len() - table_start;
    put(&mut bytes, 0, 0x0756_442a);
    put(&mut bytes, 4, 1);
    put(&mut bytes, 8, shard.into());
    put(&mut bytes, 12, 256);
    put(&mut bytes, 16, apps.len() as u32);
    put(&mut bytes, 20, (table_start - 44) as u32);
    put(&mut bytes, 24, keys.len() as u32);
    put(&mut bytes, 28, table_size as u32);
    put(&mut bytes, 32, data.len() as u32);
    bytes.extend(data);
    refresh_crcs(&mut bytes);
    bytes
}

const KEYS: [&str; 5] = ["name", "group", "name", "old", "unused"];
const IDS: [u32; 3] = [286, 299, 375];
const SECOND: usize = 44 + 16 + 64;
const THIRD: usize = SECOND + 16 + 68;

fn multi() -> Vec<u8> {
    fixture(
        0,
        &KEYS,
        &[
            (286, 64, b"\x01\x02\0\0\0\xff\xfe\0\x0b"),
            (299, 68, b"\x00\x01\0\0\0\x01\x03\0\0\0initial\0\x08\x08"),
            (375, 72, b"\x02\0\0\0\0\xff\xff\xff\xff\x08"),
        ],
    )
}

#[test]
fn known_shard_routes_and_names() {
    for (appid, expected) in [(3328570, 2), (367450, 0), (379430, 0), (u32::MAX, 0x39)] {
        assert_eq!(shard_index_for_app(appid), expected);
    }
    assert_eq!(shard_filename(0), "appinfo_00.vdf");
    assert_eq!(shard_filename(2), "appinfo_02.vdf");
    assert_eq!(shard_filename(0xaf), "appinfo_af.vdf");
}

#[test]
fn empty_shard_is_exactly_44_bytes() {
    let bytes = fixture(0, &[], &[]);
    assert_eq!(bytes.len(), 44);
    assert_eq!(word(&bytes, 36), 0);
    assert_eq!(word(&bytes, 40), 0x51a3_995e);
    let shard = Shard::from_bytes(&bytes).unwrap();
    assert_eq!(shard.header().app_count, 0);
    assert!(shard.entries().is_empty());
    assert!(shard.string_table().is_empty());
    assert_eq!(shard.to_bytes().unwrap(), bytes);
    assert_eq!(shard.compact_to_bytes().unwrap(), bytes);
}

#[test]
fn no_op_preserves_duplicate_indices_alternate_terminators_and_variable_meta() {
    let bytes = multi();
    let mut shard = Shard::from_bytes(&bytes).unwrap();
    assert_eq!(shard.string_table(), KEYS);
    for (entry, size) in shard.entries().iter().zip([64, 68, 72]) {
        assert_eq!(entry.raw_meta.len(), size);
        assert_eq!(entry.change_number(), Some(entry.appid + 1));
        assert_eq!(entry.last_updated(), Some(0x1234_abcd));
        assert_eq!(entry.access_token(), Some(0x0123_4567_89ab_cdef));
        assert!(shard.parse_app(entry.appid).unwrap().is_some());
        assert!(matches!(entry.payload, AppPayload::Raw(_)));
    }
    assert!(shard.parse_app(436).unwrap().is_none());
    assert!(matches!(
        shard.set_app_vdf(436, VdfMap::new()),
        Err(VdfError::AppNotFound { appid: 436 })
    ));
    assert_eq!(shard.to_bytes().unwrap(), bytes);
}

#[test]
fn short_meta_is_opaque() {
    for size in [0, 4, 8, 15] {
        let bytes = fixture(0, &[], &[(286, size, &[8])]);
        let shard = Shard::from_bytes(&bytes).unwrap();
        let entry = shard.app(286).unwrap();
        assert_eq!(entry.change_number(), None);
        assert_eq!(entry.last_updated(), None);
        assert_eq!(entry.access_token(), None);
        assert_eq!(shard.to_bytes().unwrap(), bytes);
    }
}

#[test]
fn editing_one_app_passes_through_every_other_blob_and_appends_only_new_keys() {
    let original = multi();
    let mut shard = Shard::from_bytes(&original).unwrap();
    let mut map = shard.parse_app(299).unwrap().unwrap();
    map.set_path(&["group", "old"], VdfValue::String("changed".into()))
        .unwrap();
    map.set_path(&["group", "new"], VdfValue::String("inline".into()))
        .unwrap();
    map.set("new", VdfValue::Int32(42));
    shard.set_app_vdf(299, map.clone()).unwrap();
    assert_eq!(shard.parse_app(299).unwrap(), Some(map.clone()));
    assert!(matches!(
        shard.app(299).unwrap().payload,
        AppPayload::Modified(_)
    ));

    let saved = shard.to_bytes().unwrap();
    assert_eq!(saved, shard.to_bytes().unwrap());
    assert_eq!(
        word(&saved, 36),
        crc32fast::hash(&saved[44..data_start(&saved)])
    );
    assert_eq!(word(&saved, 40), crc32fast::hash(&saved[..40]));
    assert_eq!(saved.len(), data_start(&saved) + word(&saved, 32) as usize);
    assert_eq!(
        word(&saved, THIRD + 4),
        word(&saved, SECOND + 4) + word(&saved, SECOND + 8)
    );
    assert!(word(&saved, THIRD + 4) > word(&original, THIRD + 4));

    let reloaded = Shard::from_bytes(&saved).unwrap();
    assert_eq!(&reloaded.string_table()[..KEYS.len()], KEYS);
    assert_eq!(&reloaded.string_table()[KEYS.len()..], ["new"]);
    for appid in [286, 375] {
        assert_eq!(shard.app(appid), reloaded.app(appid));
    }
    let before = shard.app(299).unwrap();
    let after = reloaded.app(299).unwrap();
    assert_eq!(before.raw_meta, after.raw_meta);
    assert_ne!(before.binary_vdf_sha1, after.binary_vdf_sha1);
    let AppPayload::Raw(payload) = &after.payload else {
        panic!("expected raw payload")
    };
    assert_eq!(after.binary_vdf_sha1[..], Sha1::digest(payload)[..]);
    assert_eq!(reloaded.parse_app(299).unwrap(), Some(map));
    assert_eq!(reloaded.to_bytes().unwrap(), saved);
}

#[test]
fn new_keys_are_shared_across_edits_in_app_id_order() {
    let mut shard = Shard::from_bytes(&multi()).unwrap();
    for (appid, key) in [(375, "last"), (286, "first")] {
        let mut map = VdfMap::new();
        map.set(key, VdfValue::Int32(1));
        map.set("shared", VdfValue::Uint64(u64::from(appid)));
        shard.set_app_vdf(appid, map).unwrap();
    }
    let updated = Shard::from_bytes(&shard.to_bytes().unwrap()).unwrap();
    assert_eq!(&updated.string_table()[..KEYS.len()], KEYS);
    assert_eq!(
        &updated.string_table()[KEYS.len()..],
        ["first", "shared", "last"]
    );
    for id in IDS {
        assert_eq!(shard.parse_app(id).unwrap(), updated.parse_app(id).unwrap());
    }
}

#[test]
fn compaction_rebuilds_the_table_and_preserves_all_maps() {
    let mut shard = Shard::from_bytes(&multi()).unwrap();
    let mut map = shard.parse_app(299).unwrap().unwrap();
    assert!(map.remove_path(&["group", "old"]).is_some());
    shard.set_app_vdf(299, map).unwrap();
    let compact = Shard::from_bytes(&shard.compact_to_bytes().unwrap()).unwrap();
    assert_eq!(compact.string_table(), ["name", "group"]);
    assert_eq!(shard.string_table(), KEYS);
    for appid in IDS {
        assert_eq!(
            shard.parse_app(appid).unwrap(),
            compact.parse_app(appid).unwrap()
        );
        assert_eq!(
            shard.app(appid).unwrap().raw_meta,
            compact.app(appid).unwrap().raw_meta
        );
    }
    assert_eq!(
        compact.to_bytes().unwrap(),
        compact.compact_to_bytes().unwrap()
    );
}

#[test]
fn invalid_vdf_is_opaque_until_requested() {
    let bytes = fixture(
        0,
        &[],
        &[(286, 16, &[1, 7, 0, 0, 0, 0, 8]), (299, 16, &[8])],
    );
    let mut shard = Shard::from_bytes(&bytes).unwrap();
    assert!(matches!(
        shard.parse_app(286),
        Err(VdfError::InvalidStringIndex(7))
    ));
    assert_eq!(shard.to_bytes().unwrap(), bytes);
    shard.set_app_vdf(299, VdfMap::new()).unwrap();
    let reloaded = Shard::from_bytes(&shard.to_bytes().unwrap()).unwrap();
    assert_eq!(reloaded.app(286), shard.app(286));
    assert!(matches!(
        shard.compact_to_bytes(),
        Err(VdfError::InvalidStringIndex(7))
    ));
}

#[test]
fn noncontiguous_and_reordered_data_round_trips_until_an_edit() {
    let mut bytes = fixture(0, &[], &[(286, 0, &[8]), (299, 0, &[11])]);
    let start = data_start(&bytes);
    bytes.splice(start + 21..start + 21, [0xaa, 0xbb]);
    put(&mut bytes, 32, 44);
    put(&mut bytes, 48, 23);
    put(&mut bytes, 64, 0);
    refresh_crcs(&mut bytes);
    let mut shard = Shard::from_bytes(&bytes).unwrap();
    assert_eq!(shard.app(286).unwrap().payload, AppPayload::Raw(vec![11]));
    assert_eq!(shard.to_bytes().unwrap(), bytes);
    shard.set_app_vdf(286, VdfMap::new()).unwrap();
    let packed = shard.to_bytes().unwrap();
    assert_eq!(word(&packed, 48), 0);
    assert_eq!(word(&packed, 64), 21);
    assert_eq!(word(&packed, 32), 42);
    Shard::from_bytes(&packed).unwrap();
}

#[test]
fn magic_and_legacy_versions_are_distinguished() {
    assert!(matches!(
        Shard::from_bytes(&[0; 4]),
        Err(VdfError::InvalidMagic(0))
    ));
    for (magic, expected) in [
        (MAGIC_V40, AppInfoVersion::V40),
        (MAGIC_V41, AppInfoVersion::V41),
    ] {
        assert!(
            matches!(Shard::from_bytes(&magic.to_le_bytes()), Err(VdfError::UnsupportedVersion { version }) if version == expected)
        );
    }
}

#[test]
fn checksums_cover_their_exact_sections() {
    let bytes = multi();
    for pos in [4, 36, 40] {
        let mut bad = bytes.clone();
        bad[pos] ^= 1;
        assert!(matches!(
            Shard::from_bytes(&bad),
            Err(VdfError::HeaderCrcMismatch)
        ));
    }
    for pos in [44, SECOND + 16, data_start(&bytes) - 1] {
        let mut bad = bytes.clone();
        bad[pos] ^= 1;
        assert!(matches!(
            Shard::from_bytes(&bad),
            Err(VdfError::IndexAndStringsCrcMismatch)
        ));
    }
    for offset in [0, 20] {
        let mut bad = bytes.clone();
        bad[data_start(&bytes) + word(&bytes, SECOND + 4) as usize + offset] ^= 1;
        assert!(matches!(
            Shard::from_bytes(&bad),
            Err(VdfError::Sha1Mismatch { appid: 299 })
        ));
    }
}

#[test]
fn size_counts_and_index_ranges_are_checked_even_with_valid_crcs() {
    let mut bytes = multi();
    for end in 0..bytes.len() {
        assert!(
            Shard::from_bytes(&bytes[..end]).is_err(),
            "accepted prefix of length {end}"
        );
    }
    for (pos, value) in [
        (8, 256),
        (12, 0),
        (16, u32::MAX),
        (16, 1),
        (24, u32::MAX),
        (24, 4),
        (48, u32::MAX),
        (52, 19),
        (52, u32::MAX),
        (56, u32::MAX),
        (SECOND, 285),
        (SECOND, 286),
        (SECOND + 4, 0),
    ] {
        let mut bad = bytes.clone();
        put(&mut bad, pos, value);
        refresh_crcs(&mut bad);
        assert!(
            Shard::from_bytes(&bad).is_err(),
            "accepted {value} at offset {pos}"
        );
    }
    bytes.push(0);
    assert!(Shard::from_bytes(&bytes).is_err());
}

#[test]
fn string_table_must_contain_terminated_utf8_keys() {
    let mut bytes = multi();
    let last = data_start(&bytes) - 1;
    bytes[last] = b'x';
    refresh_crcs(&mut bytes);
    assert!(matches!(
        Shard::from_bytes(&bytes),
        Err(VdfError::Truncated)
    ));
    bytes[last] = 0;
    bytes[last - 1] = 0xff;
    refresh_crcs(&mut bytes);
    assert!(matches!(
        Shard::from_bytes(&bytes),
        Err(VdfError::InvalidUtf8(_))
    ));
}
