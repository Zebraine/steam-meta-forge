use std::fs;

use smf_vdf::{Shard, VdfMap, VdfValue, shard_index_for_app};
use tempfile::{TempDir, tempdir};

use super::{NAME, fixture, text};
use crate::{
    AppCatalog, AppDlcInfo, CatalogFilter, CatalogSort, PatchSet, PatchState, PatchValue,
    SteamInstallation, SteamLibraryIndex, V42Store, resolve_steam_installation,
};

pub(super) fn installation() -> (TempDir, SteamInstallation) {
    let temp = tempdir().unwrap();
    let root = temp.path().join("Steam");
    let dir = root.join("appcache").join("appinfo");
    fs::create_dir_all(&dir).unwrap();
    let store = V42Store::open(dir).unwrap();
    for (index, ids) in [(0, &[286, 299][..]), (2, &[87][..]), (3, &[142][..])] {
        let mut shard = Shard::from_bytes(&fixture(index, ids)).unwrap();
        for &id in ids {
            let mut map = shard.parse_app(id).unwrap().unwrap();
            let (name, kind) = match id {
                87 => ("Zulu", Some("Game")),
                142 => ("Delta", Some("Tool")),
                286 => ("Original", Some("Game")),
                299 => ("beta", None),
                _ => unreachable!(),
            };
            map.set_path(NAME, text(name)).unwrap();
            if let Some(kind) = kind {
                map.set_path(&["appinfo", "common", "type"], text(kind))
                    .unwrap();
            }
            if id == 286 {
                let common = map
                    .get_path_mut(&["appinfo", "common"])
                    .unwrap()
                    .as_map_mut()
                    .unwrap();
                for (key, value) in [
                    ("sort_as", "Alternate"),
                    ("publisher", "Press"),
                    ("oslist", "linux,windows"),
                    ("icon", "iconhash"),
                    ("ReleaseState", "released"),
                ] {
                    common.set(key, text(value));
                }
                for (lang, localized, header) in [
                    ("english", "English name", "hash/en.jpg"),
                    ("french", "Alpha", "hash/fr.jpg"),
                ] {
                    common
                        .set_path(&["name_localized", lang], text(localized))
                        .unwrap();
                    common
                        .set_path(
                            &["library_assets_full", "library_header", "image", lang],
                            text(header),
                        )
                        .unwrap();
                }
                map.set_path(&["appinfo", "extended", "developer"], text("Über Studio"))
                    .unwrap();
            }
            shard.set_app_vdf(id, map).unwrap();
        }
        fs::write(store.shard_path(index), shard.to_bytes().unwrap()).unwrap();
    }
    let installation = resolve_steam_installation(Some(&root)).unwrap();
    let images = installation.librarycache_dir.join("286");
    fs::create_dir_all(images.join("hash")).unwrap();
    for path in [
        images.join("hash").join("fr.jpg"),
        images.join("hash").join("en.jpg"),
        images.join("iconhash.jpg"),
        images.join("replacement.png"),
    ] {
        fs::write(path, []).unwrap();
    }
    fs::create_dir(root.join("steamapps")).unwrap();
    fs::write(
        &installation.libraryfolders_vdf,
        r#"libraryfolders {
        0 { path "Primary" apps { 87 0 } }
        1 { path "Other Library" apps { 286 5678901234 } }
    }"#,
    )
    .unwrap();
    (temp, installation)
}

pub(super) fn patches() -> PatchSet {
    let mut set = PatchSet::default();
    set.set_field(286, NAME, PatchValue::String("Edited".into()));
    set.set_field(
        286,
        ["appinfo", "common", "icon"],
        PatchValue::String("replacement".into()),
    );
    set.remove_field(142, NAME);
    set.set_app_enabled(142, false);
    set
}

#[test]
fn catalog_joins_metadata_installation_and_patches_without_changing_raw_fields() {
    let (_temp, install) = installation();
    let store = V42Store::open(&install.appinfo_dir).unwrap();
    let library = SteamLibraryIndex::load_from_file(&install.libraryfolders_vdf).unwrap();
    let catalog = AppCatalog::load(
        &store,
        &patches(),
        Some(&library),
        Some(&install.librarycache_dir),
        &["missing", "french", "english"],
    )
    .unwrap();
    let rows = catalog.entries();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].display_name(), Some("Zulu"));
    assert!(rows[0].installed);
    assert_eq!(rows[0].size_on_disk, Some(0));
    assert_eq!(rows[1].patch_state, PatchState::Disabled);
    assert_eq!(rows[1].patch_op_count, 1);
    let row = &rows[2];
    assert_eq!((row.appid, row.shard), (286, Some(0)));
    assert_eq!(row.name.as_deref(), Some("Original"));
    assert_eq!(row.display_name(), Some("Alpha"));
    assert_eq!(row.oslist.as_deref(), Some("linux,windows"));
    assert_eq!(
        row.icon_path,
        Some(install.librarycache_dir.join("286").join("iconhash.jpg"))
    );
    assert_eq!(row.size_on_disk, Some(5678901234));
    assert_eq!(row.patch_state, PatchState::Enabled);
    assert_eq!(row.patch_op_count, 2);
    assert_eq!(
        serde_json::to_value(row).unwrap(),
        serde_json::json!({
            "appid": 286,
            "shard": 0,
            "name": "Original",
            "localized_name": "Alpha",
            "sort_as": "Alternate",
            "app_type": "Game",
            "parent_appid": null,
            "has_launch_entries": false,
            "launchable": false,
            "developer": "Über Studio",
            "publisher": "Press",
            "oslist": "linux,windows",
            "icon_path": row.icon_path,
            "installed": true,
            "size_on_disk": 5678901234_u64,
            "patch_state": "Enabled",
            "patch_op_count": 2,
        })
    );
    assert_eq!(catalog.distinct_app_types(), ["Game", "Tool"]);

    let bare = AppCatalog::load(&store, &PatchSet::default(), None, None, &[]).unwrap();
    assert_eq!(bare.entries()[2].display_name(), Some("Original"));
    assert!(
        bare.entries()
            .iter()
            .all(|e| !e.installed && e.icon_path.is_none() && e.patch_state == PatchState::None)
    );
}

#[test]
fn filters_match_each_search_field_and_compose_with_stable_sorts() {
    let (_temp, install) = installation();
    let store = V42Store::open(&install.appinfo_dir).unwrap();
    let library = SteamLibraryIndex::load_from_file(&install.libraryfolders_vdf).unwrap();
    let catalog = AppCatalog::load(&store, &patches(), Some(&library), None, &["french"]).unwrap();
    let ids = |filter: CatalogFilter| {
        let indexed = catalog
            .filter_indices(&filter)
            .into_iter()
            .map(|i| &catalog.entries()[i])
            .collect::<Vec<_>>();
        assert_eq!(indexed, catalog.filter(&filter));
        indexed.iter().map(|e| e.appid).collect::<Vec<_>>()
    };
    for q in ["86", "ORig", " alPhA ", "alternate", "ÜBER", "pReSS"] {
        assert_eq!(
            ids(CatalogFilter {
                query: Some(q.into()),
                ..Default::default()
            }),
            [286],
            "{q}"
        );
    }
    for q in [
        "86ori",
        "originalalpha",
        "studioPress",
        "original\0alpha",
        "\0",
    ] {
        assert!(
            ids(CatalogFilter {
                query: Some(q.into()),
                ..Default::default()
            })
            .is_empty(),
            "{q:?}"
        );
    }
    let mut filter = CatalogFilter {
        modified_only: true,
        ..Default::default()
    };
    assert_eq!(ids(filter.clone()), [142, 286]);
    filter.app_type = Some("TOOL".into());
    assert_eq!(ids(filter.clone()), [142]);
    filter.installed_only = true;
    assert!(ids(filter.clone()).is_empty());
    filter.app_type = Some("game".into());
    assert_eq!(ids(filter), [286]);
    assert_eq!(
        ids(CatalogFilter {
            installed_only: true,
            ..Default::default()
        }),
        [87, 286]
    );
    for (sort_by, expected) in [
        (CatalogSort::AppIdAsc, [87, 142, 286, 299]),
        (CatalogSort::NameAsc, [286, 299, 142, 87]),
        (CatalogSort::ModifiedFirst, [142, 286, 87, 299]),
        (CatalogSort::InstalledFirst, [87, 286, 142, 299]),
    ] {
        assert_eq!(
            ids(CatalogFilter {
                sort_by,
                ..Default::default()
            }),
            expected
        );
        assert_eq!(
            ids(CatalogFilter {
                sort_by,
                query: Some(" A ".into()),
                ..Default::default()
            }),
            expected
                .into_iter()
                .filter(|&id| id != 87)
                .collect::<Vec<_>>()
        );
    }
}

fn shard_zero_ids() -> impl Iterator<Item = u32> {
    (1..).filter(|&id| shard_index_for_app(id) == 0)
}

fn launch_catalog(apps: Vec<VdfMap>) -> AppCatalog {
    let temp = tempdir().unwrap();
    let store = V42Store::open(temp.path()).unwrap();
    let ids: Vec<_> = shard_zero_ids().take(apps.len()).collect();
    let mut shard = Shard::from_bytes(&fixture(0, &ids)).unwrap();
    for (id, app) in ids.into_iter().zip(apps) {
        shard.set_app_vdf(id, app).unwrap();
    }
    fs::write(store.shard_path(0), shard.to_bytes().unwrap()).unwrap();
    AppCatalog::load(&store, &PatchSet::default(), None, None, &["english"]).unwrap()
}

fn named_app(kind: &str) -> VdfMap {
    let mut app = VdfMap::new();
    app.set_path(NAME, text("Title")).unwrap();
    app.set_path(&["appinfo", "common", "type"], text(kind))
        .unwrap();
    app
}

#[test]
fn name_sort_preserves_appid_ties_and_places_missing_names_last() {
    let mut upper = named_app("Tool");
    upper.set_path(NAME, text("TITLE")).unwrap();
    let mut empty = named_app("Game");
    empty.set_path(NAME, text("")).unwrap();
    let catalog = launch_catalog(vec![VdfMap::new(), named_app("Game"), upper, empty]);
    let filter = CatalogFilter {
        sort_by: CatalogSort::NameAsc,
        query: Some("  ".into()),
        ..Default::default()
    };
    assert_eq!(catalog.filter_indices(&filter), [3, 1, 2, 0]);
}

#[test]
fn dlcs_merge_listed_and_inferred_children_and_resolve_cached_names() {
    let mut ids = shard_zero_ids();
    let [
        parent,
        localized,
        fallback,
        untyped,
        listed,
        overlap,
        unrelated,
    ] = std::array::from_fn(|_| ids.next().unwrap());
    let mut game = named_app("Game");
    game.set_path(
        &["appinfo", "extended", "listofdlc"],
        text(&format!("{listed}, {parent}, {overlap}, 87, {listed}")),
    )
    .unwrap();
    let child = |kind: &str, id, extended| {
        let mut app = if kind.is_empty() {
            VdfMap::new()
        } else {
            named_app(kind)
        };
        let path = if extended {
            ["appinfo", "extended", "dlcforappid"]
        } else {
            ["appinfo", "common", "parent"]
        };
        app.set_path(&path, VdfValue::Uint64(u64::from(id)))
            .unwrap();
        app
    };
    let mut dlc = child("dLc", parent, false);
    dlc.set_path(
        &["appinfo", "common", "name_localized", "english"],
        text("Local"),
    )
    .unwrap();
    let mut apps = vec![
        game,
        dlc,
        child("DLC", parent, true),
        child("", parent, true),
        child("Music", parent, false),
        child("DLC", parent, false),
        child("DLC", 99, false),
        child("", parent, false),
        child("Tool", parent, true),
    ];
    for kind in ["Demo", "Config", "Beta", "Music"] {
        apps.push(child(kind, parent, false));
    }
    let mut conflicting = child("", parent, false);
    conflicting
        .set_path(&["appinfo", "extended", "dlcforappid"], text("99"))
        .unwrap();
    apps.push(conflicting);
    // The temporary store is gone by the time the catalog is queried.
    let catalog = launch_catalog(apps);
    assert_eq!(catalog.entries()[1].parent_appid, Some(parent));
    assert_eq!(catalog.entries()[2].parent_appid, Some(parent));
    let dlcs = catalog.dlcs_for_app(parent);
    assert_eq!(
        dlcs.iter().map(|dlc| dlc.appid).collect::<Vec<_>>(),
        [87, localized, fallback, untyped, listed, overlap]
    );
    assert_eq!(
        dlcs[0],
        AppDlcInfo {
            appid: 87,
            name: None,
            localized_name: None
        }
    );
    assert_eq!(dlcs[1].name.as_deref(), Some("Title"));
    assert_eq!(dlcs[1].display_name(), Some("Local"));
    assert_eq!(dlcs[4].display_name(), Some("Title"));
    assert_eq!(catalog.dlc_info(87), None);
    assert_eq!(
        catalog.dlc_info(unrelated).unwrap().display_name(),
        Some("Title")
    );
    assert_eq!(
        catalog.dlcs_for_app(99),
        [catalog.dlc_info(unrelated).unwrap()]
    );
    assert!(catalog.dlcs_for_app(localized).is_empty());
}

#[test]
fn launchability_requires_a_display_name_and_a_supported_library_type() {
    let with_launch = |kind| {
        let mut app = named_app(kind);
        app.set_path(
            &["appinfo", "config", "launch", "0", "executable"],
            text("run"),
        )
        .unwrap();
        app
    };
    let mut unnamed = with_launch("Game");
    unnamed.remove_path(NAME);
    let mut localized = unnamed.clone();
    localized
        .set_path(
            &["appinfo", "common", "name_localized", "english"],
            text("Local"),
        )
        .unwrap();
    let mut blank = with_launch("Game");
    blank.set_path(NAME, text("  ")).unwrap();
    let mut untyped = with_launch("Game");
    untyped.remove_path(&["appinfo", "common", "type"]);
    let catalog = launch_catalog(vec![
        with_launch("Game"),
        with_launch("Tool"),
        with_launch("Demo"),
        with_launch("APPLICATION"),
        with_launch("bEtA"),
        with_launch("mod"),
        localized,
        with_launch("DLC"),
        with_launch("Config"),
        with_launch("Music"),
        unnamed,
        blank,
        untyped,
    ]);
    let entries = catalog.entries();
    assert!(entries.iter().all(|e| e.has_launch_entries));
    assert_eq!(catalog.filter(&CatalogFilter::default()).len(), 13);
    let visible = catalog.filter(&CatalogFilter {
        launchable_only: true,
        ..Default::default()
    });
    assert_eq!(visible, entries[..7].iter().collect::<Vec<_>>());
    assert_eq!(catalog.launchable_count(), 7);
    assert_eq!(catalog.hidden_count(), 6);
    assert_eq!(
        catalog.distinct_app_types_for(true),
        ["APPLICATION", "Demo", "Game", "Tool", "bEtA", "mod"]
    );
    assert_eq!(
        catalog.distinct_app_types_for(false),
        catalog.distinct_app_types()
    );
    assert!(catalog.distinct_app_types().contains(&"DLC".to_owned()));
}

#[test]
fn launch_entries_require_a_child_map_with_a_nonblank_string_executable() {
    let mut launch = VdfMap::new();
    launch.set("0", text("not a map"));
    launch.set_path(&["1", "arguments"], text("play")).unwrap();
    launch.set_path(&["2", "executable"], text(" \t ")).unwrap();
    launch
        .set_path(&["3", "executable"], VdfValue::Int32(1))
        .unwrap();
    let mut apps = vec![named_app("Tool")];
    let invalid = launch.clone();
    launch.set_path(&["4", "executable"], text("run")).unwrap();
    for value in [
        text("not a map"),
        VdfValue::Map(VdfMap::new()),
        VdfValue::Map(invalid),
        VdfValue::Map(launch),
    ] {
        let mut app = named_app("Game");
        app.set_path(&["appinfo", "config", "launch"], value)
            .unwrap();
        apps.push(app);
    }
    let catalog = launch_catalog(apps);
    for (entry, expected) in catalog
        .entries()
        .iter()
        .zip([false, false, false, false, true])
    {
        assert_eq!(entry.has_launch_entries, expected);
        assert_eq!(entry.launchable, expected);
    }
}

#[test]
fn refresh_handles_gaps_toggles_and_removed_patches_with_no_files() {
    let (_temp, install) = installation();
    let store = V42Store::open(&install.appinfo_dir).unwrap();
    let mut catalog = AppCatalog::load(&store, &patches(), None, None, &[]).unwrap();
    fs::remove_dir_all(install.appinfo_dir).unwrap();
    let mut next = patches();
    next.set_app_enabled(142, true);
    next.remove_app(286);
    for appid in [1, 100, 288, 299, 300] {
        next.set_app_enabled(appid, false);
    }
    catalog.refresh_patch_states(&next);
    assert_eq!(
        catalog
            .entries()
            .iter()
            .map(|e| (e.patch_state, e.patch_op_count))
            .collect::<Vec<_>>(),
        [
            (PatchState::None, 0),
            (PatchState::Enabled, 1),
            (PatchState::None, 0),
            (PatchState::Disabled, 0),
        ]
    );
}
