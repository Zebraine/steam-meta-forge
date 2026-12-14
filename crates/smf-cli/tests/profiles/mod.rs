use std::fs;

use serde_json::json;

use super::Sandbox;

#[test]
fn lifecycle_preserves_active_selection_and_protects_profiles_offline() {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    let home = s.home.path();
    fs::rename(s.steam_root(), home.join("offline")).unwrap();
    let initial = s.json(&["profile", "list"]);
    assert_eq!(initial.as_array().unwrap().len(), 1);
    assert_eq!(initial[0]["id"], "default");
    assert_eq!(initial[0]["active"], true);
    assert_eq!(s.json(&["profile", "current"]), initial[0]);
    assert!(
        s.fail(&["profile", "delete", "default"])
            .contains("last profile")
    );

    let created = s.json(&["profile", "create", "modded", "--name", "My mods"]);
    assert_eq!(created["name"], "My mods");
    assert_eq!(s.json(&["profile", "current"])["id"], "default");
    assert_eq!(s.json(&["profile", "use", "modded"])["active"], true);
    s.rename("286", "Modded");
    s.rename("87", "Pack");
    s.ok(&["patch", "disable", "87"]);
    let cloned = s.json(&["profile", "clone", "modded", "copy", "--name", "Snapshot"]);
    assert_eq!(cloned["name"], "Snapshot");
    let renamed = s.json(&[
        "profile",
        "rename",
        "modded",
        "custom",
        "--name",
        "Custom mods",
    ]);
    assert_eq!(renamed["id"], "custom");
    let current = s.json(&["profile", "current"]);
    assert_eq!(current["id"], "custom");
    assert_eq!(current["name"], "Custom mods");
    assert_eq!(current["app_count"], 2);
    assert_eq!(current["enabled_app_count"], 1);
    assert!(s.fail(&["profile", "delete", "custom"]).contains("active"));
    assert!(s.fail(&["profile", "use", "modded"]).contains("not found"));
    let profiles = s.json(&["profile", "list"]);
    assert_eq!(profiles.as_array().unwrap().len(), 3);
    assert_eq!(profiles[0]["id"], "copy");
    assert_eq!(profiles[0]["active"], false);
    assert_eq!(profiles[0]["app_count"], 2);
    assert_eq!(profiles[1], current);
    let table = s.ok(&["profile", "list"]);
    for label in [
        "ID",
        "ACTIVE",
        "APPS",
        "ENABLED",
        "NAME",
        "Custom mods",
        "Snapshot",
    ] {
        assert!(table.contains(label), "{table}");
    }

    let exported = s.json(&["profile", "export", "custom", "out/mods.json"]);
    assert_eq!(exported["dest"], "out/mods.json");
    assert_eq!(
        fs::read(home.join("out").join("mods.json")).unwrap(),
        fs::read(home.join("settings").join("profiles").join("custom.json")).unwrap()
    );
    let imported = s.json(&["profile", "import", "out/mods.json", "imported"]);
    assert_eq!(imported["id"], "imported");
    s.ok(&["--profile", "imported", "patch", "drop", "87"]);
    assert!(
        s.fail(&["profile", "import", "out/mods.json", "imported"])
            .contains("already exists")
    );
    assert_eq!(
        s.json(&["patch", "list", "--profile", "imported"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    s.json(&[
        "profile",
        "import",
        "out/mods.json",
        "imported",
        "--overwrite",
    ]);
    assert_eq!(
        s.json(&["patch", "list", "--profile", "imported"]),
        s.json(&["patch", "list"])
    );
    assert_eq!(s.json(&["profile", "delete", "copy"])["deleted"], true);
    assert!(
        !home
            .join("settings")
            .join("profiles")
            .join("copy.json")
            .exists()
    );
    assert!(!s.config().exists());
}

#[test]
fn explicit_and_active_profiles_keep_their_own_diffs_and_apply_targets() {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    s.rename("286", "Default title");
    s.ok(&["profile", "create", "modded"]);
    s.ok(&[
        "patch",
        "set-meta",
        "286",
        "--name",
        "Modded title",
        "--profile",
        "modded",
    ]);
    s.ok(&[
        "--profile",
        "modded",
        "patch",
        "set-meta",
        "87",
        "--name",
        "Extra",
    ]);
    let report = s.json(&["--profile", "modded", "doctor"]);
    assert_eq!(report["profile_count"], 2);
    assert_eq!(report["active_profile"], "default");
    assert_eq!(report["selected_profile"], "modded");
    assert_eq!(report["patch_count"], 2);
    assert_eq!(s.json(&["doctor"])["patch_count"], 1);

    let default = s.json(&["diff"]);
    let modded = s.json(&["diff", "--profile", "modded"]);
    assert_eq!(default["shards"].as_object().unwrap().len(), 1);
    assert_eq!(modded["shards"].as_object().unwrap().len(), 2);
    assert_eq!(
        default["shards"]["0"]["apps"][0]["changes"][0]["after"]["String"],
        "Default title"
    );
    assert_eq!(
        modded["shards"]["0"]["apps"][0]["changes"][0]["after"]["String"],
        "Modded title"
    );
    let applied = s.json(&["apply", "--profile", "modded", "--force"]);
    assert_eq!(applied["applied_apps"], json!([87, 286]));
    assert_eq!(s.json(&["inspect", "286"])["name"], "Modded title");
    assert_eq!(
        s.json(&["inspect", "286", "--with-patch"])["name"],
        "Default title"
    );
    assert_eq!(s.json(&["profile", "current"])["id"], "default");
    assert_eq!(
        s.json(&["--profile", "modded", "diff"])["unchanged_apps"],
        json!([87, 286])
    );

    assert_eq!(s.ok(&["apply", "--force", "-s", "--json"]), "");
    assert_eq!(s.json(&["inspect", "286"])["name"], "Default title");
    assert_eq!(s.json(&["inspect", "87"])["name"], "Extra");
    s.ok(&["profile", "use", "modded"]);
    assert_eq!(s.json(&["diff"])["unchanged_apps"], json!([87]));
    assert_eq!(s.json(&["apply", "--force"])["applied_apps"], json!([286]));
    assert_eq!(s.json(&["inspect", "286"])["name"], "Modded title");
    assert_eq!(
        s.json(&["--profile", "default", "patch", "list"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn standalone_files_bypass_state_and_legacy_patches_migrate_once() {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    let config = s.home.path().join("settings");
    let file = "settings/patches.json";
    let report = s.json(&["doctor", "--patches", file]);
    assert_eq!(report["mode"], "standalone");
    assert_eq!(report["patches_path"], file);
    assert_eq!(report["patches_exists"], false);
    assert!(!config.exists());

    s.ok(&[
        "--patches",
        file,
        "patch",
        "set-meta",
        "286",
        "--name",
        "Legacy",
    ]);
    assert_eq!(s.json(&["--patches", file, "doctor"])["patch_count"], 1);
    assert!(s.ok(&["--patches", file, "diff"]).contains("Legacy"));
    assert!(!config.join("profiles").exists());
    assert!(
        s.fail(&["--profile", "default", "patch", "list"])
            .contains("profile not found")
    );
    assert!(!config.join("state.json").exists());

    let original = fs::read(config.join("patches.json")).unwrap();
    assert_eq!(
        s.json(&["inspect", "286", "--with-patch"])["name"],
        "Legacy"
    );
    s.rename("286", "Profile only");
    assert_eq!(
        s.json(&["inspect", "286", "--with-patch"])["name"],
        "Profile only"
    );
    assert_eq!(
        s.json(&["--patches", file, "inspect", "286", "--with-patch"])["name"],
        "Legacy"
    );
    assert_eq!(fs::read(config.join("patches.json")).unwrap(), original);
    assert!(
        s.fail(&[
            "--profile",
            "absent",
            "patch",
            "set-meta",
            "286",
            "--name",
            "Bad"
        ])
        .contains("profile not found")
    );
    assert!(!config.join("profiles").join("absent.json").exists());
}

#[test]
fn conflicting_sources_fail_at_any_command_level_without_writes() {
    let s = Sandbox::with_options(&["--config-dir", "settings"]);
    for args in [
        &["--patches", "file", "--profile", "foo", "diff"][..],
        &["--profile", "foo", "patch", "list", "--patches", "file"],
        &["--patches", "file", "apply", "--profile", "foo", "--force"],
    ] {
        let error = s.fail(args);
        assert!(
            error.contains("--profile") && error.contains("--patches"),
            "{error}"
        );
    }
    let error = s.fail(&["profile", "list", "--patches", "file"]);
    assert!(
        error.contains("--config-dir") && error.contains("--patches"),
        "{error}"
    );
    assert!(!s.home.path().join("settings").exists());
    assert!(!s.home.path().join("file").exists());
}
