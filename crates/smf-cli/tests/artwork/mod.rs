use std::fs;

use image::DynamicImage;
use serde_json::json;

use super::Sandbox;

#[test]
fn selected_account_preview_diff_silent_apply_and_combined_restore() {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    let grid = s
        .steam_root()
        .join("userdata")
        .join("22")
        .join("config")
        .join("grid");
    let other = s
        .steam_root()
        .join("userdata")
        .join("11")
        .join("config")
        .join("grid");
    fs::create_dir_all(&grid).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(grid.join("286p.jpg"), b"old capsule").unwrap();
    let info = s.json(&["doctor"]);
    assert_eq!(info["steam_accounts"].as_array().unwrap().len(), 2);
    assert_eq!(info["steam_account_id"], "11");
    assert!(
        s.fail(&["config", "set", "--steam-account", "0"])
            .contains("steam_account_id")
    );
    assert_eq!(
        s.json(&["config", "set", "--steam-account", "22"])["steam_account_id"],
        "22"
    );
    assert_eq!(s.json(&["doctor"])["steam_account_id"], "22");
    let source = s.home.path().join("my-art.png");
    DynamicImage::new_rgb8(7, 5).save(&source).unwrap();
    let bytes = fs::read(&source).unwrap();
    let edit = s.json(&["artwork", "set", "286", "capsule", "my-art.png"]);
    fs::remove_file(source).unwrap();
    assert_eq!(edit["patch"]["action"], "set");
    assert_eq!(edit["patch"]["width"], 7);
    assert!(
        !fs::read_to_string(
            s.home
                .path()
                .join("settings")
                .join("profiles")
                .join("default.json"),
        )
        .unwrap()
        .contains("my-art")
    );
    let list = s.json(&["artwork", "list", "286"]);
    assert_eq!(list.as_array().unwrap().len(), 5);
    assert_eq!(list[1]["slot"], "capsule");
    assert_eq!(list[1]["custom_grid"], json!(grid.join("286p.jpg")));
    assert_eq!(list[1]["profile_override"], edit["patch"]);
    assert_eq!(list[1]["pending"], true);
    assert_eq!(
        s.json(&["list", "--modified-only"])[0]["patch_state"],
        "pending"
    );
    let preview = s.json(&["inspect", "286"]);
    assert_eq!(preview["artwork"]["capsule"], list[1]["effective_artwork"]);
    assert_eq!(preview["active_account"]["account_id"], "22");
    assert_eq!(preview["pending_artwork_changes"][0]["action"], "set");
    let shard = s.shard(0);
    s.rename("286", "Custom");
    let diff = s.json(&["diff"]);
    assert_eq!(diff["artwork_account_id"], "22");
    assert_eq!(
        diff["artwork_changes"][0]["target_path"],
        json!(grid.join("286p.png"))
    );
    assert!(s.ok(&["diff"]).contains("286p.jpg"));
    assert_eq!(s.shard(0), shard);
    assert!(!grid.join("286p.png").exists());
    assert_eq!(s.ok(&["apply", "--force", "-s", "--json"]), "");
    assert_ne!(s.shard(0), shard);
    assert_eq!(fs::read(grid.join("286p.png")).unwrap(), bytes);
    assert!(!grid.join("286p.jpg").exists());
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    assert_eq!(s.json(&["artwork", "list", "286"])[1]["pending"], false);
    assert_eq!(s.json(&["diff"])["artwork_changes"], json!([]));
    assert!(s.json(&["apply", "--force"])["backup_id"].is_null());
    let backups = s.json(&["backup", "list"]);
    assert_eq!(backups.as_array().unwrap().len(), 1);
    assert_eq!(backups[0]["artwork"]["account_id"], "22");
    assert_eq!(backups[0]["file_count"], 2);
    s.ok(&["config", "set", "--clear-steam-account"]);
    assert_eq!(s.json(&["doctor"])["steam_account_id"], "11");
    let restored = s.json(&["backup", "restore", "--latest", "--force"]);
    assert_eq!(restored["restored_artwork_slots"], 1);
    assert_eq!(s.shard(0), shard);
    assert_eq!(fs::read(grid.join("286p.jpg")).unwrap(), b"old capsule");
    assert!(!grid.join("286p.png").exists());
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
}

#[test]
fn zip_import_and_clear_revert_work_offline_and_with_selected_profiles() {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    let source = s.home.path().join("source.bmp");
    DynamicImage::new_rgb8(1, 1).save(&source).unwrap();
    assert!(
        s.fail(&[
            "--patches",
            "file",
            "artwork",
            "set",
            "286",
            "hero",
            "source.bmp"
        ])
        .contains("--patches")
    );
    assert!(
        s.fail(&["artwork", "set", "286", "unknown", "source.bmp"])
            .contains("capsule")
    );
    s.ok(&["artwork", "set", "286", "hero", "source.bmp"]);
    fs::remove_file(source).unwrap();
    assert!(s.fail(&["diff"]).contains("Steam account"));
    assert!(
        s.fail(&["profile", "export", "default", "lost.json"])
            .contains(".zip")
    );
    s.ok(&["profile", "export", "default", "portable.smf.zip"]);
    s.ok(&["artwork", "revert", "286", "hero"]);
    assert_eq!(s.json(&["patch", "list"]), json!([]));
    let assets = s.home.path().join("settings").join("artwork");
    assert_eq!(fs::read_dir(&assets).unwrap().count(), 0);
    s.ok(&["profile", "import", "portable.smf.zip", "portable"]);
    assert_eq!(fs::read_dir(&assets).unwrap().count(), 1);
    let user = s.steam_root().join("userdata").join("88");
    fs::create_dir_all(&user).unwrap();
    let path = user.join("config").join("grid").join("286_hero.png");
    let report = s.json(&["--profile", "portable", "apply", "--force"]);
    assert_eq!(report["artwork_changes"][0]["action"], "set");
    assert_eq!(report["touched_shards"], json!([]));
    assert!(path.is_file());
    let clear = s.json(&["--profile", "portable", "artwork", "clear", "286", "hero"]);
    assert_eq!(clear["patch"]["action"], "clear");
    assert!(path.exists());
    assert_eq!(fs::read_dir(assets).unwrap().count(), 0);
    assert!(
        s.ok(&["artwork", "list", "286", "--profile", "portable"])
            .contains("clear (pending)")
    );
    s.ok(&["--profile", "portable", "apply", "--silent", "--force"]);
    assert!(!path.exists());
    s.ok(&["backup", "restore", "--latest", "--force"]);
    assert!(path.exists());
    s.ok(&[
        "backup",
        "restore",
        report["backup_id"].as_str().unwrap(),
        "--force",
    ]);
    assert!(!path.exists());
}
