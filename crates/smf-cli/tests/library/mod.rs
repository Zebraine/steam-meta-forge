use std::fs;

use serde_json::{Value, json};
use smf_core::{ProfileStore, VdfValue};

use super::Sandbox;

fn library() -> Sandbox {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    let root = s.home.path().join(".local/share/Steam");
    fs::create_dir(root.join("steamapps")).unwrap();
    fs::write(
        root.join("steamapps/libraryfolders.vdf"),
        r#"libraryfolders {
            0 { path "Main Library" apps { 286 5368709120 } }
            1 { path "Other Library" apps { 299 0 286 42 } }
        }"#,
    )
    .unwrap();
    let assets = root.join("appcache/librarycache/286");
    fs::create_dir_all(&assets).unwrap();
    for file in [
        "original.jpg",
        "preview.png",
        "en.jpg",
        "fr.jpg",
        "library_hero.jpg",
        "logo.png",
        "library_600x900.jpg",
    ] {
        fs::write(assets.join(file), []).unwrap();
    }
    let mut shard = s.store.load_shard(0).unwrap();
    let mut map = shard.parse_app(286).unwrap().unwrap();
    for (key, value) in [
        ("icon", "original"),
        ("controller_support", "full"),
        ("ReleaseState", "released"),
        ("parent", "87"),
    ] {
        map.set_path(&["appinfo", "common", key], VdfValue::String(value.into()))
            .unwrap();
    }
    for (lang, name, header) in [
        ("english", "Zesty Fruit", "en.jpg"),
        ("french", "Abricot", "fr.jpg"),
    ] {
        for (key, value) in [("name_localized", name), ("header_image", header)] {
            map.set_path(
                &["appinfo", "common", key, lang],
                VdfValue::String(value.into()),
            )
            .unwrap();
        }
    }
    map.set_path(
        &["appinfo", "config", "installdir"],
        VdfValue::String("Orchard".into()),
    )
    .unwrap();
    shard.set_app_vdf(286, map).unwrap();
    fs::write(s.store.shard_path(0), shard.to_bytes().unwrap()).unwrap();
    s
}

#[test]
fn doctor_and_catalog_use_the_library_index_and_stable_core_sorts() {
    let s = library();
    let root = s.home.path().join(".local/share/Steam");
    let info = s.json(&["doctor"]);
    assert_eq!(info["steam_root"], json!(root));
    assert_eq!(info["kind"], "Custom");
    assert_eq!(info["library_count"], 2);
    assert_eq!(info["installed_app_count"], 2);
    let doctor = s.ok(&["doctor"]);
    for label in [
        "Steam root:",
        "Kind: Custom",
        "Installed apps: 2",
        "Active profile: default",
    ] {
        assert!(doctor.contains(label), "{doctor}");
    }

    s.rename("299", "Edited");
    s.ok(&["patch", "disable", "299"]);
    for (sort, ids) in [
        ("appid", [87, 286, 299]),
        ("installed", [286, 299, 87]),
        ("modified", [299, 87, 286]),
        ("name", [87, 299, 286]),
    ] {
        let rows = s.json(&["list", "--sort", sort]);
        assert_eq!(
            rows.as_array()
                .unwrap()
                .iter()
                .map(|r| r["appid"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            ids,
            "{sort}"
        );
    }

    let rows = s.json(&["list", "--installed-only"]);
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(rows[0]["appid"], 286);
    assert_eq!(rows[0]["installed"], true);
    assert_eq!(
        rows[0]["icon_path"],
        json!(root.join("appcache/librarycache/286/original.jpg"))
    );
    assert_eq!(rows[0]["patch_state"], "-");
    assert_eq!(rows[1]["size_on_disk"], 0);
    assert_eq!(rows[1]["patch_state"], "disabled");
    let table = s.ok(&["list", "--installed-only"]);
    for label in ["INSTALLED", "yes", "disabled", "Zesty Fruit"] {
        assert!(table.contains(label), "{table}");
    }
    s.ok(&["patch", "enable", "299"]);
    let filtered = s.json(&[
        "list",
        "--installed-only",
        "--modified-only",
        "--sort",
        "name",
        "--limit",
        "1",
    ]);
    assert_eq!(filtered[0]["appid"], 299);
    assert_eq!(filtered[0]["patch_state"], "enabled");
    assert_eq!(
        s.json(&["list", "--sort", "installed", "--limit", "1"])[0]["appid"],
        286
    );
    assert_eq!(s.json(&["list", "--query", "zesty"])[0]["appid"], 286);
}

#[test]
fn inspect_reports_metadata_installation_and_artwork_for_the_requested_view() {
    let s = library();
    let dir = s
        .home
        .path()
        .join(".local/share/Steam/appcache/librarycache/286");
    s.ok(&[
        "patch",
        "set",
        "286",
        "--path",
        "appinfo/common/icon",
        "--value",
        "preview",
    ]);
    let plain = s.json(&["inspect", "286"]);
    assert_eq!(plain["installed"], true);
    assert_eq!(plain["install_folder"], "Main Library");
    assert_eq!(plain["installdir"], "Orchard");
    assert_eq!(plain["size_on_disk"], 5_368_709_120u64);
    assert_eq!(plain["controller_support"], "full");
    assert_eq!(plain["release_state"], "released");
    assert_eq!(plain["parent_appid"], 87);
    assert_eq!(plain["localized_names"]["french"], "Abricot");
    assert_eq!(
        plain["artwork"],
        json!({
            "icon": dir.join("original.jpg"),
            "header": dir.join("en.jpg"),
            "hero": dir.join("library_hero.jpg"),
            "logo": dir.join("logo.png"),
            "capsule": dir.join("library_600x900.jpg")
        })
    );
    let preview = s.json(&["inspect", "286", "--with-patch"]);
    assert_eq!(preview["artwork"]["icon"], json!(dir.join("preview.png")));
    let text = s.ok(&["inspect", "286", "--with-patch"]);
    for label in [
        "Installed: yes",
        "Main Library",
        "Size on disk: 5368709120 bytes (5.00 GiB)",
        "Controller support: full",
        "Release state: released",
        "Parent AppID: 87",
        "french: Abricot",
        "Artwork:",
        "preview.png",
        "en.jpg",
    ] {
        assert!(text.contains(label), "{text}");
    }
    let missing = s.ok(&["inspect", "87"]);
    assert!(missing.contains("Installed: no") && missing.contains("Artwork: none"));
}

#[test]
fn malformed_library_is_reported_but_raw_inspection_still_works() {
    let s = library();
    fs::write(
        s.home
            .path()
            .join(".local/share/Steam/steamapps/libraryfolders.vdf"),
        "libraryfolders {",
    )
    .unwrap();
    for args in [
        &["doctor"][..],
        &["list", "--installed-only"],
        &["inspect", "286"],
    ] {
        assert!(s.fail(args).contains("libraryfolders.vdf"));
    }
    let raw: smf_core::VdfMap =
        serde_json::from_value(s.json(&["inspect", "286", "--raw"])).unwrap();
    assert_eq!(raw, s.store.load_app(286).unwrap().unwrap().1);
}

#[test]
fn configuration_sets_root_and_languages_but_explicit_paths_take_precedence() {
    let s = library();
    let other = Sandbox::new();
    let configured = other.home.path().join(".local/share/Steam");
    let store = ProfileStore::open(s.home.path().join("settings")).unwrap();
    let mut state = store.ensure_initialized().unwrap();
    state.steam_root_override = Some(configured.clone());
    state.preferred_languages = vec!["french".into(), "english".into()];
    store.save_state(&state).unwrap();

    let output = s
        .base_command()
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["steam_root"], json!(configured));
    assert_eq!(report["library_count"], 0);

    let rows = s.json(&["--profile", "default", "list", "--sort", "name"]);
    assert_eq!(rows[0]["localized_name"], "Abricot");
    let dir = s
        .home
        .path()
        .join(".local/share/Steam/appcache/librarycache/286");
    assert_eq!(
        s.json(&["inspect", "286"])["artwork"]["header"],
        json!(dir.join("fr.jpg"))
    );
    assert_eq!(
        s.json(&["--patches", "file", "inspect", "286"])["artwork"]["header"],
        json!(dir.join("en.jpg"))
    );
}

#[test]
fn apply_and_restore_target_the_configured_installation_without_appinfo() {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    let other = Sandbox::new();
    let store = ProfileStore::open(s.home.path().join("settings")).unwrap();
    let mut state = store.ensure_initialized().unwrap();
    state.steam_root_override = Some(other.home.path().join(".local/share/Steam"));
    store.save_state(&state).unwrap();

    let before = other.shard(0);
    s.rename("286", "Configured install");
    let applied = s
        .base_command()
        .args(["apply", "--force", "-s"])
        .output()
        .unwrap();
    assert!(applied.status.success(), "{applied:?}");
    assert_eq!(s.shard(0), before);
    assert_eq!(
        other.json(&["inspect", "286"])["name"],
        "Configured install"
    );
    let restore = ["backup", "restore", "--latest", "--force"];
    let missing = s
        .base_command()
        .args(restore)
        .args(["--profile", "absent"])
        .output()
        .unwrap();
    assert!(super::failure(missing).contains("profile not found"));
    assert_ne!(other.shard(0), before);
    let restored = s.base_command().args(restore).output().unwrap();
    assert!(restored.status.success(), "{restored:?}");
    assert_eq!(other.shard(0), before);
    assert_eq!(s.shard(0), before);
}
