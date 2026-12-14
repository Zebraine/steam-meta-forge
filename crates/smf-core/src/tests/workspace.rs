use std::{fs, path::PathBuf};

use smf_vdf::shard_index_for_app;

use super::{
    NAME,
    catalog::{installation, patches},
    text,
};
use crate::{ApplyOptions, CoreError, PatchSet, PatchState, ProfileStore, SmfWorkspace};

#[test]
fn workspace_projects_localized_catalog_and_preview_from_same_profile() {
    let (temp, install) = installation();
    let config = temp.path().join("cfg");
    let profiles = ProfileStore::open(&config).unwrap();
    let mut state = profiles.ensure_initialized().unwrap();
    state.preferred_languages = vec!["french".into(), "english".into()];
    profiles.save_state(&state).unwrap();
    profiles.save_profile("custom", &patches()).unwrap();
    profiles.set_active_profile("custom").unwrap();

    let ws = SmfWorkspace::open(install, config, temp.path().join("backup")).unwrap();
    let set = ws.profiles.load_active_profile().unwrap();
    let catalog = ws.load_catalog(&set).unwrap();
    assert_eq!(catalog.entries()[2].display_name(), Some("Alpha"));
    assert_eq!(catalog.entries()[2].patch_state, PatchState::Enabled);
    let before = fs::read(ws.store.v42().unwrap().shard_path(0)).unwrap();
    let detail = ws.load_app_detail(286, &set).unwrap().unwrap();
    assert_eq!((detail.appid, detail.shard), (286, Some(0)));
    assert_eq!(detail.version, crate::AppInfoVersion::V42);
    assert_eq!(detail.metadata.name.as_deref(), Some("Original"));
    assert_eq!(detail.metadata.localized_names["french"], "Alpha");
    assert_eq!(detail.metadata.release_state.as_deref(), Some("released"));
    assert_eq!(detail.effective_metadata.name.as_deref(), Some("Edited"));
    assert_eq!(detail.patch.as_ref(), set.apps.get(&286));
    assert_eq!(detail.raw_vdf.get_path(NAME), Some(&text("Original")));
    assert_eq!(detail.effective_vdf.get_path(NAME), Some(&text("Edited")));
    let assets = ws.installation.librarycache_dir.join("286");
    assert_eq!(
        detail.artwork.header,
        Some(assets.join("hash").join("fr.jpg"))
    );
    assert_eq!(detail.artwork.icon, Some(assets.join("replacement.png")));
    assert!(detail.installed);
    assert_eq!(detail.install_folder, Some(PathBuf::from("Other Library")));
    assert_eq!(detail.size_on_disk, Some(5678901234));
    assert_eq!(detail.pending_changes.len(), 2);
    let plan = ws.plan_apply(&set).unwrap();
    assert_eq!(plan.total_changed_apps(), 1);
    assert_eq!(plan.shards[&0].apps[0].changes, detail.pending_changes);
    assert_eq!(
        fs::read(ws.store.v42().unwrap().shard_path(0)).unwrap(),
        before
    );
    assert!(ws.list_backups().unwrap().is_empty());

    let disabled = ws.load_app_detail(142, &set).unwrap().unwrap();
    assert!(!disabled.patch.unwrap().enabled);
    assert!(!disabled.installed);
    assert_eq!(disabled.install_folder, None);
    assert_eq!(disabled.metadata, disabled.effective_metadata);
    assert_eq!(disabled.raw_vdf, disabled.effective_vdf);
    assert!(disabled.pending_changes.is_empty());
    assert!(
        ws.load_app_detail(87, &set)
            .unwrap()
            .unwrap()
            .patch
            .is_none()
    );
}

#[test]
fn missing_apps_and_shards_return_none_but_corrupt_data_is_reported() {
    let (temp, install) = installation();
    fs::remove_file(&install.libraryfolders_vdf).unwrap();
    let ws = SmfWorkspace::open(
        install,
        temp.path().join("cfg"),
        temp.path().join("backups"),
    )
    .unwrap();
    let patches = PatchSet::default();
    assert!(ws.library.folders.is_empty());
    for index in [0, 1] {
        let missing = (300..)
            .find(|&id| shard_index_for_app(id) == index)
            .unwrap();
        assert!(ws.load_app_detail(missing, &patches).unwrap().is_none());
    }
    let config = ws.installation.root.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("loginusers.vdf"), "broken").unwrap();
    assert!(matches!(
        ws.load_catalog(&patches),
        Err(CoreError::InvalidTextVdf(_))
    ));
    fs::write(ws.store.v42().unwrap().shard_path(0), []).unwrap();
    assert!(matches!(
        ws.load_app_detail(286, &patches),
        Err(CoreError::Vdf(_))
    ));
    assert!(matches!(ws.load_catalog(&patches), Err(CoreError::Vdf(_))));
    fs::write(&ws.installation.libraryfolders_vdf, "broken").unwrap();
    assert!(matches!(
        SmfWorkspace::open(ws.installation, ws.profiles.config_root(), ws.backups_dir),
        Err(CoreError::InvalidTextVdf(_))
    ));
}

#[test]
fn workspace_apply_and_restore_round_trip_and_reject_untrusted_ids() {
    let (temp, install) = installation();
    let ws = SmfWorkspace::open(
        install,
        temp.path().join("cfg"),
        temp.path().join("backups"),
    )
    .unwrap();
    let set = patches();
    let before = fs::read(ws.store.v42().unwrap().shard_path(0)).unwrap();
    let report = ws
        .apply_patches(
            &set,
            &ApplyOptions {
                force_while_steam_running: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(report.applied_apps, [286]);
    let id = report.backup_id.unwrap();
    assert_eq!(ws.list_backups().unwrap()[0].id, id);
    assert!(
        ws.load_app_detail(286, &set)
            .unwrap()
            .unwrap()
            .pending_changes
            .is_empty()
    );
    for bad in [
        "",
        "..",
        ".",
        "../backup",
        "/tmp",
        r"..\escape",
        r"C:\backup",
        "foo/bar",
        "x\0y",
    ] {
        assert!(matches!(
            ws.restore_backup(bad, true),
            Err(CoreError::InvalidBackupId(_))
        ));
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(ws.backups_dir.join(&id), ws.backups_dir.join("link")).unwrap();
        assert!(matches!(
            ws.restore_backup("link", true),
            Err(CoreError::InvalidBackupId(_))
        ));
    }
    assert_ne!(
        fs::read(ws.store.v42().unwrap().shard_path(0)).unwrap(),
        before
    );
    assert_eq!(ws.restore_backup(&id, true).unwrap().restored_shards, [0]);
    assert_eq!(
        fs::read(ws.store.v42().unwrap().shard_path(0)).unwrap(),
        before
    );
}
