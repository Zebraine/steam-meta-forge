use std::{fs, path::Path};

use clap::Parser;
use sha1::{Digest, Sha1};
use smf_core::{PatchState, PatchValue, ProfileStore, resolve_steam_installation};
use smf_vdf::{
    KeyEncoding, MAGIC_V42, VdfMap, VdfValue, encode_binary, shard_filename, shard_index_for_app,
};
use tempfile::{TempDir, tempdir};

use super::*;
use crate::{
    format::{install_status, metadata_fields},
    loader::{Options, load_profiles},
};

// Minimal one-entry v42 shards exercise the real core readers, including both checksums.
fn write_app(root: &Path, id: u32, name: &str, kind: &str) {
    let dir = root.join("appcache/appinfo");
    fs::create_dir_all(&dir).unwrap();
    let mut map = VdfMap::new();
    for (key, text) in [("name", name), ("type", kind)] {
        map.set_path(&["appinfo", "common", key], VdfValue::String(text.into()))
            .unwrap();
    }
    let mut keys = Vec::new();
    let data = encode_binary(&map, KeyEncoding::StringTable, &mut keys).unwrap();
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
        root.join("steamapps/libraryfolders.vdf"),
        r#""libraryfolders" { "0" { "path" "Games" "apps" { "87" "1610612736" } } }"#,
    )
    .unwrap();
    fs::create_dir_all(root.join("appcache/librarycache")).unwrap();
    fs::write(root.join("appcache/librarycache/87_icon.jpg"), []).unwrap();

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
    state.start_loading("Loading");
    assert!(state.loading);
    let library = options
        .load(None, &mut state.discovered_installations)
        .unwrap();
    state.set_library(library);
    assert!(!state.loading);
    assert!(state.status_message.is_none());
    state
}

fn ids(state: &GuiState) -> Vec<u32> {
    state.filtered_entries().map(|e| e.appid).collect()
}

#[test]
fn loading_selects_installed_and_resolves_local_assets() {
    let (_temp, options) = fixture();
    let state = loaded(options.clone());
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
    assert_eq!(install_status(&app), "Installed (1.50 GiB)");
    let game = library
        .workspace
        .load_app_detail(286, &library.profiles.patches)
        .unwrap()
        .unwrap();
    assert_eq!(install_status(&game), "Not Installed");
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
    let original = fs::read(ws.store.shard_path(2)).unwrap();
    state.selected_detail = ws.load_app_detail(87, &library.profiles.patches).unwrap();
    state.select_tab(DetailTab::Metadata);
    state.set_profiles(load_profiles(&ws.profiles, Some("preview".into())).unwrap());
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
    let comparison = metadata_fields(&detail.metadata, &detail.effective_metadata);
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
    assert!(load_profiles(&ws.profiles, Some("missing".into())).is_err());
    assert_eq!(ws.profiles.active_profile_id().unwrap(), "preview");
    state.set_profiles(load_profiles(&ws.profiles, Some("default".into())).unwrap());
    assert!(ids(&state).is_empty());
    assert_eq!(state.selected_appid, None);
    assert_eq!(fs::read(ws.store.shard_path(2)).unwrap(), original);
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
    state.start_loading("Reloading");
    options.appinfo = None;
    let error = options.load(None, &mut Vec::new()).err().unwrap();
    state.load_failed(error.to_string());
    assert!(!state.loading);
    assert!(state.error_message.as_ref().unwrap().contains("Steam"));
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
