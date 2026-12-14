use std::fs;

use serde_json::json;
use smf_vdf::{MAGIC_V40, MAGIC_V41, MonolithicAppInfo};

use super::{Sandbox, support::EMPTY_MAP_SHA1};

// Reuse the sandbox's metadata and launch menu in a single-record legacy cache.
fn round_trip(magic: u32, label: &str) {
    let s = Sandbox::new();
    let (_, map) = s.store.load_app(286).unwrap().unwrap();
    let mut bytes = magic.to_le_bytes().to_vec();
    bytes.extend(1u32.to_le_bytes());
    if magic == MAGIC_V41 {
        // 16-byte header, one 69-byte record and the zero AppID.
        bytes.extend(89u64.to_le_bytes());
    }
    bytes.extend(286u32.to_le_bytes());
    bytes.extend(61u32.to_le_bytes());
    bytes.extend([0; 40]);
    bytes.extend(EMPTY_MAP_SHA1);
    bytes.push(8);
    bytes.extend(0u32.to_le_bytes());
    if magic == MAGIC_V41 {
        bytes.extend(0u32.to_le_bytes());
    }
    let mut source = MonolithicAppInfo::from_bytes(&bytes).unwrap();
    source.set_app_vdf(286, map).unwrap();
    let original = source.to_bytes().unwrap();
    let cache = s.home.path().join(".local/share/Steam/appcache");
    let path = cache.join("appinfo.vdf");
    fs::write(&path, &original).unwrap();
    // A migrated cache must keep using its shards even with this file present.
    assert_eq!(s.json(&["doctor"])["appinfo_version"], "V42");
    for index in [0, 2] {
        fs::remove_file(s.store.shard_path(index)).unwrap();
    }

    let doctor = s.json(&["doctor"]);
    assert_eq!(doctor["appinfo_version"], label.to_uppercase());
    assert_eq!(doctor["appinfo_path"], json!(path));
    assert_eq!(doctor["appinfo_dir"], json!(cache));
    assert_eq!(doctor["shard_count"], 0);
    assert_eq!(doctor["app_count"], 1);
    let output = s.ok(&["doctor"]);
    assert!(output.contains(&format!("Format: {label} (monolithic)")));
    assert!(output.contains(&format!("Appinfo: {}", path.display())));
    assert_eq!(s.json(&["list"])[0]["name"], "Orchard");
    assert_eq!(s.json(&["inspect", "286"])["name"], "Orchard");
    s.rename("286", "Edited");
    assert_eq!(
        s.json(&["inspect", "286", "--with-patch"])["name"],
        "Edited"
    );
    let plan = s.json(&["diff"]);
    assert_eq!(plan["version"], doctor["appinfo_version"]);
    assert_eq!(plan["shards"], json!({}));
    let app = &plan["monolithic_apps"][0];
    assert_eq!(app["appid"], 286);
    assert_eq!(app["shard"], json!(null));
    assert_eq!(app["changes"][0]["after"]["String"], "Edited");
    assert!(s.ok(&["diff"]).contains("appinfo.vdf\n  App 286"));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!s.backups().exists());

    let report = s.json(&["apply", "--force"]);
    assert_eq!(report["touched_monolithic"], true);
    assert_eq!(report["touched_shards"], json!([]));
    assert_eq!(report["applied_apps"], json!([286]));
    assert_eq!(s.json(&["inspect", "286"])["name"], "Edited");
    let edited = fs::read(&path).unwrap();
    assert_ne!(edited, original);
    assert_eq!(s.ok(&["apply", "-s", "--force", "--json"]), "");
    assert_eq!(fs::read(&path).unwrap(), edited);
    let list = s.json(&["backup", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], report["backup_id"]);
    assert_eq!(list[0]["file_count"], 1);
    assert_eq!(list[0]["monolithic"]["version"], doctor["appinfo_version"]);
    assert!(s.ok(&["backup", "list"]).contains("1 (monolithic)"));
    let restore = ["backup", "restore", "--latest", "--force"];
    let restored = s.json(&restore);
    assert_eq!(restored["restored_monolithic"], true);
    assert_eq!(restored["restored_shards"], json!([]));
    assert_eq!(fs::read(&path).unwrap(), original);

    assert!(
        s.ok(&["apply", "--force"])
            .contains("Changed file: appinfo.vdf")
    );
    assert!(s.ok(&restore).contains("Restored file: appinfo.vdf"));
    assert_eq!(s.ok(&["apply", "-s", "--force"]), "");
    assert_eq!(fs::read(&path).unwrap(), edited);
    s.ok(&restore);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn v41_commands_round_trip() {
    round_trip(MAGIC_V41, "v41");
}

#[test]
fn v40_commands_round_trip() {
    round_trip(MAGIC_V40, "v40");
}
