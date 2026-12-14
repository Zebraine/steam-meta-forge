mod artwork;
mod library;
mod monolithic;
mod profiles;
mod support;

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use serde_json::{Value, json};
use smf_core::{V42Store, VdfMap, VdfValue};
use tempfile::TempDir;

struct Sandbox {
    home: TempDir,
    store: V42Store,
    options: &'static [&'static str],
}

impl Sandbox {
    fn new() -> Self {
        Self::with_options(&[])
    }

    fn with_options(options: &'static [&'static str]) -> Self {
        let (home, store) = support::cache();
        Self {
            home,
            store,
            options,
        }
    }

    fn base_command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_smf"));
        let home = self.home.path();
        cmd.current_dir(home)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("cfg"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("USERPROFILE", home)
            .env("APPDATA", home.join("cfg"))
            .env("LOCALAPPDATA", home.join("data"))
            .args(self.options);
        cmd
    }

    fn command(&self) -> Command {
        let mut cmd = self.base_command();
        cmd.arg("--appinfo").arg(self.steam_root());
        cmd
    }

    fn steam_root(&self) -> PathBuf {
        support::steam_root(self.home.path())
    }

    fn config(&self) -> PathBuf {
        self.home.path().join("cfg").join("steam-meta-forge")
    }

    fn backups(&self) -> PathBuf {
        self.home
            .path()
            .join("data")
            .join("steam-meta-forge")
            .join("backups")
    }

    fn shard(&self, index: u8) -> Vec<u8> {
        fs::read(self.store.shard_path(index)).unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let result = self.command().args(args).output().unwrap();
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(result.stderr.is_empty(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        serde_json::from_str(&self.ok(&args)).unwrap()
    }

    fn fail(&self, args: &[&str]) -> String {
        failure(self.command().args(args).output().unwrap())
    }

    fn rename(&self, appid: &str, name: &str) {
        self.ok(&["patch", "set-meta", appid, "--name", name]);
    }
}

fn failure(result: Output) -> String {
    assert!(!result.status.success(), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(!error.is_empty() && !error.contains("panicked"), "{error}");
    error
}

#[test]
fn doctor_reports_cache_and_platform_paths_before_and_after_apply() {
    let s = Sandbox::new();
    let info = s.json(&["doctor"]);
    assert_eq!(
        info["appinfo_dir"],
        json!(s.steam_root().join("appcache").join("appinfo"))
    );
    assert_eq!(info["shard_count"], 2);
    assert_eq!(info["appinfo_version"], "V42");
    assert_eq!(info["appinfo_path"], info["appinfo_dir"]);
    assert_eq!(info["app_count"], 3);
    assert!(info["steam_pids"].is_array());
    assert_eq!(info["mode"], "profile");
    assert_eq!(info["config_dir"], json!(s.config()));
    assert_eq!(info["active_profile"], "default");
    assert_eq!(info["selected_profile"], "default");
    assert_eq!(info["profile_count"], 1);
    assert_eq!(
        info["patches_path"],
        json!(s.config().join("profiles").join("default.json"))
    );
    assert_eq!(info["patches_exists"], true);
    assert_eq!(info["library_count"], 0);
    assert_eq!(info["installed_app_count"], 0);
    assert_eq!(info["patch_count"], 0);
    assert_eq!(info["backups_dir"], json!(s.backups()));
    assert_eq!(info["backup_count"], 0);
    assert!(!s.config().join("patches.json").exists() && !s.backups().exists());

    s.rename("286", "New");
    s.ok(&["apply", "--force"]);
    let info = s.json(&["doctor"]);
    assert_eq!(info["patches_exists"], true);
    assert_eq!(info["patch_count"], 1);
    assert_eq!(info["backup_count"], 1);
}

#[test]
fn isolated_home_fallback_and_explicit_overrides() {
    let s = Sandbox::new();
    let home = s.home.path();
    // Only HOME-based discovery is isolated by the sandbox. On Windows an
    // explicit fixture prevents discovery from probing the real registry.
    let mut cmd = if cfg!(any(target_os = "linux", target_os = "macos")) {
        s.base_command()
    } else {
        s.command()
    };
    cmd.env_remove("XDG_CONFIG_HOME")
        .env("XDG_DATA_HOME", "relative")
        .env_remove("APPDATA")
        .env("LOCALAPPDATA", "relative");
    let output = cmd.args(["--json", "doctor"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let (config, data) = if cfg!(target_os = "windows") {
        let appdata = home.join("AppData");
        (appdata.join("Roaming"), appdata.join("Local"))
    } else if cfg!(target_os = "macos") {
        let support = home.join("Library").join("Application Support");
        (support.clone(), support)
    } else {
        (home.join(".config"), home.join(".local").join("share"))
    };
    assert_eq!(report["steam_root"], json!(s.steam_root()));
    assert_eq!(
        report["patches_path"],
        json!(
            config
                .join("steam-meta-forge")
                .join("profiles")
                .join("default.json")
        )
    );
    assert_eq!(
        report["backups_dir"],
        json!(data.join("steam-meta-forge").join("backups"))
    );

    s.ok(&[
        "patch",
        "set-meta",
        "87",
        "--name",
        "Pack",
        "--patches",
        "custom.json",
    ]);
    s.ok(&[
        "--json",
        "apply",
        "--force",
        "--patches",
        "custom.json",
        "--backups",
        "snapshots",
    ]);
    assert!(home.join("custom.json").is_file());
    assert!(home.join("snapshots").is_dir());
    assert!(!s.config().exists() && !s.backups().exists());
}

#[test]
fn patch_and_backup_management_work_without_a_steam_installation() {
    let s = Sandbox::new();
    fs::rename(s.steam_root(), s.home.path().join("offline")).unwrap();
    s.json(&["patch", "set-meta", "286", "--note", "Offline"]);
    assert_eq!(
        s.json(&["patch", "list"]),
        json!([{
            "appid":286,"enabled":true,"ops":0,"note":"Offline"
        }])
    );
    assert_eq!(s.json(&["backup", "list"]), json!([]));
    s.fail(&["inspect", "286"]);
}

#[test]
fn list_filters_cached_names_types_and_configured_patches() {
    let s = Sandbox::new();
    s.rename("286", "New");
    s.ok(&["patch", "disable", "286"]);
    let rows = s.json(&["list"]);
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert_eq!(rows[0]["appid"], 87);
    assert_eq!(rows[2]["has_patch"], false);
    let expected = json!([{
        "appid":286,"app_type":"Game","has_patch":true,"name":"Orchard",
        "installed":false,"launchable":true,"patch_state":"disabled","localized_name":null,
        "size_on_disk":null,"icon_path":null
    }]);
    for filters in [
        &["list", "--modified-only"][..],
        &["list", "--query", "28"],
        &["list", "--query", "286"],
        &["list", "--app-type", "gAmE", "--query", "CHARD"],
        &["list", "--query", "orchard", "--limit", "1"],
    ] {
        assert_eq!(s.json(filters), expected);
    }
    assert_eq!(s.json(&["list", "--query", "CAFÉ"])[0]["appid"], 87);
    assert_eq!(s.json(&["list", "--limit", "0"]), json!([]));
    let table = s.ok(&["list", "--app-type", "tool"]);
    assert!(table.contains("APPID") && table.contains("Orchard Tools") && !table.contains("286"));
}

#[test]
fn list_launchable_only_hides_dlc_and_unnamed_apps() {
    let s = Sandbox::new();
    let mut shard = s.store.load_shard(0).unwrap();
    let mut unnamed = shard.parse_app(299).unwrap().unwrap();
    unnamed.remove_path(&["appinfo", "common", "name"]);
    unnamed
        .set_path(
            &["appinfo", "config", "launch", "0", "executable"],
            VdfValue::String("tool".into()),
        )
        .unwrap();
    shard.set_app_vdf(299, unnamed).unwrap();
    fs::write(s.store.shard_path(0), shard.to_bytes().unwrap()).unwrap();

    let rows = s.json(&["list"]);
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert_eq!(rows[0]["app_type"], "DLC");
    assert_eq!(rows[0]["launchable"], false);
    assert_eq!(rows[1]["appid"], 286);
    assert_eq!(rows[1]["launchable"], true);
    assert!(rows[2]["name"].is_null());
    assert_eq!(rows[2]["launchable"], false);
    assert_eq!(s.json(&["list", "--launchable-only"]), json!([rows[1]]));
}

#[test]
fn metadata_is_an_optional_overlay_with_a_persistent_note_and_enabled_state() {
    let s = Sandbox::new();
    let original = s.shard(0);
    let plain = s.json(&["inspect", "286"]);
    assert_eq!(plain["name"], "Orchard");
    assert!(plain["patch_enabled"].is_null());
    s.json(&[
        "patch",
        "set-meta",
        "286",
        "--name",
        "New",
        "--sort-as",
        "Sort",
        "--developer",
        "Dev",
        "--publisher",
        "Pub",
        "--app-type",
        "Tool",
        "--oslist",
        "linux",
        "--installdir",
        "bin",
        "--release-date",
        "1700000000",
        "--original-release-date",
        "-42",
        "--note",
        "First",
    ]);
    assert_eq!(s.json(&["inspect", "286"])["name"], "Orchard");
    let view = s.json(&["inspect", "286", "--with-patch"]);
    for (key, value) in [
        ("name", "New"),
        ("sort_as", "Sort"),
        ("developer", "Dev"),
        ("publisher", "Pub"),
        ("app_type", "Tool"),
        ("oslist", "linux"),
        ("installdir", "bin"),
    ] {
        assert_eq!(view[key], value);
    }
    assert_eq!(view["steam_release_date"], 1700000000);
    assert_eq!(view["original_release_date"], -42);
    assert_eq!(view["patch_enabled"], true);
    assert_eq!(view["launch_entries"], plain["launch_entries"]);
    let raw: VdfMap =
        serde_json::from_value(s.json(&["inspect", "286", "--raw", "--with-patch"])).unwrap();
    assert_eq!(
        raw.get_path(&["appinfo", "common", "original_release_date"]),
        Some(&VdfValue::Int32(-42))
    );
    assert_eq!(
        raw.get_path(&["appinfo", "extended", "developer"])
            .unwrap()
            .as_str(),
        Some("Dev")
    );
    let tree = s.ok(&["inspect", "286", "--raw", "--with-patch"]);
    assert!(tree.contains("\"common\": Map") && tree.contains("Int32(-42)"));
    let text = s.ok(&["inspect", "286", "--with-patch"]);
    assert!(
        text.contains("Patch: enabled")
            && text.contains("Name: New")
            && text.contains("[2] editor")
    );

    s.json(&["patch", "disable", "286"]);
    s.json(&["patch", "set-meta", "286", "--note", "Revised"]);
    let disabled = s.json(&["inspect", "286", "--with-patch"]);
    assert_eq!(disabled["patch_enabled"], false);
    assert_eq!(disabled["name"], "Orchard");
    assert_eq!(
        s.json(&["patch", "list"]),
        json!([{"appid":286,"enabled":false,"ops":11,"note":"Revised"}])
    );
    s.json(&["patch", "enable", "286"]);
    assert_eq!(s.json(&["inspect", "286", "--with-patch"])["name"], "New");
    s.json(&["patch", "drop", "286"]);
    assert_eq!(s.json(&["patch", "list"]), json!([]));
    assert_eq!(s.shard(0), original);
}

#[test]
fn companies_and_localized_names_survive_diff_apply_and_raw_inspection() {
    let s = Sandbox::new();
    let mut shard = s.store.load_shard(0).unwrap();
    let mut app = shard.parse_app(286).unwrap().unwrap();
    for (id, role, name) in [
        ("0", "developer", "Old studio"),
        ("1", "franchise", "Orchard"),
        ("2", "publisher", "Old publisher"),
    ] {
        for (key, value) in [("type", role), ("name", name)] {
            app.set_path(
                &["appinfo", "common", "associations", id, key],
                VdfValue::String(value.into()),
            )
            .unwrap();
        }
        if role != "franchise" {
            app.set_path(
                &["appinfo", "extended", role],
                VdfValue::String(name.into()),
            )
            .unwrap();
        }
    }
    app.set_path(
        &["appinfo", "common", "associations", "1", "extra"],
        VdfValue::Int32(7),
    )
    .unwrap();
    for (lang, name) in [("schinese", "旧名称"), ("japanese", "果樹園")] {
        app.set_path(
            &["appinfo", "common", "name_localized", lang],
            VdfValue::String(name.into()),
        )
        .unwrap();
    }
    shard.set_app_vdf(286, app.clone()).unwrap();
    fs::write(s.store.shard_path(0), shard.to_bytes().unwrap()).unwrap();
    s.ok(&[
        "patch",
        "set-meta",
        "286",
        "--developer",
        "Dev",
        "--publisher",
        "Pub",
        "--localized-name",
        "schinese=新名称",
        "--localized-name",
        "english=New=Title",
        "--unset-localized-name",
        "japanese",
    ]);
    let diff = s.ok(&["diff"]);
    for path in [
        "extended/developer",
        "extended/publisher",
        "common/associations/0/name",
        "common/associations/2/name",
        "common/name_localized/schinese",
        "common/name_localized/japanese",
        "common/name_localized/english",
    ] {
        assert!(diff.contains(&format!("/appinfo/{path}")), "{diff}");
    }
    assert!(!diff.contains("associations/1"));
    s.ok(&["apply", "--force"]);
    let view = s.json(&["inspect", "286"]);
    assert_eq!(
        view["localized_names"],
        json!({"schinese":"新名称", "english":"New=Title"})
    );
    let raw: VdfMap = serde_json::from_value(s.json(&["inspect", "286", "--raw"])).unwrap();
    let franchise = &["appinfo", "common", "associations", "1"];
    assert_eq!(raw.get_path(franchise), app.get_path(franchise));
    for (role, name) in [("developer", "Dev"), ("publisher", "Pub")] {
        assert_eq!(view[role], name);
        assert_eq!(
            raw.get_path(&["appinfo", "extended", role])
                .and_then(VdfValue::as_str),
            Some(name)
        );
        assert_eq!(smf_core::extract_associations(&raw, role), [name]);
    }
    assert!(s.ok(&["diff"]).contains("No changes."));
}

#[test]
fn localized_flags_work_alone_validate_before_saving_and_revert_individually() {
    let s = Sandbox::new();
    for (flag, value) in [
        ("--localized-name", "no-equals"),
        ("--localized-name", "=missing"),
        ("--localized-name", "foo/bar=test"),
        ("--unset-localized-name", ""),
        ("--unset-localized-name", "foo/bar"),
    ] {
        s.fail(&["patch", "set-meta", "286", "--name", "Invalid", flag, value]);
    }
    assert_eq!(s.json(&["patch", "list"]), json!([]));
    s.ok(&[
        "patch",
        "set-meta",
        "286",
        "--localized-name",
        "english=Title",
    ]);
    s.ok(&[
        "patch",
        "set-meta",
        "286",
        "--unset-localized-name",
        "japanese",
        "--unset-localized-name",
        "schinese",
    ]);
    let result = s.json(&[
        "patch",
        "set-meta",
        "286",
        "--revert-localized-name",
        "japanese",
    ]);
    assert_eq!(result["patch"]["ops"].as_array().unwrap().len(), 2);
    assert_eq!(result["patch"]["ops"][1]["path"][3], "schinese");
    s.ok(&[
        "patch",
        "set-meta",
        "286",
        "--revert-localized-name",
        "english",
        "--revert-localized-name",
        "schinese",
    ]);
    assert_eq!(s.json(&["patch", "list"]), json!([]));
}

#[test]
fn generic_set_and_unset_produce_typed_changes() {
    let s = Sandbox::new();
    s.json(&[
        "patch",
        "set",
        "87",
        "--path",
        "appinfo",
        "common",
        "steam_release_date",
        "--value-type",
        "int32",
        "--value",
        "-30",
    ]);
    s.json(&[
        "patch",
        "set",
        "87",
        "--path",
        "appinfo/common/name",
        "--value",
        "Other",
    ]);
    s.json(&["patch", "unset", "87", "--path", "appinfo/common/name"]);
    let view = s.json(&["inspect", "87", "--with-patch"]);
    assert!(view["name"].is_null());
    assert_eq!(view["steam_release_date"], -30);
    assert_eq!(s.json(&["patch", "list"])[0]["ops"], 2);
    assert_eq!(
        s.json(&["diff"])["shards"]["2"]["apps"][0]["changes"],
        json!([
            {"path":["appinfo","common","name"],"before":{"String":"Café Pack"},"after":null},
            {"path":["appinfo","common","steam_release_date"],"before":null,"after":{"Int32":-30}}
        ])
    );
}

#[test]
fn launch_menu_edits_preserve_existing_entries_and_reuse_gaps() {
    let s = Sandbox::new();
    let original = s.shard(0);
    let initial = s.json(&["patch", "launch-list", "286"]);
    s.json(&[
        "patch",
        "launch-add",
        "286",
        "--executable",
        "play",
        "--args",
        "--debug -foo",
        "--workingdir",
        "bin",
        "--description",
        "Play",
        "--launch-type",
        "default",
        "--oslist",
        "linux",
        "--osarch",
        "64",
        "--betakey",
        "dev",
        "--ownsdlc",
        "87",
    ]);
    let menu = s.json(&["patch", "launch-list", "286"]);
    assert_eq!(menu[0], initial[0]);
    assert_eq!(menu[1], initial[1]);
    assert_eq!(
        menu[2],
        json!({
            "id":"1","executable":"play","arguments":"--debug -foo","workingdir":"bin",
            "description":"Play","launch_type":"default","oslist":"linux","osarch":"64",
            "betakey":"dev","ownsdlc":"87","extra_fields":[]
        })
    );
    for id in ["0", "1"] {
        s.ok(&[
            "patch",
            "launch-add",
            "286",
            "--id",
            id,
            "--executable",
            "updated",
        ]);
    }
    s.json(&["patch", "launch-remove", "286", "2"]);
    let menu = s.json(&["patch", "launch-list", "286"]);
    assert_eq!(menu.as_array().unwrap().len(), 2);
    assert_eq!(menu[0]["executable"], "updated");
    assert_eq!(menu[0]["extra_fields"], json!([["legacy",{"Int32":7}]]));
    assert_eq!(menu[1]["arguments"], "--debug -foo");
    assert_eq!(s.json(&["patch", "list"])[0]["ops"], 1);
    s.fail(&["patch", "launch-remove", "286", "missing"]);
    assert_eq!(menu, s.json(&["patch", "launch-list", "286"]));
    s.ok(&["patch", "disable", "286"]);
    assert_eq!(initial, s.json(&["patch", "launch-list", "286"]));
    assert_eq!(s.shard(0), original);
}

#[test]
fn diff_reports_exact_fields_and_skips_without_writing() {
    let s = Sandbox::new();
    let before = [s.shard(0), s.shard(2)];
    assert!(s.ok(&["diff"]).contains("No changes."));
    s.rename("286", "After");
    s.rename("299", "Orchard Tools");
    s.rename("142", "Missing");
    let plan = s.json(&["diff"]);
    assert_eq!(plan["skipped_missing_apps"], json!([142]));
    assert_eq!(plan["unchanged_apps"], json!([299]));
    assert_eq!(plan["shards"].as_object().unwrap().len(), 1);
    let apps = &plan["shards"]["0"]["apps"];
    assert_eq!(apps.as_array().unwrap().len(), 1);
    assert_eq!(apps[0]["appid"], 286);
    assert_eq!(
        apps[0]["changes"],
        json!([{
            "path":["appinfo","common","name"],
            "before":{"String":"Orchard"},
            "after":{"String":"After"}
        }])
    );
    let text = s.ok(&["diff"]);
    for line in [
        "appinfo_00.vdf",
        "App 286",
        "/appinfo/common/name",
        "- String(\"Orchard\")",
        "+ String(\"After\")",
        "Skipped missing apps: [142]",
        "Unchanged apps: [299]",
    ] {
        assert!(text.contains(line), "{text}");
    }
    assert_eq!(before, [s.shard(0), s.shard(2)]);
    assert!(!s.backups().exists());
}

#[test]
fn apply_and_restore_latest_round_trip_several_shards_and_keep_siblings_intact() {
    let s = Sandbox::new();
    let before = [s.shard(0), s.shard(2)];
    let sibling = s.store.load_shard(0).unwrap().app(299).unwrap().clone();
    s.rename("286", "Edited");
    s.rename("87", "New Pack");
    s.rename("142", "Missing");
    s.rename("299", "Orchard Tools");
    let report = s.json(&["apply", "--force"]);
    let id = report["backup_id"].as_str().unwrap();
    assert_eq!(report["applied_apps"], json!([87, 286]));
    assert_eq!(report["touched_shards"], json!([0, 2]));
    assert_eq!(report["skipped_missing_apps"], json!([142]));
    assert_eq!(report["unchanged_apps"], json!([299]));
    assert_ne!(s.shard(0), before[0]);
    assert_ne!(s.shard(2), before[1]);
    assert_eq!(s.store.load_shard(0).unwrap().app(299), Some(&sibling));
    assert_eq!(s.json(&["inspect", "286"])["name"], "Edited");
    assert_eq!(s.json(&["inspect", "87"])["name"], "New Pack");
    let list = s.json(&["backup", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], id);
    assert!(list[0]["created_at_unix"].is_u64());
    assert_eq!(list[0]["shard_count"], 2);
    assert_eq!(list[0]["affected_apps"], json!([87, 286]));
    assert!(s.ok(&["backup", "list"]).contains(id));

    let restored = s.json(&["backup", "restore", "--latest", "--force"]);
    assert_eq!(restored["backup_id"], id);
    assert_eq!(restored["restored_shards"], json!([0, 2]));
    assert_eq!(before, [s.shard(0), s.shard(2)]);
}

#[test]
fn newest_and_explicit_backup_ids_select_different_versions() {
    let s = Sandbox::new();
    let original = s.shard(0);
    s.rename("286", "A");
    let first = s.json(&["apply", "--force"]);
    let a = s.shard(0);
    s.rename("286", "B");
    let second = s.json(&["apply", "--force"]);
    assert_ne!(first["backup_id"], second["backup_id"]);
    assert_ne!(a, s.shard(0));
    let restored = s.json(&["backup", "restore", "--latest", "--force"]);
    assert_eq!(restored["backup_id"], second["backup_id"]);
    assert_eq!(s.shard(0), a);
    s.ok(&[
        "backup",
        "restore",
        first["backup_id"].as_str().unwrap(),
        "--force",
    ]);
    assert_eq!(s.shard(0), original);
}

#[test]
fn silent_apply_writes_once_and_suppresses_even_json() {
    let s = Sandbox::new();
    s.rename("286", "Silent");
    assert_eq!(s.ok(&["apply", "--silent", "--force"]), "");
    assert_eq!(s.json(&["inspect", "286"])["name"], "Silent");
    let applied = s.shard(0);
    assert_eq!(s.ok(&["--json", "apply", "-s", "--force"]), "");
    assert_eq!(s.shard(0), applied);
    assert_eq!(s.json(&["backup", "list"]).as_array().unwrap().len(), 1);
    assert!(s.ok(&["diff"]).contains("No changes."));
    assert_eq!(s.json(&["diff"])["unchanged_apps"], json!([286]));
}

#[test]
fn compact_rebuilds_the_string_table_and_no_backup_skips_creation() {
    let s = Sandbox::new();
    s.rename("286", "Compact");
    let sibling = s.store.load_app(299).unwrap().unwrap().1;
    let has_unused = || {
        s.store
            .load_shard(0)
            .unwrap()
            .string_table()
            .iter()
            .any(|key| key == "unused")
    };
    assert!(has_unused());
    let report = s.json(&["apply", "--no-backup", "--compact", "--force"]);
    assert!(report["backup_id"].is_null());
    assert!(!s.backups().exists());
    assert!(!has_unused());
    assert_eq!(s.store.load_app(299).unwrap().unwrap().1, sibling);
}

#[test]
fn invalid_arguments_fail_without_writing_or_panicking() {
    let s = Sandbox::with_options(&["--patches", "patches.json"]);
    for args in [
        &["inspect"][..],
        &["inspect", "142"],
        &["patch", "set-meta", "286"],
        &[
            "patch",
            "set",
            "286",
            "--path",
            "appinfo//name",
            "--value",
            "test",
        ],
        &["patch", "unset", "286", "--path", "/bad"],
        &["patch", "enable", "286"],
        &["patch", "drop", "286"],
        &["patch", "launch-list", "142"],
        &["backup", "restore"],
        &["backup", "restore", "--latest", "--force"],
        &["backup", "restore", "abc", "--latest", "--force"],
        &["backup", "restore", "../outside", "--force"],
    ] {
        s.fail(args);
    }
    for (kind, value) in [
        ("int32", "oops"),
        ("int32", "2147483648"),
        ("uint64", "-9"),
        ("float32", "NaN"),
        ("float32", "1e200"),
        ("pointer", "4294967296"),
        ("other", "1"),
    ] {
        s.fail(&[
            "patch",
            "set",
            "286",
            "--path",
            "x",
            "--value-type",
            kind,
            "--value",
            value,
        ]);
    }
    assert!(!s.home.path().join("patches.json").exists() && !s.backups().exists());
    let bad_dir = s
        .base_command()
        .args(["--appinfo", "missing", "doctor"])
        .output()
        .unwrap();
    assert!(failure(bad_dir).contains("missing"));
}

#[test]
fn silent_failures_and_invalid_patch_files_preserve_the_previous_bytes() {
    let s = Sandbox::with_options(&["--patches", "patches.json"]);
    let original = s.shard(0);
    s.rename("286", "Before error");
    s.ok(&[
        "patch",
        "set",
        "286",
        "--path",
        "appinfo/common/name/nested",
        "--value",
        "bad",
    ]);
    let error = s.fail(&["apply", "--silent", "--force", "--json"]);
    assert!(error.contains("expected a map"), "{error}");
    assert_eq!(s.shard(0), original);
    assert!(!s.backups().exists());
    let patches = s.home.path().join("patches.json");
    fs::write(&patches, b"invalid json").unwrap();
    let raw: VdfMap = serde_json::from_value(s.json(&["inspect", "286", "--raw"])).unwrap();
    assert_eq!(raw, s.store.load_app(286).unwrap().unwrap().1);
    s.fail(&["inspect", "286", "--raw", "--with-patch"]);
    assert!(
        s.fail(&["patch", "set-meta", "286", "--name", "New"])
            .contains("patches.json")
    );
    s.fail(&["apply", "-s", "--force"]);
    assert_eq!(fs::read(patches).unwrap(), b"invalid json");
    assert_eq!(s.shard(0), original);
}

#[test]
fn corrupt_shard_and_corrupt_backup_report_errors_without_writes() {
    let s = Sandbox::new();
    s.rename("286", "Keep");
    let report = s.json(&["apply", "--force"]);
    let backup = s.backups().join(report["backup_id"].as_str().unwrap());
    let edited = s.shard(0);
    fs::write(backup.join("appinfo_00.vdf"), b"bad").unwrap();
    assert!(
        s.fail(&["backup", "restore", "--latest", "--force"])
            .contains("corrupt")
    );
    assert_eq!(s.shard(0), edited);
    fs::write(s.store.shard_path(0), b"broken").unwrap();
    s.fail(&["list", "--json"]);
    s.fail(&["apply", "-s", "--force"]);
    assert_eq!(s.shard(0), b"broken");
}
