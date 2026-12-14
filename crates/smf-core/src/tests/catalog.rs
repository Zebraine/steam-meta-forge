use std::fs;

use smf_vdf::Shard;
use tempfile::{TempDir, tempdir};

use super::{NAME, fixture, text};
use crate::{
    AppCatalog, CatalogFilter, CatalogSort, PatchSet, PatchState, PatchValue, SteamInstallation,
    SteamLibraryIndex, V42Store, resolve_steam_installation,
};

pub(super) fn installation() -> (TempDir, SteamInstallation) {
    let temp = tempdir().unwrap();
    let root = temp.path().join("Steam");
    let dir = root.join("appcache/appinfo");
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
        "hash/fr.jpg",
        "hash/en.jpg",
        "iconhash.jpg",
        "replacement.png",
    ] {
        fs::write(images.join(path), []).unwrap();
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
        Some(install.librarycache_dir.join("286/iconhash.jpg"))
    );
    assert_eq!(row.size_on_disk, Some(5678901234));
    assert_eq!(row.patch_state, PatchState::Enabled);
    assert_eq!(row.patch_op_count, 2);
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
        catalog
            .filter(&filter)
            .iter()
            .map(|e| e.appid)
            .collect::<Vec<_>>()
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
