use std::{fs, thread};

use tempfile::tempdir;

use super::NAME;
use crate::{AppConfigState, CoreError, PatchSet, PatchValue, ProfileStore, validate_profile_id};

fn sample() -> PatchSet {
    let mut patches = PatchSet::new("Old");
    patches.set_field(286, NAME, PatchValue::String("New".into()));
    patches.set_app_enabled(299, false);
    patches
}

#[test]
fn initializes_empty_store_and_preserves_preferences_across_reopen() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("cfg");
    let store = ProfileStore::open(&root).unwrap();
    assert_eq!(store.config_root(), root);
    let mut state = store.ensure_initialized().unwrap();
    assert_eq!(state, AppConfigState::default());
    assert!(root.join("state.json").is_file());
    assert!(root.join("profiles").join("default.json").is_file());
    assert_eq!(store.load_active_profile().unwrap(), PatchSet::default());
    state.preferred_languages = vec!["schinese".into(), "english".into()];
    state.steam_root_override = Some(temp.path().join("Steam"));
    store.save_state(&state).unwrap();
    let reopened = ProfileStore::open(root).unwrap();
    assert_eq!(reopened.ensure_initialized().unwrap(), state);
    state.schema_version += 1;
    assert!(matches!(
        store.save_state(&state),
        Err(CoreError::UnsupportedConfigSchema { .. })
    ));
    assert_eq!(store.load_state().unwrap().schema_version, 1);
}

#[test]
fn migrates_valid_legacy_patches_only_once_without_altering_the_source() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    let src = temp.path().join("patches.json");
    fs::write(&src, "{bad json").unwrap();
    assert!(store.ensure_initialized().is_err());
    assert!(!temp.path().join("state.json").exists());
    assert!(!store.profile_path("default").unwrap().exists());
    let old = sample();
    old.save_to_file(&src).unwrap();
    let before = fs::read(&src).unwrap();
    store.ensure_initialized().unwrap();
    assert_eq!(store.load_active_profile().unwrap(), old);
    assert_eq!(fs::read(&src).unwrap(), before);
    store
        .save_profile("default", &PatchSet::new("Edited"))
        .unwrap();
    store.ensure_initialized().unwrap();
    assert_eq!(store.load_active_profile().unwrap().name, "Edited");
}

#[test]
fn profile_lifecycle_keeps_the_active_selection_explicit() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    let mut state = store.ensure_initialized().unwrap();
    assert!(
        matches!(store.delete_profile("default"),Err(CoreError::CannotDeleteProfile(s)) if s.contains("last"))
    );
    assert!(matches!(
        store.set_active_profile("absent"),
        Err(CoreError::ProfileNotFound(_))
    ));
    state.preferred_languages = vec!["french".into()];
    store.save_state(&state).unwrap();

    let created = store.create_profile("custom", Some("My profile")).unwrap();
    assert_eq!(created.name, "My profile");
    assert!(matches!(
        store.create_profile("custom", None),
        Err(CoreError::ProfileAlreadyExists(_))
    ));
    let original = sample();
    store.save_profile("custom", &original).unwrap();
    let copy = store.clone_profile("custom", "copy", Some("Copy")).unwrap();
    assert_eq!(copy.apps, original.apps);
    assert_eq!(copy.name, "Copy");
    store.set_active_profile("copy").unwrap();
    assert!(
        matches!(store.delete_profile("copy"),Err(CoreError::CannotDeleteProfile(s)) if s.contains("switch"))
    );
    assert!(matches!(
        store.rename_profile("copy", "custom", None),
        Err(CoreError::ProfileAlreadyExists(_))
    ));
    assert_eq!(store.load_active_profile().unwrap(), copy);
    store
        .rename_profile("copy", "renamed", Some("New"))
        .unwrap();
    state.active_profile = "renamed".into();
    assert_eq!(store.load_state().unwrap(), state);
    assert!(!store.profile_path("copy").unwrap().exists());
    assert_eq!(store.load_active_profile().unwrap().name, "New");
    assert_eq!(store.load_profile("custom").unwrap(), original);
    let summaries = store.list_profiles().unwrap();
    assert_eq!(
        summaries.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["custom", "default", "renamed"]
    );
    assert_eq!(summaries.iter().filter(|p| p.active).count(), 1);
    let active = &summaries[2];
    assert!(active.active);
    assert_eq!(active.app_count, 2);
    assert_eq!(active.enabled_app_count, 1);
    assert_eq!(active.path, store.profiles_dir().join("renamed.json"));
    store
        .rename_profile("custom", "custom", Some("Updated"))
        .unwrap();
    assert_eq!(store.load_profile("custom").unwrap().name, "Updated");
    store.set_active_profile("default").unwrap();
    store.delete_profile("renamed").unwrap();
    assert!(matches!(
        store.load_profile("renamed"),
        Err(CoreError::ProfileNotFound(_))
    ));
}

#[test]
fn export_and_import_validate_before_overwriting() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    store.ensure_initialized().unwrap();
    let source = sample();
    store.save_profile("another", &source).unwrap();
    let export = temp.path().join("out").join("export.json");
    store.export_profile("another", &export).unwrap();
    assert_eq!(PatchSet::load_from_file(&export).unwrap(), source);
    assert_eq!(store.import_profile(&export, "new", false).unwrap(), source);
    assert!(matches!(
        store.import_profile(&export, "default", false),
        Err(CoreError::ProfileAlreadyExists(_))
    ));
    assert_eq!(store.load_active_profile().unwrap(), PatchSet::default());
    store.import_profile(&export, "default", true).unwrap();
    fs::write(&export, r#"{"schema_version":2}"#).unwrap();
    assert!(matches!(
        store.import_profile(&export, "default", true),
        Err(CoreError::UnsupportedPatchSchema { .. })
    ));
    assert_eq!(store.load_active_profile().unwrap(), source);
}

#[test]
fn invalid_ids_never_reach_path_construction_or_state() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    store.ensure_initialized().unwrap();
    for id in [
        "",
        "_a",
        "-a",
        "a/b",
        "a\\b",
        ".",
        "..",
        "../escape",
        "x.json",
        "a b",
        "a\0b",
        "配置",
        &"a".repeat(65),
    ] {
        assert!(
            matches!(store.profile_path(id), Err(CoreError::InvalidProfileId(_))),
            "{id:?}"
        );
        assert!(matches!(
            store.create_profile(id, None),
            Err(CoreError::InvalidProfileId(_))
        ));
    }
    for id in ["A", "1-x_Y", &"z".repeat(64)] {
        validate_profile_id(id).unwrap();
    }
    fs::write(
        temp.path().join("state.json"),
        r#"{"active_profile":"../escape"}"#,
    )
    .unwrap();
    assert!(matches!(
        store.ensure_initialized(),
        Err(CoreError::InvalidProfileId(_))
    ));
}

#[test]
fn alternate_spelling_cannot_bypass_active_profile_protection() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    store.ensure_initialized().unwrap();
    store.create_profile("spare", None).unwrap();
    assert!(matches!(
        store.delete_profile("DEFAULT"),
        Err(CoreError::ProfileNotFound(_))
    ));
    assert!(matches!(
        store.rename_profile("Default", "new", None),
        Err(CoreError::ProfileNotFound(_))
    ));
    assert_eq!(store.active_profile_id().unwrap(), "default");
    assert_eq!(store.load_active_profile().unwrap(), PatchSet::default());
}

#[test]
fn concurrent_creates_do_not_replace_an_existing_profile() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    let results = thread::scope(|scope| {
        let handles = ["A", "B"].map(|name| {
            let store = &store;
            scope.spawn(move || store.create_profile("same", Some(name)))
        });
        handles.map(|h| h.join().unwrap())
    });
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(CoreError::ProfileAlreadyExists(_))))
            .count(),
        1
    );
    let created = results.into_iter().find_map(Result::ok).unwrap();
    assert_eq!(store.ensure_initialized().unwrap().active_profile, "same");
    assert_eq!(store.load_active_profile().unwrap(), created);
}
