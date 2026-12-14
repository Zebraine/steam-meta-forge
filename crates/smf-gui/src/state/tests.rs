use crate::i18n::EN;
use std::{fs, path::Path};

use clap::Parser;
use sha1::{Digest, Sha1};
use smf_core::{ArtworkSlot, PatchState, PatchValue, ProfileStore, resolve_steam_installation};
use smf_vdf::{
    KeyEncoding, MAGIC_V40, MAGIC_V41, MAGIC_V42, VdfMap, VdfValue, encode_binary, shard_filename,
    shard_index_for_app,
};
use tempfile::{TempDir, tempdir};

use super::*;
use crate::{
    editor::{
        MetadataDraft, RawValueType, apply_metadata_draft, drop_app_patch, edit_raw_field,
        save_launch_entries, toggle_app_patch_enabled,
    },
    format::{
        ArtworkStatus, account_label, appinfo_filename, apply_summary, artwork_change,
        artwork_status, artwork_tooltip, backup_badge, backup_compatible, backup_summary,
        can_compact, can_modify_artwork, changed_files, install_status, metadata_fields,
        pending_count, restored_files, version_label,
    },
    loader::{Options, load_profiles, save_settings, settings_require_reload},
    workflow::{ArtworkEdit, ProfileAction, apply_reviewed, tests::PNG},
};

fn app_map(name: &str, kind: &str) -> VdfMap {
    let mut map = VdfMap::new();
    for (key, text) in [("name", name), ("type", kind)] {
        map.set_path(&["appinfo", "common", key], VdfValue::String(text.into()))
            .unwrap();
    }
    map.set_path(
        &["appinfo", "config", "launch", "0", "executable"],
        VdfValue::String("original.sh".into()),
    )
    .unwrap();
    map
}

fn write_app(root: &Path, id: u32, name: &str, kind: &str) {
    write_app_map(root, id, &app_map(name, kind));
}

// Minimal one-entry v42 shards exercise the real core readers, including both checksums.
fn write_app_map(root: &Path, id: u32, map: &VdfMap) {
    let dir = root.join("appcache").join("appinfo");
    fs::create_dir_all(&dir).unwrap();
    let mut keys = Vec::new();
    let data = encode_binary(map, KeyEncoding::StringTable, &mut keys).unwrap();
    let mut index = [id, 0, 20 + data.len() as u32, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    for key in &keys {
        index.extend(key.as_bytes());
        index.push(0);
    }
    let shard = shard_index_for_app(id);
    let mut bytes = [
        MAGIC_V42,
        1,
        u32::from(shard),
        256,
        1,
        16,
        keys.len() as u32,
        index.len() as u32 - 16,
        data.len() as u32 + 20,
        crc32fast::hash(&index),
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect::<Vec<_>>();
    bytes.extend(crc32fast::hash(&bytes).to_le_bytes());
    bytes.extend(index);
    bytes.extend(Sha1::digest(&data));
    bytes.extend(data);
    fs::write(dir.join(shard_filename(shard)), bytes).unwrap();
}

fn fixture() -> (TempDir, Options) {
    let temp = tempdir().unwrap();
    let root = temp.path().join("Steam");
    write_app(&root, 286, "Alpha", "Game");
    write_app(&root, 87, "zulu", "Tool");
    write_app(&root, 142, "星图", "Game");
    fs::create_dir(root.join("steamapps")).unwrap();
    fs::write(
        root.join("steamapps").join("libraryfolders.vdf"),
        r#""libraryfolders" { "0" { "path" "Games" "apps" { "87" "1610612736" } } }"#,
    )
    .unwrap();
    let artwork = root.join("appcache").join("librarycache");
    fs::create_dir_all(&artwork).unwrap();
    fs::write(artwork.join("87_icon.jpg"), []).unwrap();

    let config = temp.path().join("config");
    let store = ProfileStore::open(&config).unwrap();
    store.ensure_initialized().unwrap();
    let mut patches = PatchSet::new("Preview");
    patches.set_field(
        87,
        ["appinfo", "common", "name"],
        PatchValue::String("Edited".into()),
    );
    patches.set_field(
        87,
        ["appinfo", "common", "name_localized", "english"],
        PatchValue::String("Custom".into()),
    );
    patches.set_app_enabled(286, false);
    store.save_profile("preview", &patches).unwrap();
    let options = Options {
        appinfo: Some(root),
        config_dir: Some(config),
        backups: Some(temp.path().join("backup")),
    };
    (temp, options)
}

fn loaded(options: Options) -> GuiState {
    let mut state = GuiState::default();
    state.start_loading(Loading::Scan);
    assert!(state.loading.is_some());
    let library = options
        .load(None, &mut state.discovered_installations)
        .unwrap();
    state.set_library(library);
    assert!(state.loading.is_none());
    state
}

fn ids(state: &GuiState) -> Vec<u32> {
    state.filtered_entries().map(|e| e.appid).collect()
}

fn pending_apply(state: &GuiState) -> &PendingApplyState {
    &state.library.as_ref().unwrap().pending_apply
}

#[test]
fn loading_selects_installed_and_resolves_local_assets() {
    let (_temp, options) = fixture();
    let state = loaded(options.clone());
    assert_eq!(state.appinfo_version().map(version_label), Some("v42"));
    assert_eq!(state.selected_appid, Some(87));
    assert_eq!(state.installation(), state.discovered_installations.first());
    assert_eq!(state.distinct_app_types(), ["Game", "Tool"]);
    let library = state.library.unwrap();
    assert_eq!(library.workspace.backups_dir, options.backups.unwrap());
    assert!(
        library.catalog.entries()[0]
            .icon_path
            .as_ref()
            .unwrap()
            .is_file()
    );
    let app = library
        .workspace
        .load_app_detail(87, &library.profiles.patches)
        .unwrap()
        .unwrap();
    assert_eq!(install_status(&app, &EN), "Installed (1.50 GiB)");
    assert_eq!(appinfo_filename(app.shard), "appinfo_02.vdf");
    let game = library
        .workspace
        .load_app_detail(286, &library.profiles.patches)
        .unwrap()
        .unwrap();
    assert_eq!(install_status(&game, &EN), "Not Installed");
}

#[test]
fn launch_platform_filter_defaults_off_and_survives_app_switches() {
    let (_temp, options) = fixture();
    let mut state = loaded(options);
    assert!(!state.launch_current_platform_only);
    state.launch_current_platform_only = true;
    state.select_app(286);
    assert_eq!(state.selected_appid, Some(286));
    assert!(state.launch_current_platform_only);
    assert_eq!(ids(&state), [286, 87, 142]);
}

#[test]
fn show_hidden_updates_counts_types_and_selection_and_clears_obsolete_filters() {
    let (_temp, options) = fixture();
    let root = options.appinfo.as_ref().unwrap();
    write_app(root, 1, "Bonus", "DLC");
    write_app(root, 2, "Settings", "Config");
    let mut unnamed = app_map("", "Game");
    unnamed.remove_path(&["appinfo", "common", "name"]);
    write_app_map(root, 3, &unnamed);
    let mut runtime = app_map("Runtime", "Tool");
    runtime.remove_path(&["appinfo", "config", "launch"]);
    write_app_map(root, 4, &runtime);

    let mut state = loaded(options.clone());
    assert!(!state.show_hidden());
    assert_eq!(ids(&state), [286, 87, 142]);
    assert_eq!(state.visible_total_count(), 3);
    assert_eq!(state.hidden_count(), 4);
    assert_eq!(state.distinct_app_types(), ["Game", "Tool"]);

    state.set_sort(CatalogSort::AppIdAsc);
    state.toggle_show_hidden();
    assert!(state.show_hidden());
    assert_eq!(ids(&state), [1, 2, 3, 4, 87, 142, 286]);
    assert_eq!(
        state.distinct_app_types(),
        ["Config", "DLC", "Game", "Tool"]
    );
    state.set_app_type(Some("DLC".into()));
    assert_eq!(ids(&state), [1]);
    assert_eq!(state.visible_total_count(), 7);
    assert_eq!(state.selected_appid, Some(1));

    let snapshot = options
        .load(None, &mut state.discovered_installations)
        .unwrap();
    state.set_library(snapshot);
    assert_eq!(ids(&state), [1]);
    state.toggle_show_hidden();
    assert!(!state.show_hidden());
    assert_eq!(state.filter.app_type, None);
    assert_eq!(state.distinct_app_types(), ["Game", "Tool"]);
    assert_eq!(ids(&state), [87, 142, 286]);
    assert_eq!(state.visible_total_count(), 3);
    assert_eq!(state.selected_appid, Some(87));
}

#[test]
fn sidebar_ranges_use_filtered_order_and_clip_after_a_query_change() {
    let (_temp, options) = fixture();
    let mut state = loaded(options);
    let range_ids = |state: &GuiState, range| {
        state
            .filtered_range(range)
            .map(|e| e.appid)
            .collect::<Vec<_>>()
    };
    assert_eq!(range_ids(&state, 1..3), [87, 142]);
    state.set_query("alpha");
    assert_eq!(range_ids(&state, 0..3), [286]);
    assert!(range_ids(&state, 2..3).is_empty());
}

#[test]
fn query_type_installation_and_sort_compose_and_clear_selection() {
    let (_temp, options) = fixture();
    let mut state = loaded(options);
    assert_eq!(ids(&state), [286, 87, 142]);
    state.set_sort(CatalogSort::AppIdAsc);
    assert_eq!(ids(&state), [87, 142, 286]);
    state.set_query(" ALp ");
    assert_eq!(ids(&state), [286]);
    assert_eq!(state.selected_appid, Some(286));
    state.set_query("星");
    assert_eq!(ids(&state), [142]);
    state.set_query("28");
    assert_eq!(ids(&state), [286]);
    state.set_query(" ");
    state.set_app_type(Some("Game".into()));
    assert_eq!(ids(&state), [142, 286]);
    state.toggle_installed_only();
    assert_eq!(state.filtered_entries().len(), 0);
    assert_eq!(state.selected_appid, None);
    state.select_app(142);
    assert_eq!(state.selected_appid, None);
    state.set_app_type(None);
    assert_eq!(ids(&state), [87]);
    state.toggle_installed_only();
    state.set_sort(CatalogSort::InstalledFirst);
    assert_eq!(ids(&state), [87, 142, 286]);
    state.select_app(142);
    state.select_tab(DetailTab::LaunchMenu);
    assert_eq!(state.selected_appid, Some(142));
    assert_eq!(state.active_tab, DetailTab::LaunchMenu);
}

#[test]
fn switching_profile_persists_and_rebuilds_details_and_filtered_badges() {
    let (_temp, options) = fixture();
    let mut state = loaded(options);
    let library = state.library.as_ref().unwrap();
    let ws = library.workspace.clone();
    let original = fs::read(ws.store.v42().unwrap().shard_path(2)).unwrap();
    state.selected_detail = ws.load_app_detail(87, &library.profiles.patches).unwrap();
    state.select_tab(DetailTab::Metadata);
    let switch = |id: &str| {
        load_profiles(&ws.profiles, Some(id.into()))
            .map(|profiles| profiles.with_pending_apply(&ws))
    };
    assert!(state.set_profiles(switch("preview").unwrap()));
    assert_eq!(pending_apply(&state).pending_count(), 1);
    assert_eq!(ws.profiles.active_profile_id().unwrap(), "preview");
    assert!(state.selected_detail.is_none());
    assert_eq!(state.active_tab, DetailTab::Metadata);
    state.set_sort(CatalogSort::ModifiedFirst);
    assert_eq!(ids(&state), [87, 286, 142]);
    state.toggle_modified_only();
    assert_eq!(ids(&state), [87, 286]);
    assert_eq!(
        state
            .filtered_entries()
            .map(|e| e.patch_state)
            .collect::<Vec<_>>(),
        [PatchState::Enabled, PatchState::Disabled]
    );
    let profiles = &state.library.as_ref().unwrap().profiles;
    let detail = ws.load_app_detail(87, &profiles.patches).unwrap().unwrap();
    assert_eq!(detail.effective_metadata.name.as_deref(), Some("Edited"));
    assert_eq!(detail.pending_changes.len(), 2);
    let comparison = metadata_fields(&detail.metadata, &detail.effective_metadata, &EN);
    assert_eq!(
        comparison
            .iter()
            .filter(|field| field.original != field.effective)
            .count(),
        2
    );
    assert!(
        comparison
            .iter()
            .any(|field| field.original.is_none() && field.effective.as_deref() == Some("Custom"))
    );
    assert!(switch("missing").is_err());
    assert_eq!(ws.profiles.active_profile_id().unwrap(), "preview");
    assert!(state.set_profiles(switch("default").unwrap()));
    assert_eq!(pending_apply(&state).pending_count(), 0);
    assert!(ids(&state).is_empty());
    assert_eq!(state.selected_appid, None);
    assert_eq!(
        fs::read(ws.store.v42().unwrap().shard_path(2)).unwrap(),
        original
    );
}

#[test]
fn profile_manager_refreshes_pending_on_import_clone_and_switch() {
    let (temp, options) = fixture();
    let mut state = editable(options);
    let ws = state.library.as_ref().unwrap().workspace.clone();
    let export = temp.path().join("preview.json");
    ws.profiles.export_profile("preview", &export).unwrap();
    let run = |action: ProfileAction, id: &str| {
        action
            .execute(&EN, &ws.profiles, id, "", export.to_str().unwrap(), true)
            .unwrap()
            .with_pending_apply(&ws)
    };
    assert!(state.set_profiles(run(ProfileAction::Import, "default")));
    assert_eq!(pending_apply(&state).pending_count(), 1);

    // The active profile stays the same during Clone, but Steam's cache may have changed.
    let mut app = app_map("Edited", "Tool");
    app.set_path(
        &["appinfo", "common", "name_localized", "english"],
        VdfValue::String("Custom".into()),
    )
    .unwrap();
    write_app_map(&ws.installation.root, 87, &app);
    assert!(!state.set_profiles(run(ProfileAction::Clone("default".into()), "copy")));
    let pending = pending_apply(&state);
    assert_eq!(pending.pending_count(), 0);
    assert_eq!(pending.unchanged_count(), 1);

    write_app(&ws.installation.root, 87, "zulu", "Tool");
    assert!(state.set_profiles(run(ProfileAction::Switch("copy".into()), "")));
    let pending = pending_apply(&state);
    assert_eq!(pending.pending_apps, BTreeSet::from([87]));
    assert_eq!(pending.unchanged_count(), 0);
}

#[test]
fn switching_installation_deduplicates_custom_root_and_drops_obsolete_type() {
    let (temp, options) = fixture();
    let other = temp.path().join("another");
    write_app(&other, 286, "Only app", "Demo");
    let second = resolve_steam_installation(Some(&other)).unwrap();
    let mut state = loaded(options.clone());
    state.set_app_type(Some("Tool".into()));
    state.discovered_installations.push(second.clone());
    let snapshot = options
        .load(Some(second.clone()), &mut state.discovered_installations)
        .unwrap();
    state.set_library(snapshot);
    assert_eq!(state.installation(), Some(&second));
    assert_eq!(state.discovered_installations.len(), 2);
    assert_eq!(state.filter.app_type, None);
    assert_eq!(state.selected_appid, Some(286));
    assert_eq!(state.distinct_app_types(), ["Demo"]);
}

#[test]
fn failed_reload_preserves_the_last_successful_snapshot() {
    let (_temp, mut options) = fixture();
    let mut state = loaded(options.clone());
    state.start_loading(Loading::Scan);
    options.appinfo = None;
    let error = options.load(None, &mut Vec::new()).err().unwrap();
    state.load_failed(error);
    assert!(state.loading.is_none());
    assert!(
        state
            .error_message
            .as_ref()
            .unwrap()
            .to_string()
            .contains("Steam")
    );
    assert_eq!(state.selected_appid, Some(87));
    assert_eq!(state.filtered_entries().len(), 3);
}

#[test]
fn explicit_path_wins_over_saved_root_and_discovery() {
    let (temp, mut options) = fixture();
    let saved = temp.path().join("saved");
    write_app(&saved, 286, "Saved copy", "Tool");
    let store = ProfileStore::open(options.config_dir.as_ref().unwrap()).unwrap();
    let mut config = store.load_state().unwrap();
    config.steam_root_override = Some(saved.clone());
    store.save_state(&config).unwrap();

    let explicit = loaded(options.clone());
    assert_eq!(
        Some(&explicit.installation().unwrap().root),
        options.appinfo.as_ref()
    );
    let mut discovered = explicit.discovered_installations;
    options.appinfo = None;
    let from_config = options.load(None, &mut discovered).unwrap();
    assert_eq!(from_config.workspace.installation.root, saved);
    assert_eq!(discovered.len(), 2);
}

#[test]
fn refresh_keeps_the_selected_app_and_invalidates_old_details() {
    let (_temp, options) = fixture();
    let mut state = loaded(options.clone());
    state.select_app(142);
    let library = state.library.as_ref().unwrap();
    state.selected_detail = library
        .workspace
        .load_app_detail(142, &library.profiles.patches)
        .unwrap();
    state.select_tab(DetailTab::RawVdf);
    let snapshot = options
        .load(
            state.installation().cloned(),
            &mut state.discovered_installations,
        )
        .unwrap();
    state.set_library(snapshot);
    assert_eq!(state.selected_appid, Some(142));
    assert_eq!(state.active_tab, DetailTab::RawVdf);
    assert!(state.selected_detail.is_none());
}

#[test]
fn command_line_accepts_all_path_overrides() {
    let options = Options::try_parse_from([
        "smf-gui",
        "--appinfo",
        "cache",
        "--config-dir",
        "cfg",
        "--backups",
        "bak",
    ])
    .unwrap();
    assert_eq!(options.appinfo.as_deref(), Some(Path::new("cache")));
    assert_eq!(options.config_dir.as_deref(), Some(Path::new("cfg")));
    assert_eq!(options.backups.as_deref(), Some(Path::new("bak")));
}

fn editable(options: Options) -> GuiState {
    let mut state = loaded(options);
    let library = state.library.as_ref().unwrap();
    state.selected_detail = library
        .workspace
        .load_app_detail(87, &library.profiles.patches)
        .unwrap();
    state
}

#[test]
fn note_only_and_missing_apps_are_not_pending_and_launch_edits_use_cached_detail() {
    let (_temp, options) = fixture();
    let store = options.profile_store().unwrap();
    let mut patches = store.load_active_profile().unwrap();
    patches.app_mut(87).note = Some("Keep the original launcher".into());
    patches.set_field(999, ["name"], PatchValue::String("Missing".into()));
    store.save_profile("default", &patches).unwrap();
    let mut state = editable(options);
    let library = state.library.as_ref().unwrap();
    let ws = &library.workspace;
    assert_eq!(ws.plan_apply(&patches).unwrap().total_changed_apps(), 0);
    assert_eq!(library.pending_apply.pending_count(), 0);
    assert_eq!(library.pending_apply.unchanged_apps, BTreeSet::from([87]));
    assert_eq!(library.pending_apply.skipped_apps, BTreeSet::from([999]));

    // A fresh plan would now skip 87. Both edits must use the loaded AppDetail.
    fs::remove_file(ws.store.v42().unwrap().shard_path(shard_index_for_app(87))).unwrap();
    for changed in [true, false] {
        state
            .mutate_active_profile(&EN, |patches, app| {
                let mut entries = app.metadata.launch_entries.clone();
                if changed {
                    entries[0].executable = "new.sh".into();
                }
                save_launch_entries(patches, app, entries);
                Ok(())
            })
            .unwrap();
        let pending = pending_apply(&state);
        assert_eq!(pending.pending_count(), usize::from(changed));
        assert_eq!(pending.unchanged_count(), usize::from(!changed));
        assert_eq!(pending.skipped_apps, BTreeSet::from([999]));
    }
}

#[test]
fn failed_planning_keeps_only_enabled_nonempty_patches_pending() {
    let (_temp, options) = fixture();
    let store = options.profile_store().unwrap();
    let mut patches = store.load_active_profile().unwrap();
    patches.set_artwork(87, ArtworkSlot::Hero, smf_core::ArtworkPatch::Clear);
    patches.app_mut(142).note = Some("No operations".into());
    patches.set_field(286, ["name"], PatchValue::String("Disabled".into()));
    patches.set_app_enabled(286, false);
    store.save_profile("default", &patches).unwrap();
    let library = loaded(options).library.unwrap();
    assert!(matches!(
        library.workspace.plan_apply(&patches),
        Err(smf_core::CoreError::SteamAccountNotFound(_))
    ));
    assert_eq!(library.pending_apply.pending_apps, BTreeSet::from([87]));
    assert_eq!(library.pending_apply.unchanged_count(), 0);
    assert_eq!(library.pending_apply.skipped_count(), 0);
}

fn assert_applied_after_reload(options: &Options) {
    let library = loaded(options.clone()).library.unwrap();
    let plan = library
        .workspace
        .plan_apply(&library.profiles.patches)
        .unwrap();
    assert_eq!(plan.total_changed_apps(), 0);
    assert_eq!(library.pending_apply.pending_count(), 0);
    assert_eq!(library.pending_apply.unchanged_count(), 1);
    assert_eq!(library.pending_apply.unchanged_apps, BTreeSet::from([87]));
}

fn edit_artwork(state: &mut GuiState, slot: ArtworkSlot, edit: ArtworkEdit) {
    let library = state.library.as_ref().unwrap();
    let (profiles, detail) = library
        .profiles
        .clone()
        .save_artwork(
            &library.workspace,
            state.selected_appid.unwrap(),
            slot,
            edit,
            state.selected_detail.clone(),
            &EN,
        )
        .unwrap();
    state.finish_artwork(profiles, detail);
}

#[test]
fn icon_info_and_missing_hash_guard_are_localized_and_do_not_save_an_override() {
    let zh = crate::i18n::tr(smf_core::UiLanguage::ZhCn);
    assert_eq!(
        EN.icon_scope,
        "Overwrites Steam's local librarycache icon (affects all accounts). Steam may replace it after a cache refresh or game update; re-apply your profile or restore from Backups."
    );
    assert_eq!(
        zh.icon_scope,
        "覆写 Steam 本地 librarycache 图标缓存（对所有账号生效）。Steam 刷新缓存或游戏更新时可能被覆盖，重新应用 Profile 即可恢复，也可通过备份还原原图标。"
    );
    assert_eq!(
        EN.no_icon_hash,
        "This app has no Steam icon hash in appinfo"
    );
    assert_eq!(zh.no_icon_hash, "该应用在 appinfo 中没有 Steam 图标哈希");
    let (temp, options) = fixture();
    let state = editable(options);
    let library = state.library.unwrap();
    let detail = state.selected_detail.unwrap();
    // The flat fallback can be displayed but does not identify a writable cache entry.
    assert_eq!(
        artwork_status(&detail, ArtworkSlot::Icon),
        ArtworkStatus::Official
    );
    assert!(!can_modify_artwork(&detail, ArtworkSlot::Icon));
    assert!(can_modify_artwork(&detail, ArtworkSlot::Hero));
    let image = temp.path().join("icon.png");
    fs::write(&image, PNG).unwrap();
    for s in [&EN, zh] {
        let error = library
            .profiles
            .clone()
            .save_artwork(
                &library.workspace,
                87,
                ArtworkSlot::Icon,
                ArtworkEdit::Set(image.clone()),
                Some(detail.clone()),
                s,
            )
            .err()
            .unwrap();
        assert_eq!(error, s.no_icon_hash);
    }
    assert_eq!(
        library.workspace.profiles.load_active_profile().unwrap(),
        *library.profiles.patches
    );
}

#[test]
fn icon_edit_and_revert_update_both_previews_and_review_without_an_account() {
    use ArtworkSlot::Icon;
    let (temp, options) = fixture();
    let root = options.appinfo.as_ref().unwrap();
    let mut app = app_map("zulu", "Tool");
    app.set_path(
        &["appinfo", "common", "icon"],
        VdfValue::String("hash87".into()),
    )
    .unwrap();
    write_app_map(root, 87, &app);
    let live = root.join("appcache/librarycache/87/hash87.jpg");
    fs::create_dir_all(live.parent().unwrap()).unwrap();
    fs::write(&live, b"original").unwrap();
    let mut state = editable(options);
    let image = temp.path().join("icon.png");
    fs::write(&image, PNG).unwrap();
    let detail = state.selected_detail.as_ref().unwrap();
    assert!(can_modify_artwork(detail, Icon));
    assert_eq!(artwork_status(detail, Icon), ArtworkStatus::Official);
    edit_artwork(&mut state, Icon, ArtworkEdit::Set(image));
    assert_eq!(pending_apply(&state).pending_count(), 1);
    let detail = state.selected_detail.as_ref().unwrap();
    let managed = detail.artwork.icon.clone().unwrap();
    assert_eq!(managed.extension().unwrap(), "jpg");
    assert_eq!(
        state
            .filtered_entries()
            .find(|e| e.appid == 87)
            .unwrap()
            .icon_path
            .as_ref(),
        Some(&managed)
    );
    assert_eq!(artwork_status(detail, Icon), ArtworkStatus::PendingCustom);
    assert_eq!(pending_count(detail), 1);
    assert!(artwork_tooltip(detail, Icon, &EN).contains("librarycache"));
    let library = state.library.as_ref().unwrap();
    let ws = &library.workspace;
    let patches = &library.profiles.patches;
    let plan = ws.plan_apply(patches).unwrap();
    assert_eq!(plan.artwork_changes, detail.pending_artwork_changes);
    assert!(plan.artwork_account_id.is_none());
    let action = artwork_change(&plan.artwork_changes[0], &EN);
    assert!(action.contains("librarycache") && action.contains("hash87.jpg"));
    let report = apply_reviewed(
        &EN,
        ws,
        patches,
        &plan,
        &smf_core::ApplyOptions {
            force_while_steam_running: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(fs::read(&live).unwrap(), fs::read(&managed).unwrap());
    let changed = changed_files(&report, &EN);
    assert!(changed.contains("librarycache") && !changed.contains("Steam account"));
    let backup = ws.list_backups().unwrap().pop().unwrap();
    assert!(backup_compatible(&backup, Some(AppInfoVersion::V40)));
    assert!(backup_compatible(&backup, Some(AppInfoVersion::V41)));
    let summary = backup_summary(&backup, &EN);
    assert!(summary.contains("librarycache") && !summary.contains("account"));
    let zh = crate::i18n::tr(smf_core::UiLanguage::ZhCn);
    assert!(backup_summary(&backup, zh).contains("缓存"));
    assert_eq!(
        ws.restore_backup(&backup.id, true)
            .unwrap()
            .restored_artwork_slots,
        1
    );
    assert_eq!(fs::read(&live).unwrap(), b"original");
    edit_artwork(&mut state, Icon, ArtworkEdit::Revert);
    let library = state.library.unwrap();
    let reverted = state.selected_detail.unwrap();
    assert_eq!(library.pending_apply.pending_count(), 0);
    assert_eq!(reverted.artwork.icon.as_ref(), Some(&live));
    assert_eq!(library.catalog.entries()[0].icon_path, Some(live));
    assert_eq!(artwork_status(&reverted, Icon), ArtworkStatus::Official);
    assert_eq!(pending_count(&reverted), 0);
    assert!(!managed.exists());
}

#[test]
fn artwork_previews_and_counts_follow_the_profile_even_after_metadata_edits() {
    use ArtworkSlot::*;
    let (temp, options) = fixture();
    let root = options.appinfo.as_ref().unwrap();
    let official = root.join("appcache/librarycache/87_library_hero.jpg");
    let grid = root.join("userdata/123/config/grid");
    fs::create_dir_all(&grid).unwrap();
    fs::write(&official, PNG).unwrap();
    let custom = grid.join("87_hero.jpg");
    fs::write(&custom, PNG).unwrap();
    fs::write(root.join("appcache/librarycache/87_header.jpg"), PNG).unwrap();
    let mut state = editable(options);
    let detail = state.selected_detail.as_ref().unwrap();
    assert_eq!(artwork_status(detail, Logo), ArtworkStatus::Missing);
    assert_eq!(artwork_status(detail, Header), ArtworkStatus::Official);
    assert_eq!(artwork_status(detail, Hero), ArtworkStatus::Custom);
    assert_eq!(detail.artwork.hero.as_ref(), Some(&custom));
    edit_artwork(&mut state, Hero, ArtworkEdit::Clear);
    let cleared = state.selected_detail.as_ref().unwrap();
    assert_eq!(artwork_status(cleared, Hero), ArtworkStatus::PendingClear);
    assert_eq!(cleared.artwork.hero.as_ref(), Some(&official));
    assert_eq!(pending_count(cleared), 1);
    assert!(artwork_change(&cleared.pending_artwork_changes[0], &EN).contains("87_hero.jpg"));
    let image = temp.path().join("logo.png");
    fs::write(&image, PNG).unwrap();
    edit_artwork(&mut state, Logo, ArtworkEdit::Set(image.clone()));
    let preview = state.selected_detail.as_ref().unwrap();
    fs::remove_file(&image).unwrap();
    let managed = preview.artwork.logo.clone().unwrap();
    assert!(managed.starts_with(temp.path().join("config/artwork")));
    assert_eq!(fs::read(&managed).unwrap(), PNG);
    assert_eq!(artwork_status(preview, Logo), ArtworkStatus::PendingCustom);
    let tooltip = artwork_tooltip(preview, Logo, &EN);
    assert!(tooltip.contains("1×1 PNG") && tooltip.contains("87_logo.png"));
    assert_eq!(pending_count(preview), 2);
    let library = state.library.as_ref().unwrap();
    assert_eq!(library.pending_apply.pending_count(), 1);
    assert_eq!(
        library.catalog.entries()[0].patch_state,
        PatchState::Pending
    );
    state
        .mutate_active_profile(&EN, |patches, detail| {
            patches.set_field(
                detail.appid,
                ["appinfo", "common", "name"],
                PatchValue::String("New".into()),
            );
            Ok(())
        })
        .unwrap();
    let preview = state.selected_detail.as_ref().unwrap();
    assert_eq!(preview.artwork.logo.as_ref(), Some(&managed));
    assert_eq!(pending_count(preview), 3);
    assert_eq!(pending_apply(&state).pending_count(), 1);
    edit_artwork(&mut state, Hero, ArtworkEdit::Revert);
    let reverted = state.selected_detail.as_ref().unwrap();
    assert_eq!(reverted.artwork.hero.as_ref(), Some(&custom));
    assert_eq!(reverted.artwork.logo.as_ref(), Some(&managed));
    assert_eq!(pending_count(reverted), 2);
    edit_artwork(&mut state, Logo, ArtworkEdit::Revert);
    let reverted = state.selected_detail.unwrap();
    assert_eq!(pending_count(&reverted), 1);
    assert!(!managed.exists());
}

#[test]
fn artwork_reuses_loaded_detail_and_updates_only_the_active_summary() {
    let (temp, options) = fixture();
    let mut state = editable(options);
    let library = state.library.as_ref().unwrap();
    let other = library.profiles.summaries[1].clone();
    let shard = library
        .workspace
        .store
        .v42()
        .unwrap()
        .shard_path(shard_index_for_app(87));
    fs::remove_file(shard).unwrap();
    let image = temp.path().join("hero.png");
    fs::write(&image, PNG).unwrap();

    edit_artwork(&mut state, ArtworkSlot::Hero, ArtworkEdit::Set(image));
    let library = state.library.as_ref().unwrap();
    let detail = state.selected_detail.as_ref().unwrap();
    let summary = &library.profiles.summaries[0];
    assert_eq!((summary.app_count, summary.enabled_app_count), (1, 1));
    assert_eq!(library.profiles.summaries[1], other);
    assert_eq!(
        library.catalog.entries()[0].patch_state,
        PatchState::Pending
    );
    assert_eq!(
        detail.patch.as_ref(),
        library.profiles.patches.apps.get(&87)
    );
    assert!(detail.artwork.hero.is_some());

    edit_artwork(&mut state, ArtworkSlot::Hero, ArtworkEdit::Revert);
    let library = state.library.unwrap();
    let detail = state.selected_detail.unwrap();
    assert!(detail.patch.is_none());
    assert_eq!(detail.artwork.hero, detail.official_artwork.hero);
    assert_eq!(library.catalog.entries()[0].patch_state, PatchState::None);
    assert_eq!(
        library.profiles.summaries,
        library.workspace.profiles.list_profiles().unwrap()
    );
}

#[test]
fn artwork_rejects_a_profile_changed_or_switched_during_selection() {
    let (_temp, options) = fixture();
    let state = editable(options);
    let library = state.library.unwrap();
    let store = &library.workspace.profiles;
    let edit = || {
        library.profiles.clone().save_artwork(
            &library.workspace,
            87,
            ArtworkSlot::Hero,
            ArtworkEdit::Clear,
            None,
            &EN,
        )
    };
    store.set_active_profile("preview").unwrap();
    assert_eq!(edit().err().unwrap(), EN.profile_changed);
    store.set_active_profile("default").unwrap();
    store
        .clear_artwork("default", 87, ArtworkSlot::Header)
        .unwrap();
    let updated = store.load_active_profile().unwrap();
    assert_eq!(edit().err().unwrap(), EN.profile_changed);
    assert_eq!(store.load_active_profile().unwrap(), updated);
}

#[test]
fn artwork_reload_respects_new_selections_and_the_modified_only_filter() {
    let (temp, options) = fixture();
    let image = temp.path().join("hero.png");
    fs::write(&image, PNG).unwrap();
    let mut state = editable(options);
    state.start_loading(Loading::Artwork);
    let library = state.library.as_ref().unwrap();
    let (profiles, preview) = library
        .profiles
        .clone()
        .save_artwork(
            &library.workspace,
            87,
            ArtworkSlot::Hero,
            ArtworkEdit::Set(image),
            None,
            &EN,
        )
        .unwrap();
    assert!(preview.active_account.is_none());
    assert!(preview.artwork.hero.is_some());
    assert!(matches!(
        library.workspace.plan_apply(&profiles.patches),
        Err(smf_core::CoreError::SteamAccountNotFound(_))
    ));
    state.select_app(142);
    state.finish_artwork(profiles, preview);
    assert!(state.loading.is_none());
    assert_eq!(state.selected_appid, Some(142));
    assert!(state.selected_detail.is_none());
    state.toggle_modified_only();
    assert_eq!(ids(&state), [87]);
    edit_artwork(&mut state, ArtworkSlot::Hero, ArtworkEdit::Revert);
    assert!(ids(&state).is_empty());
    assert!(state.selected_appid.is_none() && state.selected_detail.is_none());
}

#[test]
fn invalid_image_preserves_the_active_profile_and_preview() {
    let (temp, options) = fixture();
    let state = editable(options);
    let library = state.library.unwrap();
    let path = temp.path().join("bad.png");
    fs::write(&path, b"corrupt").unwrap();
    let edit = || {
        library.profiles.clone().save_artwork(
            &library.workspace,
            87,
            ArtworkSlot::Hero,
            ArtworkEdit::Set(path.clone()),
            None,
            &EN,
        )
    };
    assert!(edit().is_err());
    fs::File::create(&path)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    assert!(edit().err().unwrap().contains("32 MiB"));
    assert_eq!(
        library.workspace.profiles.load_active_profile().unwrap(),
        *library.profiles.patches
    );
    assert_eq!(pending_count(&state.selected_detail.unwrap()), 0);
}

#[test]
fn artwork_only_and_combined_review_apply_and_restore() {
    use crate::i18n::tr;
    let zh = tr(smf_core::UiLanguage::ZhCn);
    for combined in [false, true] {
        let (temp, options) = fixture();
        let root = options.appinfo.as_ref().unwrap();
        let grid = root.join("userdata/123/config/grid");
        fs::create_dir_all(&grid).unwrap();
        let before = grid.join("87_hero.jpg");
        let after = grid.join("87_hero.png");
        fs::write(&before, b"previous").unwrap();
        let image = temp.path().join("hero.png");
        fs::write(&image, PNG).unwrap();
        let shard = root.join("appcache/appinfo/appinfo_02.vdf");
        let original = fs::read(&shard).unwrap();
        if combined {
            options
                .profile_store()
                .unwrap()
                .set_active_profile("preview")
                .unwrap();
        }
        let mut state = loaded(options.clone());
        edit_artwork(&mut state, ArtworkSlot::Hero, ArtworkEdit::Set(image));
        let library = state.library.unwrap();
        let detail = state.selected_detail.unwrap();
        let ws = &library.workspace;
        let patches = &library.profiles.patches;
        let plan = ws.plan_apply(patches).unwrap();
        assert_eq!(library.pending_apply.pending_count(), 1);
        assert_eq!(
            library.pending_apply.pending_count(),
            plan.total_changed_apps()
        );
        assert_eq!(library.pending_apply, PendingApplyState::from_plan(&plan));
        assert_eq!(plan.artwork_changes, detail.pending_artwork_changes);
        assert_eq!(plan.artwork_account_id.as_deref(), Some("123"));
        assert_eq!(can_compact(&plan), combined);
        assert_eq!(plan.shards.is_empty(), !combined);
        assert!(!plan.is_empty());
        let summary = apply_summary(&plan, &EN);
        assert!(summary.contains("1 artwork slot"));
        assert_eq!(summary.contains("shard"), combined);
        let action = artwork_change(&plan.artwork_changes[0], &EN);
        assert!(action.contains("87_hero.png") && action.contains("87_hero.jpg"));
        let report = apply_reviewed(
            &EN,
            ws,
            patches,
            &plan,
            &smf_core::ApplyOptions {
                force_while_steam_running: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!before.exists());
        assert_eq!(fs::read(&after).unwrap(), PNG);
        assert_eq!(fs::read(&shard).unwrap() != original, combined);
        assert_applied_after_reload(&options);
        let changes = changed_files(&report, &EN);
        assert!(changes.contains("87_hero.png") && changes.contains("87_hero.jpg"));
        assert_eq!(changes.contains("shards"), combined);
        let backup = ws.list_backups().unwrap().pop().unwrap();
        assert!(backup_compatible(&backup, Some(AppInfoVersion::V42)));
        for version in [AppInfoVersion::V40, AppInfoVersion::V41] {
            assert_eq!(backup_compatible(&backup, Some(version)), !combined);
        }
        assert_eq!(
            backup_badge(&backup, &EN),
            if combined { "v42 + Artwork" } else { "Artwork" }
        );
        assert_eq!(
            backup_badge(&backup, zh),
            if combined {
                "v42 + 封面图"
            } else {
                "封面图"
            }
        );
        assert!(backup_summary(&backup, &EN).contains("Steam account 123"));
        let restored = ws.restore_backup(&backup.id, true).unwrap();
        assert_eq!(restored.restored_artwork_slots, 1);
        assert!(restored_files(&restored, &EN).contains("1 artwork slot"));
        assert_eq!(restored_files(&restored, &EN).contains("shards"), combined);
        assert_eq!(fs::read(before).unwrap(), b"previous");
        assert!(!after.exists());
        assert_eq!(fs::read(&shard).unwrap(), original);
        assert_eq!(
            loaded(options).library.unwrap().pending_apply,
            library.pending_apply
        );
    }
}

#[test]
fn account_settings_reload_the_catalog_detail_and_apply_target() {
    let (_temp, options) = fixture();
    let root = options.appinfo.as_ref().unwrap();
    fs::create_dir_all(root.join("config")).unwrap();
    fs::write(
        root.join("config/loginusers.vdf"),
        r#""users" {
        "76561197960265730" { "PersonaName" "Recent" "MostRecent" "1" }
        "76561197960265729" { "AccountName" "Other" }
    }"#,
    )
    .unwrap();
    let grid = root.join("userdata/1/config/grid");
    fs::create_dir_all(&grid).unwrap();
    fs::write(grid.join("87_hero.png"), PNG).unwrap();
    let store = options.profile_store().unwrap();
    store
        .clear_artwork("default", 87, ArtworkSlot::Hero)
        .unwrap();
    let mut state = editable(options.clone());
    let library = state.library.as_ref().unwrap();
    assert_eq!(account_label(&library.accounts[0]), "Recent · 2");
    assert_eq!(account_label(&library.accounts[1]), "Other · 1");
    assert_eq!(
        library.catalog.entries()[0].patch_state,
        PatchState::Enabled
    );
    assert_eq!(pending_count(state.selected_detail.as_ref().unwrap()), 0);
    for account in [Some("1"), None] {
        let previous = store.load_state().unwrap();
        let mut draft = previous.clone();
        draft.steam_account_id = account.map(str::to_owned);
        let saved = save_settings(&store, draft).unwrap();
        assert!(settings_require_reload(&previous, &saved));
        assert_eq!(
            options.load_settings().unwrap().steam_account_id.as_deref(),
            account
        );
        let library = options
            .clone()
            .load(
                state.installation().cloned(),
                &mut state.discovered_installations,
            )
            .unwrap();
        state.set_library(library);
        assert!(state.selected_detail.is_none());
        let library = state.library.as_ref().unwrap();
        let ws = &library.workspace;
        let detail = ws
            .load_app_detail(87, &library.profiles.patches)
            .unwrap()
            .unwrap();
        let target = account.unwrap_or("2");
        assert_eq!(detail.active_account.as_ref().unwrap().account_id, target);
        assert_eq!(pending_count(&detail), usize::from(account.is_some()));
        assert_eq!(
            library.catalog.entries()[0].patch_state == PatchState::Pending,
            account.is_some()
        );
        let plan = ws.plan_apply(&library.profiles.patches).unwrap();
        assert_eq!(plan.artwork_account_id.as_deref(), Some(target));
        assert_eq!(plan.artwork_changes, detail.pending_artwork_changes);
    }
}

fn monolithic_round_trip(magic: u32, label: &str) {
    let temp = tempdir().unwrap();
    let root = temp.path().join("Steam");
    let cache = root.join("appcache");
    fs::create_dir_all(&cache).unwrap();
    let path = cache.join("appinfo.vdf");
    let map = app_map("Original", "Game");
    let mut keys = Vec::new();
    let mut bytes = magic.to_le_bytes().to_vec();
    bytes.extend(1u32.to_le_bytes());
    let encoding = if magic == MAGIC_V41 {
        bytes.extend([0; 8]);
        KeyEncoding::StringTable
    } else {
        KeyEncoding::Inline
    };
    let payload = encode_binary(&map, encoding, &mut keys).unwrap();
    bytes.extend(87u32.to_le_bytes());
    bytes.extend((60 + payload.len() as u32).to_le_bytes());
    bytes.extend([0; 40]);
    bytes.extend(Sha1::digest(&payload));
    bytes.extend(payload);
    bytes.extend(0u32.to_le_bytes());
    if magic == MAGIC_V41 {
        let offset = bytes.len() as u64;
        bytes[8..16].copy_from_slice(&offset.to_le_bytes());
        bytes.extend((keys.len() as u32).to_le_bytes());
        for key in keys {
            bytes.extend(key.as_bytes());
            bytes.push(0);
        }
    }
    fs::write(&path, &bytes).unwrap();
    let options = Options {
        appinfo: Some(path.clone()),
        config_dir: Some(temp.path().join("config")),
        backups: Some(temp.path().join("backups")),
    };
    let mut state = editable(options.clone());
    assert_eq!(state.selected_appid, Some(87));
    assert_eq!(state.appinfo_version().map(version_label), Some(label));
    assert_eq!(state.filtered_entries().next().unwrap().shard, None);
    state
        .mutate_active_profile(&EN, |patches, detail| {
            let mut draft = MetadataDraft::from_detail(detail);
            draft.name = "Edited".into();
            apply_metadata_draft(&EN, patches, detail, &draft)?;
            Ok(())
        })
        .unwrap();
    let detail = state.selected_detail.as_ref().unwrap();
    assert_eq!(version_label(detail.version), label);
    assert_eq!(appinfo_filename(detail.shard), "appinfo.vdf");
    let library = state.library.as_ref().unwrap();
    let ws = &library.workspace;
    let patches = &library.profiles.patches;
    let plan = ws.plan_apply(patches).unwrap();
    assert_eq!(library.pending_apply.pending_count(), 1);
    assert_eq!(library.pending_apply, PendingApplyState::from_plan(&plan));
    assert_eq!(apply_summary(&plan, &EN), "1 app in appinfo.vdf");
    assert_eq!(plan.monolithic_apps[0].changes, detail.pending_changes);
    assert_eq!(
        appinfo_filename(plan.monolithic_apps[0].shard),
        "appinfo.vdf"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let report = apply_reviewed(
        &EN,
        ws,
        patches,
        &plan,
        &smf_core::ApplyOptions {
            force_while_steam_running: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(changed_files(&report, &EN), "Changed file  ·  appinfo.vdf");
    let applied = ws.load_app_detail(87, patches).unwrap().unwrap();
    assert_eq!(applied.metadata.name.as_deref(), Some("Edited"));
    assert!(applied.pending_changes.is_empty());
    assert_applied_after_reload(&options);
    let backups = ws.list_backups().unwrap();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        backup_summary(&backups[0], &EN),
        format!("appinfo.vdf ({label})")
    );
    let restored = ws.restore_backup(&backups[0].id, true).unwrap();
    assert_eq!(restored_files(&restored, &EN), "Restored  ·  appinfo.vdf");
    assert_eq!(fs::read(&path).unwrap(), bytes);

    // A reload after a Steam upgrade must not reopen the stale selected file.
    write_app(&root, 286, "Migrated", "Game");
    let snapshot = options
        .load(state.installation().cloned(), &mut Vec::new())
        .unwrap();
    state.set_library(snapshot);
    assert_eq!(state.appinfo_version().map(version_label), Some("v42"));
    assert_eq!(state.selected_appid, Some(286));
}

#[test]
fn v41_review_apply_and_restore() {
    monolithic_round_trip(MAGIC_V41, "v41");
}

#[test]
fn v40_review_apply_and_restore() {
    monolithic_round_trip(MAGIC_V40, "v40");
}

#[test]
fn profile_edits_preview_apply_and_restore_the_exact_original_shard() {
    let (_temp, options) = fixture();
    let mut state = editable(options.clone());
    let ws = state.library.as_ref().unwrap().workspace.clone();
    let shard = shard_index_for_app(87);
    let path = ws.store.v42().unwrap().shard_path(shard);
    let original = fs::read(&path).unwrap();
    state
        .mutate_active_profile(&EN, |patches, app| {
            let mut draft = MetadataDraft::from_detail(app);
            draft.name = "Edited".into();
            draft.publisher = "Custom".into();
            draft
                .localized_names
                .insert("schinese".into(), "新名称".into());
            draft.steam_release_date = "-10".into();
            apply_metadata_draft(&EN, patches, app, &draft)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(pending_apply(&state).pending_count(), 1);
    state
        .mutate_active_profile(&EN, |patches, app| {
            let mut entry = smf_core::LaunchEntry {
                id: "0".into(),
                executable: "start.sh".into(),
                ..Default::default()
            };
            entry.extra_fields.set("future", VdfValue::Uint64(123));
            save_launch_entries(patches, app, vec![entry]);
            Ok(())
        })
        .unwrap();
    state
        .mutate_active_profile(&EN, |patches, app| {
            edit_raw_field(
                &EN,
                patches,
                app.appid,
                "appinfo/common/rating",
                Some((RawValueType::Float32, "3.5")),
            )
        })
        .unwrap();
    let detail = state.selected_detail.as_ref().unwrap();
    assert_eq!(detail.effective_metadata.name.as_deref(), Some("Edited"));
    assert_eq!(
        detail.effective_metadata.localized_names["schinese"],
        "新名称"
    );
    assert!(
        detail
            .pending_changes
            .iter()
            .any(|change| change.path == ["appinfo", "common", "name_localized"])
    );
    assert_eq!(
        state
            .filtered_entries()
            .find(|app| app.appid == 87)
            .unwrap()
            .patch_state,
        PatchState::Enabled
    );
    assert_eq!(
        detail.effective_metadata.launch_entries[0].executable,
        "start.sh"
    );
    assert_eq!(
        detail
            .effective_vdf
            .get_path(&["appinfo", "common", "rating"]),
        Some(&VdfValue::Float32(3.5))
    );
    assert_eq!(detail.metadata.name.as_deref(), Some("zulu"));
    assert_eq!(
        detail
            .raw_vdf
            .get_path(&["appinfo", "config", "launch", "0", "executable"])
            .and_then(VdfValue::as_str),
        Some("original.sh")
    );
    let saved = ws.profiles.load_active_profile().unwrap();
    assert_eq!(saved, *state.library.as_ref().unwrap().profiles.patches);
    let plan = ws.plan_apply(&saved).unwrap();
    assert_eq!(plan.total_changed_apps(), 1);
    assert_eq!(pending_apply(&state), &PendingApplyState::from_plan(&plan));
    assert_eq!(plan.total_changed_shards(), 1);
    assert_eq!(apply_summary(&plan, &EN), "1 app across 1 shard");
    assert_eq!(plan.shards[&shard].apps[0].changes, detail.pending_changes);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(ws.list_backups().unwrap().is_empty());
    // Only this synthetic cache is touched, even when the host is running Steam.
    let apply_options = smf_core::ApplyOptions {
        force_while_steam_running: true,
        compact_strings: true,
        ..Default::default()
    };
    let report = apply_reviewed(&EN, &ws, &saved, &plan, &apply_options).unwrap();
    assert_eq!(report.applied_apps, [87]);
    assert_eq!(report.touched_shards, [shard]);
    assert_eq!(
        changed_files(&report, &EN),
        "Changed shards  ·  appinfo_02.vdf"
    );
    assert_ne!(fs::read(&path).unwrap(), original);
    let applied = ws.load_app_detail(87, &saved).unwrap().unwrap();
    assert_eq!(applied.metadata, detail.effective_metadata);
    assert!(applied.pending_changes.is_empty());
    assert_eq!(ws.plan_apply(&saved).unwrap().unchanged_apps, [87]);
    assert_applied_after_reload(&options);
    let backups = ws.list_backups().unwrap();
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].affected_apps, [87]);
    assert_eq!(backup_summary(&backups[0], &EN), "1 shard");
    assert_eq!(report.backup_id.as_ref(), Some(&backups[0].id));
    let restored = ws.restore_backup(&backups[0].id, true).unwrap();
    assert_eq!(restored.restored_shards, [shard]);
    assert_eq!(
        restored_files(&restored, &EN),
        "Restored shards  ·  appinfo_02.vdf"
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(ws.plan_apply(&saved).unwrap(), plan);
}

#[test]
fn badge_counts_filters_and_preview_follow_each_commit() {
    let (_temp, options) = fixture();
    let mut state = editable(options);
    let check = |state: &GuiState, count, enabled, badge| {
        let profiles = &state.library.as_ref().unwrap().profiles;
        let summary = profiles.summaries.iter().find(|s| s.active).unwrap();
        assert_eq!(
            (summary.app_count, summary.enabled_app_count),
            (count, enabled)
        );
        assert_eq!(
            state
                .filtered_entries()
                .find(|app| app.appid == 87)
                .unwrap()
                .patch_state,
            badge
        );
    };
    check(&state, 0, 0, PatchState::None);
    state
        .mutate_active_profile(&EN, |patches, app| {
            edit_raw_field(
                &EN,
                patches,
                app.appid,
                "appinfo/common/name",
                Some((RawValueType::String, "Test")),
            )
        })
        .unwrap();
    check(&state, 1, 1, PatchState::Enabled);
    assert_eq!(pending_apply(&state).pending_count(), 1);
    state.toggle_modified_only();
    assert_eq!(ids(&state), [87]);
    state
        .mutate_active_profile(&EN, |patches, app| {
            toggle_app_patch_enabled(patches, app.appid);
            Ok(())
        })
        .unwrap();
    check(&state, 1, 0, PatchState::Disabled);
    assert_eq!(pending_apply(&state), &PendingApplyState::default());
    assert!(
        state
            .selected_detail
            .as_ref()
            .unwrap()
            .pending_changes
            .is_empty()
    );
    state
        .mutate_active_profile(&EN, |patches, app| {
            drop_app_patch(patches, app.appid);
            Ok(())
        })
        .unwrap();
    assert!(state.selected_detail.is_none());
    assert!(ids(&state).is_empty());
    state.toggle_modified_only();
    check(&state, 0, 0, PatchState::None);
}

#[test]
fn failed_validation_preview_or_save_leaves_profile_and_view_untouched() {
    let (_temp, options) = fixture();
    let mut state = editable(options);
    let ws = state.library.as_ref().unwrap().workspace.clone();
    let path = ws.profiles.profile_path("default").unwrap();
    let before = fs::read(&path).unwrap();
    let patches = state.library.as_ref().unwrap().profiles.patches.clone();
    for (key, value) in [
        ("appinfo/common/name/nested", PatchValue::Int32(5)),
        ("appinfo/common/invalid", PatchValue::Float32(f32::NAN)),
    ] {
        let error = state.mutate_active_profile(&EN, |updated, app| {
            updated.set_field(app.appid, key.split('/'), value);
            Ok(())
        });
        assert!(error.is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(Arc::ptr_eq(
            &patches,
            &state.library.as_ref().unwrap().profiles.patches
        ));
        let app = state.selected_detail.as_ref().unwrap();
        assert_eq!(app.effective_vdf, app.raw_vdf);
        assert!(app.pending_changes.is_empty() && app.patch.is_none());
    }
}

#[test]
fn stale_review_and_concurrent_profile_changes_are_rejected() {
    let (_temp, options) = fixture();
    let mut state = editable(options);
    let ws = state.library.as_ref().unwrap().workspace.clone();
    state
        .mutate_active_profile(&EN, |patches, app| {
            edit_raw_field(
                &EN,
                patches,
                app.appid,
                "appinfo/common/name",
                Some((RawValueType::String, "Test")),
            )
        })
        .unwrap();
    let saved = ws.profiles.load_active_profile().unwrap();
    let plan = ws.plan_apply(&saved).unwrap();
    let options = smf_core::ApplyOptions {
        force_while_steam_running: true,
        ..Default::default()
    };
    write_app(&ws.installation.root, 87, "Steam update", "Game");
    let path = ws.store.v42().unwrap().shard_path(shard_index_for_app(87));
    let updated = fs::read(&path).unwrap();
    assert!(apply_reviewed(&EN, &ws, &saved, &plan, &options).is_err());
    let refreshed = ws.plan_apply(&saved).unwrap();
    ws.profiles
        .save_profile("default", &PatchSet::default())
        .unwrap();
    assert!(apply_reviewed(&EN, &ws, &saved, &refreshed, &options).is_err());
    assert!(
        state
            .mutate_active_profile(&EN, |patches, app| {
                toggle_app_patch_enabled(patches, app.appid);
                Ok(())
            })
            .is_err()
    );
    assert_eq!(
        ws.profiles.load_active_profile().unwrap(),
        PatchSet::default()
    );
    assert_eq!(fs::read(path).unwrap(), updated);
    assert!(ws.list_backups().unwrap().is_empty());
}

#[test]
fn settings_without_steam_round_trip_through_config_and_workspace() {
    use crate::{loader::save_settings, theme::ThemePalette};
    use smf_core::{AppConfigState, ThemePreset, UiLanguage};

    let temp = tempdir().unwrap();
    let config = temp.path().join("isolated");
    let root = temp.path().join("fixture-steam");
    let options = Options::try_parse_from([
        "smf-gui",
        "--config-dir",
        config.to_str().unwrap(),
        "--backups",
        temp.path().join("backups").to_str().unwrap(),
    ])
    .unwrap();
    assert!(!config.join("state.json").exists());
    let mut draft = options.load_settings().unwrap();
    assert_eq!(draft, AppConfigState::default());
    assert!(matches!(
        options.clone().load(None, &mut vec![]),
        Err(smf_core::CoreError::SteamNotFound)
    ));

    // Simulate an independent profile switch while this dialog is open.
    let store = options.profile_store().unwrap();
    store.create_profile("other", Some("Other")).unwrap();
    store.set_active_profile("other").unwrap();
    write_app(&root, 901, "Fixture", "Game");
    draft.steam_root_override = Some(root.clone());
    draft.ui_language = UiLanguage::ZhCn;
    draft.preferred_languages = draft.ui_language.default_steam_languages();
    draft.theme.preset = ThemePreset::Custom;
    draft.theme.custom.accent = Some("#e08933".into());
    draft.theme.custom.content = Some("#142633".into());
    draft.shortcuts.open_settings = "Ctrl+K".into();
    draft.shortcuts.next_app = "Shift+Alt+Down".into();
    let saved = save_settings(&store, draft).unwrap();
    assert_eq!(saved.active_profile, "other");
    assert_eq!(saved.shortcuts.open_settings, "ctrl-k");
    assert_eq!(saved.shortcuts.next_app, "alt-shift-down");
    assert_eq!(options.load_settings().unwrap(), saved);

    let snapshot = options.load(None, &mut Vec::new()).unwrap();
    let workspace = snapshot.workspace;
    assert_eq!(workspace.profiles.load_state().unwrap(), saved);
    assert_eq!(workspace.preferred_languages, ["schinese", "english"]);
    assert_eq!(workspace.installation.root, root);
    assert_eq!(snapshot.profiles.active_profile_id, "other");
    assert_eq!(snapshot.catalog.entries()[0].appid, 901);
    assert_eq!(
        ThemePalette::from_settings(&saved.theme).accent,
        gpui_kit::rgb(0xe08933).into()
    );
    assert!(
        workspace
            .load_app_detail(901, &snapshot.profiles.patches)
            .unwrap()
            .is_some()
    );
}

#[test]
fn invalid_settings_leave_the_persisted_bytes_unchanged() {
    use crate::loader::save_settings;
    let (_temp, options) = fixture();
    let store = options.profile_store().unwrap();
    let path = store.config_root().join("state.json");
    let original = fs::read(&path).unwrap();
    let state = options.load_settings().unwrap();
    for invalid in [
        (|s: &mut smf_core::AppConfigState| s.theme.custom.card = Some("#123".into()))
            as fn(&mut smf_core::AppConfigState),
        |s| s.shortcuts.open_settings = "Ctrl+Shift+A".into(),
        |s| s.shortcuts.reload = "ctrl+ctrl+f".into(),
        |s| s.preferred_languages.push(" ".into()),
    ] {
        let mut draft = state.clone();
        draft.ui_language = smf_core::UiLanguage::ZhCn;
        invalid(&mut draft);
        assert!(save_settings(&store, draft).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(options.load_settings().unwrap(), state);
    }
}
