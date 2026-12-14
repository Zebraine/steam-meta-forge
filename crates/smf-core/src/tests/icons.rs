use std::{fs, io::Cursor, path::Path, time::UNIX_EPOCH};

use image::{ImageFormat, Rgba, RgbaImage};
use tempfile::tempdir;

use super::{
    NAME,
    artwork::{image_bytes, options, workspace},
    monolithic,
};
use crate::{
    ArtworkFormat, ArtworkPatch,
    ArtworkSlot::{Hero, Icon},
    CoreError, ManagedArtworkStore, PatchSet, PatchState, PatchValue, ProfileStore, SmfWorkspace,
    restore_backup_to_store,
};

fn icon_patch(ws: &SmfWorkspace) -> ArtworkPatch {
    ws.profiles
        .artwork_store()
        .ingest_bytes_for_slot(Icon, &image_bytes(ImageFormat::Png))
        .unwrap()
}

#[test]
fn icon_ingestion_composites_transparency_and_preserves_existing_jpegs() {
    let temp = tempdir().unwrap();
    let store = ManagedArtworkStore::new(temp.path());
    for format in [ImageFormat::Png, ImageFormat::WebP] {
        for (a, expected) in [
            (0, [27, 40, 56]),
            (128, [127, 90, 106]),
            (255, [227, 140, 156]),
        ] {
            let source = RgbaImage::from_pixel(8, 8, Rgba([227, 140, 156, a]));
            let mut data = Cursor::new(Vec::new());
            source.write_to(&mut data, format).unwrap();
            let patch = store.ingest_bytes_for_slot(Icon, data.get_ref()).unwrap();
            let ArtworkPatch::Set {
                sha256,
                format: ArtworkFormat::Jpg,
                width: 8,
                height: 8,
            } = patch
            else {
                panic!()
            };
            let path = store.verify_asset(&sha256, ArtworkFormat::Jpg).unwrap();
            assert_eq!(path, temp.path().join(format!("artwork/{sha256}.jpg")));
            let bytes = fs::read(path).unwrap();
            assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Jpeg);
            let rgb = image::load_from_memory(&bytes).unwrap().into_rgb8();
            for (actual, expected) in rgb.get_pixel(0, 0).0.into_iter().zip(expected) {
                assert!(
                    actual.abs_diff(expected) <= 2,
                    "{format:?} alpha={a}: {actual} vs {expected}"
                );
            }
        }
    }
    for format in [ImageFormat::Jpeg, ImageFormat::Gif, ImageFormat::Bmp] {
        let bytes = image_bytes(format);
        let patch = store.ingest_bytes_for_slot(Icon, &bytes).unwrap();
        let ArtworkPatch::Set {
            sha256,
            format: ArtworkFormat::Jpg,
            ..
        } = patch
        else {
            panic!()
        };
        let result = store.verified_bytes(&sha256, ArtworkFormat::Jpg).unwrap();
        assert_eq!(image::guess_format(&result).unwrap(), ImageFormat::Jpeg);
        if format == ImageFormat::Jpeg {
            assert_eq!(bytes, result);
            assert!(
                store
                    .ingest_bytes_for_slot(Icon, &bytes[..bytes.len() - 2])
                    .is_err()
            );
        }
    }
}

#[test]
fn clear_or_non_jpeg_icon_patches_cannot_be_saved() {
    let (_temp, ws, _) = workspace();
    let store = &ws.profiles;
    assert!(
        matches!(store.clear_artwork("default", 286, Icon), Err(CoreError::InvalidArtwork(message)) if message.contains("revert"))
    );
    let png = store
        .artwork_store()
        .ingest_bytes(&image_bytes(ImageFormat::Png))
        .unwrap();
    let mut p = PatchSet::default();
    for patch in [ArtworkPatch::Clear, png] {
        p.set_artwork(286, Icon, patch);
        assert!(matches!(p.validate(), Err(CoreError::InvalidArtwork(_))));
        assert!(store.save_profile("default", &p).is_err());
    }
    assert!(store.load_active_profile().unwrap().apps.is_empty());
}

#[test]
fn icon_bundle_round_trips_the_managed_jpeg_without_the_source() {
    let (temp, ws, _) = workspace();
    let source = temp.path().join("outside.webp");
    fs::write(&source, image_bytes(ImageFormat::WebP)).unwrap();
    ws.profiles
        .set_artwork_from_file("default", 286, Icon, &source)
        .unwrap();
    fs::remove_file(source).unwrap();
    let p = ws.profiles.load_active_profile().unwrap();
    assert!(!serde_json::to_string(&p).unwrap().contains("outside"));
    assert_eq!(p.schema_version, 1);
    let zip = temp.path().join("icons.smf.zip");
    ws.profiles.export_profile("default", &zip).unwrap();
    let other = ProfileStore::open(temp.path().join("fresh")).unwrap();
    other.ensure_initialized().unwrap();
    assert_eq!(other.import_profile(&zip, "icons", false).unwrap(), p);
    let (hash, format) = p.referenced_artwork_assets().pop_first().unwrap();
    assert_eq!(format, ArtworkFormat::Jpg);
    other.artwork_store().verify_asset(&hash, format).unwrap();
}

#[test]
fn icon_requires_a_safe_effective_hash_even_when_the_app_or_shard_is_missing() {
    let (_temp, ws, _) = workspace();
    let patch = icon_patch(&ws);
    let check = |appid, hash: Option<&str>| {
        let mut p = PatchSet::default();
        p.set_artwork(appid, Icon, patch.clone());
        if let Some(hash) = hash {
            p.set_field(
                appid,
                ["appinfo", "common", "icon"],
                PatchValue::String(hash.into()),
            );
        }
        let message = format!("app {appid} has no Steam icon hash in appinfo");
        assert!(matches!(ws.plan_apply(&p), Err(CoreError::InvalidArtwork(s)) if s == message));
        assert!(
            matches!(ws.apply_patches(&p, &options()), Err(CoreError::InvalidArtwork(s)) if s == message)
        );
        p.set_app_enabled(appid, false);
        assert!(ws.plan_apply(&p).unwrap().is_empty());
    };
    check(87, None);
    check(999, None);
    for hash in ["", ".", "..", "a/b", "a\\b", "x:y", "x\0y"] {
        check(286, Some(hash));
    }
    assert!(ws.list_backups().unwrap().is_empty());
}

#[test]
fn icon_only_preview_apply_and_restore_work_without_accounts_or_vdf_writes() {
    for exists in [true, false] {
        let (_temp, ws, grid) = workspace();
        let live = ws.installation.librarycache_dir.join("286/iconhash.jpg");
        let original = b"original icon, including trailing bytes\0";
        if exists {
            fs::write(&live, original).unwrap();
        } else {
            fs::remove_dir_all(live.parent().unwrap()).unwrap();
        }
        let shard = ws.store.v42().unwrap().shard_path(0);
        let before = fs::read(&shard).unwrap();
        let mut p = PatchSet::default();
        p.set_artwork(286, Icon, icon_patch(&ws));
        p.set_artwork(87, Hero, ArtworkPatch::Clear);
        p.set_app_enabled(87, false);
        let detail = ws.load_app_detail(286, &p).unwrap().unwrap();
        let preview = detail.artwork.get(Icon).unwrap();
        assert!(preview.starts_with(ws.profiles.config_root().join("artwork")));
        assert_eq!(detail.official_artwork.icon.is_some(), exists);
        assert!(detail.active_account.is_none());
        let plan = ws.plan_apply(&p).unwrap();
        assert_eq!(plan.artwork_changes, detail.pending_artwork_changes);
        assert_eq!(plan.artwork_changes[0].target_path.as_ref(), Some(&live));
        assert_eq!(plan.total_changed_files(), 1);
        assert!(plan.artwork_account_id.is_none() && plan.shards.is_empty());
        assert_eq!(live.exists(), exists);
        assert!(!ws.backups_dir.exists());
        let report = ws.apply_patches(&p, &options()).unwrap();
        assert_eq!(report.applied_apps, [286]);
        assert_eq!(fs::read(&live).unwrap(), fs::read(preview).unwrap());
        fs::File::options()
            .write(true)
            .open(&live)
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        assert!(ws.plan_apply(&p).unwrap().is_empty());
        let again = ws.apply_patches(&p, &options()).unwrap();
        assert_eq!(again.unchanged_apps, [286]);
        assert!(again.backup_id.is_none() && again.applied_apps.is_empty());
        assert_eq!(live.metadata().unwrap().modified().unwrap(), UNIX_EPOCH);
        let backup = ws.list_backups().unwrap().pop().unwrap();
        assert_eq!(backup.schema_version, 1);
        assert_eq!(backup.file_count(), usize::from(exists));
        let art = backup.artwork.unwrap();
        assert!(art.account_id.is_none() && art.grid_dir.is_none() && art.slots.is_empty());
        assert_eq!(art.icons[0].previous_file.is_some(), exists);
        let restored = ws.restore_backup(&backup.id, true).unwrap();
        assert_eq!(restored.restored_artwork_slots, 1);
        assert_eq!(live.exists(), exists);
        if exists {
            assert_eq!(fs::read(live).unwrap(), original);
        }
        assert_eq!(fs::read(shard).unwrap(), before);
        assert!(!grid.exists());
    }
}

#[test]
fn sidebar_tracks_enable_revert_profile_switch_and_cache_refresh() {
    let (_temp, ws, _) = workspace();
    let mut p = PatchSet::default();
    let mut catalog = ws.load_catalog(&p).unwrap();
    let official = catalog.entries()[2].icon_path.clone().unwrap();
    p.set_artwork(286, Icon, icon_patch(&ws));
    let managed = ws
        .load_app_detail(286, &p)
        .unwrap()
        .unwrap()
        .artwork
        .icon
        .unwrap();
    catalog.refresh_patch_states(&p);
    assert_eq!(catalog.entries()[2].icon_path.as_ref(), Some(&managed));
    assert_eq!(catalog.entries()[2].patch_state, PatchState::Pending);
    p.set_app_enabled(286, false);
    catalog.refresh_patch_states(&p);
    assert_eq!(catalog.entries()[2].icon_path.as_ref(), Some(&official));
    p.set_app_enabled(286, true);
    ws.apply_patches(&p, &options()).unwrap();
    catalog.refresh_patch_states(&p);
    assert_eq!(catalog.entries()[2].patch_state, PatchState::Enabled);
    let mut bytes = fs::read(&official).unwrap();
    bytes[0] ^= 1;
    fs::write(&official, bytes).unwrap();
    catalog.refresh_patch_states(&p);
    assert_eq!(catalog.entries()[2].patch_state, PatchState::Pending);
    catalog.refresh_patch_states(&PatchSet::default());
    assert_eq!(catalog.entries()[2].icon_path.as_ref(), Some(&official));
    catalog.refresh_patch_states(&p);
    p.revert_artwork(286, Icon);
    catalog.refresh_patch_states(&p);
    assert_eq!(catalog.entries()[2].icon_path, Some(official));
}

#[test]
fn mixed_backup_verifies_icons_before_restoring_vdf_grid_or_removing_files() {
    let (_temp, ws, grid) = workspace();
    fs::create_dir_all(&grid).unwrap();
    let shard = ws.store.v42().unwrap().shard_path(0);
    let before = fs::read(&shard).unwrap();
    let live = ws.installation.librarycache_dir.join("286/replacement.jpg");
    fs::write(&live, b"original").unwrap();
    let mut p = PatchSet::default();
    p.set_field(286, NAME, PatchValue::String("Edited".into()));
    p.set_field(
        286,
        ["appinfo", "common", "icon"],
        PatchValue::String("replacement".into()),
    );
    p.set_artwork(286, Icon, icon_patch(&ws));
    p.set_artwork(286, Hero, icon_patch(&ws));
    let mut catalog = ws.load_catalog(&p).unwrap();
    let plan = ws.plan_apply(&p).unwrap();
    assert_eq!(
        ws.load_app_detail(286, &p)
            .unwrap()
            .unwrap()
            .pending_artwork_changes,
        plan.artwork_changes
    );
    assert_eq!(plan.total_changed_files(), 3);
    assert_eq!(plan.artwork_changes[0].target_path.as_ref(), Some(&live));
    let report = ws.apply_patches(&p, &options()).unwrap();
    catalog.refresh_patch_states(&p);
    assert_eq!(catalog.entries()[2].patch_state, PatchState::Enabled);
    let id = report.backup_id.unwrap();
    let dir = ws.backups_dir.join(&id);
    let backup = ws.list_backups().unwrap().pop().unwrap();
    let art = backup.artwork.as_ref().unwrap();
    assert_eq!(art.account_id.as_deref(), Some("42"));
    assert_eq!(art.slot_count(), 2);
    assert_eq!(backup.file_count(), 2);
    let relative = Path::new("artwork/icons/286_replacement.jpg");
    assert_eq!(
        art.icons[0].previous_file.as_ref().unwrap().backup_path,
        relative
    );
    let saved = dir.join(relative);
    let after = fs::read(&shard).unwrap();
    let applied = fs::read(&live).unwrap();
    let hero = grid.join("286_hero.jpg");
    let assert_untouched = || {
        assert!(ws.restore_backup(&id, true).is_err());
        assert_eq!(fs::read(&shard).unwrap(), after);
        assert_eq!(fs::read(&live).unwrap(), applied);
        assert!(hero.is_file());
    };
    fs::write(&saved, b"tampered").unwrap();
    assert_untouched();
    fs::write(&saved, b"original").unwrap();
    let manifest = dir.join("manifest.json");
    for invalid in [
        "../file.jpg",
        "a\\x.jpg",
        "c:bad.jpg",
        "...jpg",
        "icon.png",
        ".jpg",
    ] {
        let mut bad = backup.clone();
        let record = &mut bad.artwork.as_mut().unwrap().icons[0];
        record.filename = invalid.into();
        record.previous_file = None;
        fs::write(&manifest, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert_untouched();
    }
    fs::write(manifest, serde_json::to_vec(&backup).unwrap()).unwrap();
    assert_eq!(
        ws.restore_backup(&id, true).unwrap().restored_artwork_slots,
        2
    );
    assert_eq!(fs::read(shard).unwrap(), before);
    assert_eq!(fs::read(live).unwrap(), b"original");
    assert!(!hero.exists());
    assert!(
        ws.installation
            .librarycache_dir
            .join("286/replacement.png")
            .exists()
    );
}

#[test]
fn icon_only_restore_uses_destination_installation_across_vdf_versions() {
    let (_temp, ws, _) = workspace();
    let live = ws.installation.librarycache_dir.join("286/iconhash.jpg");
    fs::write(&live, b"old").unwrap();
    let mut p = PatchSet::default();
    p.set_artwork(286, Icon, icon_patch(&ws));
    let id = ws.apply_patches(&p, &options()).unwrap().backup_id.unwrap();
    let (_dest, other) = monolithic::workspace(smf_vdf::MAGIC_V41);
    let before = fs::read(other.store.location()).unwrap();
    restore_backup_to_store(&ws.backups_dir.join(id), &other.store, true).unwrap();
    assert_eq!(
        fs::read(other.installation.librarycache_dir.join("286/iconhash.jpg")).unwrap(),
        b"old"
    );
    assert_eq!(fs::read(other.store.location()).unwrap(), before);
    assert_ne!(fs::read(live).unwrap(), b"old");
}

#[test]
fn monolithic_icon_only_apply_ignores_a_stale_grid_account_and_uses_the_selected_cache() {
    for magic in [smf_vdf::MAGIC_V40, smf_vdf::MAGIC_V41] {
        let (_temp, mut ws) = monolithic::workspace(magic);
        let mut seed = PatchSet::default();
        seed.set_field(
            286,
            ["appinfo", "common", "icon"],
            PatchValue::String("hash286".into()),
        );
        ws.apply_patches(&seed, &options()).unwrap();
        let vdf = fs::read(ws.store.location()).unwrap();
        ws.profiles
            .update_state(|state| {
                state.steam_account_id = Some("999".into());
                Ok(())
            })
            .unwrap();
        ws.installation.librarycache_dir = ws.installation.root.join("appcache/selected-cache");
        let target = ws.installation.librarycache_dir.join("286/hash286.jpg");
        let mut p = PatchSet::default();
        p.set_artwork(286, Icon, icon_patch(&ws));
        let plan = ws.plan_apply(&p).unwrap();
        assert_eq!(plan.total_changed_files(), 1);
        let report = ws.apply_patches(&p, &options()).unwrap();
        assert!(target.is_file());
        assert!(!report.touched_monolithic);
        let id = report.backup_id.unwrap();
        let backup = ws
            .list_backups()
            .unwrap()
            .into_iter()
            .find(|m| m.id == id)
            .unwrap();
        assert!(backup.monolithic.is_none());
        ws.restore_backup(&id, true).unwrap();
        assert!(!target.exists());
        assert_eq!(fs::read(ws.store.location()).unwrap(), vdf);
    }
}

#[cfg(unix)]
#[test]
fn redirected_icon_directory_is_rejected_on_apply_and_restore() {
    use std::os::unix::fs::symlink;
    let (temp, ws, _) = workspace();
    let mut p = PatchSet::default();
    p.set_artwork(286, Icon, icon_patch(&ws));
    let id = ws.apply_patches(&p, &options()).unwrap().backup_id.unwrap();
    let dir = ws.installation.librarycache_dir.join("286");
    fs::rename(&dir, temp.path().join("original")).unwrap();
    symlink(temp.path(), &dir).unwrap();
    assert!(ws.apply_patches(&p, &options()).is_err());
    assert!(ws.restore_backup(&id, true).is_err());
    assert!(!temp.path().join("iconhash.jpg").exists());
}
