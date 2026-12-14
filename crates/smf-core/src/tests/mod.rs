mod artwork;
mod assets;
mod bundles;
mod catalog;
mod icons;
mod metadata;
mod monolithic;
mod patch;
mod persistence;
mod planning;
mod profile;
mod settings;
mod steam_users;
mod workspace;

use std::fs;

use sha1::{Digest, Sha1};
use smf_vdf::{
    KeyEncoding, MAGIC_V42, V42Store, VdfMap, VdfValue, encode_binary, shard_index_for_app,
};
use tempfile::{TempDir, tempdir};

#[test]
fn version_matches_vdf() {
    assert_eq!(crate::VERSION, smf_vdf::VERSION);
}

const NAME: &[&str] = &["appinfo", "common", "name"];

fn text(value: &str) -> VdfValue {
    VdfValue::String(value.to_owned())
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
        }
    }
    !crc
}

// Build the v42 container in memory, including opaque metadata, an unused
// key and noncanonical terminators to detect accidental sibling re-encoding.
pub(crate) fn fixture(shard: u8, ids: &[u32]) -> Vec<u8> {
    let mut keys = vec!["unused".to_owned()];
    let mut index = Vec::new();
    let mut data = Vec::new();
    for &id in ids {
        assert_eq!(shard_index_for_app(id), shard);
        let mut map = VdfMap::new();
        map.set_path(NAME, text(&format!("Game {id}"))).unwrap();
        let mut payload = encode_binary(&map, KeyEncoding::StringTable, &mut keys).unwrap();
        *payload.last_mut().unwrap() = 0x0b;
        for word in [id, data.len() as u32, 20 + payload.len() as u32, 16] {
            index.extend(word.to_le_bytes());
        }
        index.extend([id as u8; 16]);
        data.extend(Sha1::digest(&payload));
        data.extend(payload);
    }
    let index_size = index.len();
    for key in &keys {
        index.extend(key.as_bytes());
        index.push(0);
    }
    let mut bytes = Vec::new();
    for word in [
        MAGIC_V42,
        1,
        u32::from(shard),
        256,
        ids.len() as u32,
        index_size as u32,
        keys.len() as u32,
        (index.len() - index_size) as u32,
        data.len() as u32,
        crc32(&index),
    ] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(crc32(&bytes).to_le_bytes());
    bytes.extend(index);
    bytes.extend(data);
    bytes
}

fn cache() -> (TempDir, V42Store) {
    let temp = tempdir().unwrap();
    let dir = temp.path().join("appinfo");
    fs::create_dir(&dir).unwrap();
    let store = V42Store::open(dir).unwrap();
    fs::write(store.shard_path(0), fixture(0, &[286, 299])).unwrap();
    fs::write(store.shard_path(2), fixture(2, &[87])).unwrap();
    fs::write(store.shard_path(3), fixture(3, &[142])).unwrap();
    (temp, store)
}
