use std::{
    fs,
    path::{Path, PathBuf},
};

use smf_vdf::{MAGIC_V42, Shard, V42Store, VdfMap, VdfValue, shard_index_for_app};
use tempfile::{TempDir, tempdir};

pub fn steam_root(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library")
            .join("Application Support")
            .join("Steam")
    } else if cfg!(target_os = "linux") {
        home.join(".local").join("share").join("Steam")
    } else {
        home.join("Steam")
    }
}

pub fn cache() -> (TempDir, V42Store) {
    let home = tempdir().unwrap();
    let dir = steam_root(home.path()).join("appcache").join("appinfo");
    fs::create_dir_all(&dir).unwrap();
    let store = V42Store::open(dir).unwrap();
    let apps = [(286, "Orchard", "Game"), (299, "Orchard Tools", "Tool")];
    write_shard(&store, 0, &apps);
    write_shard(&store, 2, &[(87, "Café Pack", "DLC")]);
    (home, store)
}

fn write_shard(store: &V42Store, index: u8, apps: &[(u32, &str, &str)]) {
    let mut shard = seed(index, apps);
    for &(id, name, app_type) in apps {
        let mut map = VdfMap::new();
        for (key, value) in [("name", name), ("type", app_type)] {
            map.set_path(&["appinfo", "common", key], VdfValue::String(value.into()))
                .unwrap();
        }
        if id == 286 {
            for (key, exe) in [("0", "game"), ("2", "editor")] {
                map.set_path(
                    &["appinfo", "config", "launch", key, "executable"],
                    VdfValue::String(exe.into()),
                )
                .unwrap();
            }
            map.set_path(
                &["appinfo", "config", "launch", "0", "legacy"],
                VdfValue::Int32(7),
            )
            .unwrap();
        }
        shard.set_app_vdf(id, map).unwrap();
    }
    fs::write(store.shard_path(index), shard.to_bytes().unwrap()).unwrap();
}

// SHA-1 of an empty VDF map (one byte, 0x08).
pub const EMPTY_MAP_SHA1: [u8; 20] = [
    0x8d, 0x88, 0x3f, 0x15, 0x77, 0xca, 0x8c, 0x33, 0x4b, 0x7c, 0x6d, 0x75, 0xcc, 0xb7, 0x12, 0x09,
    0xd7, 0x1c, 0xed, 0x13,
];

// Seed the encoder with empty maps and an unused key. The production Shard
// writer builds all actual app payloads and checksums.
fn seed(shard: u8, apps: &[(u32, &str, &str)]) -> Shard {
    let mut index = Vec::new();
    let mut data = Vec::new();
    for &(id, _, _) in apps {
        assert_eq!(shard_index_for_app(id), shard);
        for word in [id, data.len() as u32, 21, 0] {
            index.extend(word.to_le_bytes());
        }
        data.extend(EMPTY_MAP_SHA1);
        data.push(0x08);
    }
    let size = index.len() as u32;
    index.extend(b"unused\0");
    let mut bytes = Vec::new();
    for word in [
        MAGIC_V42,
        1,
        u32::from(shard),
        256,
        apps.len() as u32,
        size,
        1,
        7,
        data.len() as u32,
        crc32(&index),
    ] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(crc32(&bytes).to_le_bytes());
    bytes.extend(index);
    bytes.extend(data);
    Shard::from_bytes(&bytes).unwrap()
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
