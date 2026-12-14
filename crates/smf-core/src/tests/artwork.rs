use std::{fs, io::Cursor, path::PathBuf, time::UNIX_EPOCH};

use image::{DynamicImage, ImageFormat};
use tempfile::{TempDir, tempdir};

use super::{NAME, catalog::installation, monolithic};
use crate::{
    ApplyOptions, ArtworkFormat, ArtworkPatch,
    ArtworkSlot::{self, *},
    CoreError, ManagedArtworkStore, PatchSet, PatchState, PatchValue, ProfileStore, SmfWorkspace,
};

pub(super) fn image_bytes(format: ImageFormat) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    DynamicImage::new_rgb8(3, 2)
        .write_to(&mut data, format)
        .unwrap();
    data.into_inner()
}

#[test]
fn ingest_preserves_png_and_jpeg_converts_other_formats_and_drops_source_paths() {
    let temp = tempdir().unwrap();
    let store = ManagedArtworkStore::new(temp.path());
    let source = temp.path().join("external.txt");
    for kind in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::WebP,
        ImageFormat::Bmp,
        ImageFormat::Gif,
    ] {
        let bytes = image_bytes(kind);
        fs::write(&source, &bytes).unwrap();
        let patch = store.ingest_file(&source).unwrap();
        fs::remove_file(&source).unwrap();
        assert!(!serde_json::to_string(&patch).unwrap().contains("external"));
        let ArtworkPatch::Set {
            sha256,
            format,
            width,
            height,
        } = patch
        else {
            panic!()
        };
        assert_eq!((width, height), (3, 2));
        assert_eq!(
            format,
            if kind == ImageFormat::Jpeg {
                ArtworkFormat::Jpg
            } else {
                ArtworkFormat::Png
            }
        );
        let path = store.verify_asset(&sha256, format).unwrap();
        assert_eq!(
            path,
            temp.path()
                .join("artwork")
                .join(format!("{sha256}.{}", format.ext()))
        );
        let stored = fs::read(path).unwrap();
        if matches!(kind, ImageFormat::Jpeg | ImageFormat::Png) {
            assert_eq!(stored, bytes);
        } else {
            assert_eq!(image::guess_format(&stored).unwrap(), ImageFormat::Png);
            assert_eq!(image::load_from_memory(&stored).unwrap().width(), 3);
        }
    }
}

#[test]
fn png_passthrough_requires_intact_chunks_and_a_final_iend() {
    let temp = tempdir().unwrap();
    let store = ManagedArtworkStore::new(temp.path());
    let png = image_bytes(ImageFormat::Png);
    let iend = png.len() - 12;
    assert!(store.ingest_bytes(&png[..24]).is_err());
    assert!(store.ingest_bytes(&png[..iend]).is_err());
    assert!(store.ingest_bytes(&png[..iend + 9]).is_err());
    assert!(
        store
            .ingest_bytes(&[&png[..33], &png[iend..]].concat())
            .is_err()
    );
    assert!(
        store
            .ingest_bytes(&[png.as_slice(), b"extra"].concat())
            .is_err()
    );
    let mut bad_crc = png.clone();
    bad_crc[iend - 1] ^= 1;
    assert!(store.ingest_bytes(&bad_crc).is_err());
    let mut bad_length = png;
    bad_length[iend..iend + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(store.ingest_bytes(&bad_length).is_err());
    assert!(!temp.path().join("artwork").exists());
}

#[test]
fn jpeg_passthrough_requires_complete_segments_and_unstuffed_eoi() {
    let temp = tempdir().unwrap();
    let store = ManagedArtworkStore::new(temp.path());
    let jpeg = image_bytes(ImageFormat::Jpeg);
    let scan = &jpeg[..jpeg.len() - 2];
    assert!(store.ingest_bytes(scan).is_err());
    // Neither a stuffed FF followed by D9 nor an EOI inside a segment ends the scan.
    for suffix in [
        &[0xff, 0x00, 0xd9][..],
        &[0xff, 0xd0, 0xff],
        &[0xff, 0xe1, 0x00, 0x04, 0xff, 0xd9],
        &[0xff, 0xe1, 0x00, 0x20, 0xff, 0xd9],
        &[0xff, 0xda, 0x00, 0x01, 0xff, 0xd9],
    ] {
        assert!(store.ingest_bytes(&[scan, suffix].concat()).is_err());
    }
    assert!(!temp.path().join("artwork").exists());
}

#[test]
fn passthrough_enforces_dimension_and_decoded_size_limits() {
    let temp = tempdir().unwrap();
    let store = ManagedArtworkStore::new(temp.path());
    let mut png = image_bytes(ImageFormat::Png);
    for (width, height) in [(0u32, 1u32), (16385, 1), (1, 16385), (16384, 16384)] {
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc32fast::hash(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(store.ingest_bytes(&png).is_err());
    }
    let mut jpeg = image_bytes(ImageFormat::Jpeg);
    let sof = jpeg.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    jpeg[sof + 5..sof + 7].copy_from_slice(&16385u16.to_be_bytes());
    assert!(store.ingest_bytes(&jpeg).is_err());
    assert!(!temp.path().join("artwork").exists());
}

#[test]
fn bundle_verification_decodes_pixels_even_with_matching_hash_and_crc() {
    use sha2::{Digest, Sha256};

    let mut png = image_bytes(ImageFormat::Png);
    let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
    let len = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
    let crc_offset = idat + 4 + len;
    // Reserved DEFLATE block type, following the two-byte zlib header.
    png[idat + 6] |= 0b110;
    let crc = crc32fast::hash(&png[idat..crc_offset]);
    png[crc_offset..crc_offset + 4].copy_from_slice(&crc.to_be_bytes());
    let hash: String = Sha256::digest(&png)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert!(matches!(
        crate::artwork::verify_image(&png, &hash, ArtworkFormat::Png),
        Err(CoreError::Image(_))
    ));
}

#[test]
fn reject_corruption_oversize_invalid_dimensions_and_unsafe_hashes() {
    let temp = tempdir().unwrap();
    let store = ManagedArtworkStore::new(temp.path());
    assert!(store.ingest_bytes(b"not an image").is_err());
    let large = temp.path().join("large");
    fs::File::create(&large)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    assert!(
        store
            .ingest_file(&large)
            .unwrap_err()
            .to_string()
            .contains("32 MiB")
    );
    assert!(!temp.path().join("artwork").exists());
    let mut patches = PatchSet::default();
    for hash in [
        "0".repeat(63),
        "A".repeat(64),
        "g".repeat(64),
        "../unsafe".into(),
    ] {
        assert!(store.asset_path(&hash, ArtworkFormat::Png).is_err());
        assert!(
            store
                .existing_asset_path(&hash, ArtworkFormat::Png)
                .is_err()
        );
        patches.set_artwork(
            1,
            Hero,
            ArtworkPatch::Set {
                sha256: hash,
                format: ArtworkFormat::Png,
                width: 1,
                height: 1,
            },
        );
        assert!(patches.validate().is_err());
    }
    for (width, height) in [(0, 1), (1, 0)] {
        patches.set_artwork(
            1,
            Hero,
            ArtworkPatch::Set {
                sha256: "1".repeat(64),
                format: ArtworkFormat::Png,
                width,
                height,
            },
        );
        assert!(patches.validate().is_err());
    }
}

#[test]
fn artwork_edit_does_not_collect_assets_if_another_profile_cannot_be_read() {
    let temp = tempdir().unwrap();
    let profiles = ProfileStore::open(temp.path()).unwrap();
    profiles.ensure_initialized().unwrap();
    let source = temp.path().join("image.png");
    fs::write(&source, image_bytes(ImageFormat::Png)).unwrap();
    let patch = profiles
        .set_artwork_from_file("default", 286, Hero, &source)
        .unwrap();
    let ArtworkPatch::Set { sha256, format, .. } = patch else {
        panic!()
    };
    profiles.clone_profile("default", "other", None).unwrap();
    fs::write(profiles.profile_path("other").unwrap(), b"{").unwrap();
    assert!(profiles.revert_artwork("default", 286, Hero).is_err());
    profiles
        .artwork_store()
        .verify_asset(&sha256, format)
        .unwrap();
}

#[test]
fn clone_rename_revert_replace_and_delete_collect_only_the_last_reference() {
    let temp = tempdir().unwrap();
    let profiles = ProfileStore::open(temp.path()).unwrap();
    profiles.ensure_initialized().unwrap();
    let assets = profiles.artwork_store();
    let bytes = image_bytes(ImageFormat::Png);
    let patch = assets.ingest_bytes(&bytes).unwrap();
    assert_eq!(assets.ingest_bytes(&bytes).unwrap(), patch);
    let mut p = PatchSet::default();
    p.set_artwork(286, Hero, patch);
    p.remove_field(286, NAME);
    p.revert_field(286, NAME);
    assert_eq!(p.apps[&286].patch_count(), 1);
    p.set_app_enabled(286, false);
    profiles.save_profile("default", &p).unwrap();
    profiles.clone_profile("default", "copy", None).unwrap();
    profiles.rename_profile("copy", "new", None).unwrap();
    let count = || fs::read_dir(temp.path().join("artwork")).unwrap().count();
    assert_eq!(count(), 1);
    p.set_artwork(
        286,
        Hero,
        assets
            .ingest_bytes(&image_bytes(ImageFormat::Jpeg))
            .unwrap(),
    );
    profiles.save_profile("default", &p).unwrap();
    assert_eq!(count(), 2);
    p.revert_artwork(286, Hero);
    assert!(p.apps.is_empty());
    profiles.save_profile("default", &p).unwrap();
    assert_eq!(count(), 1);
    profiles.delete_profile("new").unwrap();
    assert_eq!(count(), 0);
}

pub(super) fn workspace() -> (TempDir, SmfWorkspace, PathBuf) {
    let (temp, install) = installation();
    let grid = install.root.join("userdata/42/config/grid");
    let ws = SmfWorkspace::open(
        install,
        temp.path().join("config"),
        temp.path().join("backups"),
    )
    .unwrap();
    (temp, ws, grid)
}

pub(super) fn options() -> ApplyOptions {
    ApplyOptions {
        force_while_steam_running: true,
        ..Default::default()
    }
}

#[test]
fn preview_and_plan_use_jpg_priority_and_skip_disabled_overrides() {
    let (_temp, ws, grid) = workspace();
    let mut p = PatchSet::default();
    p.set_artwork(286, Header, ArtworkPatch::Clear);
    assert!(matches!(
        ws.plan_apply(&p),
        Err(CoreError::SteamAccountNotFound(_))
    ));
    p.set_app_enabled(286, false);
    assert!(ws.plan_apply(&p).unwrap().is_empty());
    fs::create_dir_all(&grid).unwrap();
    for name in ["286.png", "286.jpg", "286_logo.png"] {
        fs::write(grid.join(name), name).unwrap();
    }
    let detail = ws.load_app_detail(286, &p).unwrap().unwrap();
    assert_eq!(detail.artwork.header, Some(grid.join("286.jpg")));
    assert!(detail.pending_artwork_changes.is_empty());

    p.set_app_enabled(286, true);
    let asset = ws
        .profiles
        .artwork_store()
        .ingest_bytes(&image_bytes(ImageFormat::Png))
        .unwrap();
    p.set_artwork(286, Hero, asset);
    let detail = ws.load_app_detail(286, &p).unwrap().unwrap();
    assert_eq!(detail.active_account.unwrap().account_id, "42");
    assert_eq!(detail.artwork.header, detail.official_artwork.header);
    assert!(detail.artwork.header.is_some());
    assert_eq!(detail.artwork.logo, Some(grid.join("286_logo.png")));
    assert!(
        detail
            .artwork
            .hero
            .unwrap()
            .starts_with(ws.profiles.config_root().join("artwork"))
    );
    assert_eq!(detail.artwork.icon, detail.official_artwork.icon);
    assert_eq!(detail.custom_grid.header, Some(grid.join("286.jpg")));
    assert_eq!(
        detail.pending_artwork_changes,
        ws.plan_apply(&p).unwrap().artwork_changes
    );
    let mut catalog = ws.load_catalog(&p).unwrap();
    assert_eq!(catalog.entries()[2].patch_state, PatchState::Pending);
    assert_eq!(catalog.entries()[2].patch_op_count, 2);
    ws.apply_patches(&p, &options()).unwrap();
    catalog.refresh_patch_states(&p);
    assert_eq!(catalog.entries()[2].patch_state, PatchState::Enabled);
    assert!(!grid.join("286.jpg").exists() && !grid.join("286.png").exists());
    assert_eq!(
        fs::read(grid.join("286_logo.png")).unwrap(),
        b"286_logo.png"
    );
}

#[test]
fn artwork_only_apply_is_idempotent_and_restore_recreates_absence_and_conflicts() {
    let (_temp, ws, grid) = workspace();
    fs::create_dir_all(&grid).unwrap();
    let bytes = image_bytes(ImageFormat::Png);
    let asset = ws.profiles.artwork_store().ingest_bytes(&bytes).unwrap();
    fs::write(grid.join("286p.jpg"), b"old jpg").unwrap();
    fs::write(grid.join("286p.png"), &bytes).unwrap();
    let mut p = PatchSet::default();
    for slot in [Capsule, Logo] {
        p.set_artwork(286, slot, asset.clone());
    }
    p.set_artwork(286, Header, ArtworkPatch::Clear);
    let plan = ws.plan_apply(&p).unwrap();
    assert_eq!(plan.total_changed_apps(), 1);
    assert_eq!(plan.total_changed_files(), 3);
    assert_eq!(plan.artwork_changes.len(), 2);
    assert_eq!(
        plan.artwork_changes[0].remove_files,
        [grid.join("286p.jpg")]
    );
    assert!(!grid.join("286_logo.png").exists() && grid.join("286p.jpg").exists());
    assert!(ws.list_backups().unwrap().is_empty());

    let report = ws.apply_patches(&p, &options()).unwrap();
    assert_eq!(report.artwork_changes, plan.artwork_changes);
    assert_eq!(report.applied_apps, [286]);
    assert!(report.touched_shards.is_empty());
    assert!(!grid.join("286p.jpg").exists());
    let logo = grid.join("286_logo.png");
    assert_eq!(fs::read(&logo).unwrap(), bytes);
    fs::File::options()
        .write(true)
        .open(&logo)
        .unwrap()
        .set_modified(UNIX_EPOCH)
        .unwrap();
    let again = ws.apply_patches(&p, &options()).unwrap();
    assert!(again.backup_id.is_none() && again.applied_apps.is_empty());
    assert_eq!(again.unchanged_apps, [286]);
    assert_eq!(logo.metadata().unwrap().modified().unwrap(), UNIX_EPOCH);
    let backups = ws.list_backups().unwrap();
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].file_count(), 2);
    assert!(
        backups[0].artwork.as_ref().unwrap().slots[1]
            .previous_files
            .is_empty()
    );
    let report = ws.restore_backup(&report.backup_id.unwrap(), true).unwrap();
    assert_eq!(report.restored_artwork_slots, 2);
    assert!(!logo.exists());
    assert_eq!(fs::read(grid.join("286p.jpg")).unwrap(), b"old jpg");
    assert_eq!(fs::read(grid.join("286p.png")).unwrap(), bytes);
}

#[test]
fn every_backup_hash_is_verified_before_combined_restore() {
    let (_temp, ws, grid) = workspace();
    fs::create_dir_all(&grid).unwrap();
    let live = grid.join("286_hero.png");
    fs::write(&live, b"prior artwork").unwrap();
    let shard = ws.store.v42().unwrap().shard_path(0);
    let before = fs::read(&shard).unwrap();
    let mut p = PatchSet::default();
    p.set_field(286, NAME, PatchValue::String("Changed".into()));
    p.set_artwork(286, Hero, ArtworkPatch::Clear);
    let report = ws.apply_patches(&p, &options()).unwrap();
    assert_eq!(report.applied_apps, [286]);
    assert!(!live.exists());
    let changed = fs::read(&shard).unwrap();
    assert_ne!(changed, before);
    let id = report.backup_id.unwrap();
    let dir = ws.backups_dir.join(&id);
    assert_eq!(ws.list_backups().unwrap()[0].file_count(), 2);
    for name in ["artwork/286_hero.png", "appinfo_00.vdf"] {
        let path = dir.join(name);
        let mut bytes = fs::read(&path).unwrap();
        bytes[0] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(ws.restore_backup(&id, true).is_err());
        assert_eq!(fs::read(&shard).unwrap(), changed);
        assert!(!live.exists());
        bytes[0] ^= 1;
        fs::write(&path, &bytes).unwrap();
    }
    ws.restore_backup(&id, true).unwrap();
    assert_eq!(fs::read(shard).unwrap(), before);
    assert_eq!(fs::read(live).unwrap(), b"prior artwork");
}

#[test]
fn monolithic_and_grid_restores_share_one_backup_even_without_vdf_edits() {
    for magic in [smf_vdf::MAGIC_V40, smf_vdf::MAGIC_V41] {
        let (_temp, ws) = monolithic::workspace(magic);
        let user = ws.installation.root.join("userdata/23");
        fs::create_dir_all(&user).unwrap();
        let path = user.join("config/grid/286.jpg");
        let original = fs::read(ws.store.location()).unwrap();
        let mut p = PatchSet::new("mono");
        let jpg = image_bytes(ImageFormat::Jpeg);
        p.set_artwork(
            286,
            Header,
            ws.profiles.artwork_store().ingest_bytes(&jpg).unwrap(),
        );
        for combined in [false, true] {
            if combined {
                p.set_field(286, NAME, PatchValue::String("New".into()));
            }
            let report = ws.apply_patches(&p, &options()).unwrap();
            assert_eq!(report.touched_monolithic, combined);
            assert_eq!(fs::read(&path).unwrap(), jpg);
            let restored = ws.restore_backup(&report.backup_id.unwrap(), true).unwrap();
            assert_eq!(restored.restored_monolithic, combined);
            assert_eq!(restored.restored_artwork_slots, 1);
            assert_eq!(fs::read(ws.store.location()).unwrap(), original);
            assert!(!path.exists());
        }
    }
}

#[test]
fn missing_or_corrupt_managed_assets_abort_combined_changes_before_any_write() {
    let (_temp, ws, grid) = workspace();
    fs::create_dir_all(&grid).unwrap();
    let path = grid.join("286p.jpg");
    fs::write(&path, b"custom").unwrap();
    let shard = ws.store.v42().unwrap().shard_path(0);
    let original = fs::read(&shard).unwrap();
    let assets = ws.profiles.artwork_store();
    let mut p = PatchSet::default();
    p.set_field(286, NAME, PatchValue::String("Edited".into()));
    p.set_artwork(286, Capsule, ArtworkPatch::Clear);
    p.set_artwork(
        286,
        Hero,
        assets.ingest_bytes(&image_bytes(ImageFormat::Png)).unwrap(),
    );
    let (hash, format) = p.referenced_artwork_assets().pop_first().unwrap();
    let asset = assets.asset_path(&hash, format).unwrap();
    fs::write(&asset, b"corrupt").unwrap();
    // Previews only check that the managed path is safe. Plans must still hash it.
    let detail = ws.load_app_detail(286, &p).unwrap().unwrap();
    assert_eq!(detail.artwork.hero.as_ref(), Some(&asset));
    for missing in [false, true] {
        if missing {
            fs::remove_file(&asset).unwrap();
            assert!(ws.load_app_detail(286, &p).is_err());
        }
        assert!(ws.plan_apply(&p).is_err());
        assert!(ws.apply_patches(&p, &options()).is_err());
        assert_eq!(fs::read(&shard).unwrap(), original);
        assert_eq!(fs::read(&path).unwrap(), b"custom");
        assert!(!grid.join("286_hero.png").exists());
        assert!(ws.list_backups().unwrap().is_empty());
    }
}

#[cfg(unix)]
#[test]
fn neither_managed_images_nor_grid_writes_follow_symlinks() {
    use std::os::unix::fs::symlink;
    let (temp, ws, grid) = workspace();
    let assets = ws.profiles.artwork_store();
    let bytes = image_bytes(ImageFormat::Png);
    let mut p = PatchSet::default();
    p.set_artwork(286, Hero, assets.ingest_bytes(&bytes).unwrap());
    let (hash, format) = p.referenced_artwork_assets().pop_first().unwrap();
    let path = assets.asset_path(&hash, format).unwrap();
    let external = temp.path().join("outside.png");
    fs::rename(&path, &external).unwrap();
    symlink(&external, &path).unwrap();
    assert!(assets.existing_asset_path(&hash, format).is_err());
    assert!(assets.verify_asset(&hash, format).is_err());
    fs::remove_file(&path).unwrap();
    assets.ingest_bytes(&bytes).unwrap();
    fs::create_dir_all(grid.parent().unwrap()).unwrap();
    symlink(temp.path(), &grid).unwrap();
    assert!(ws.apply_patches(&p, &options()).is_err());
    assert!(!temp.path().join("286_hero.png").exists());
    assert_eq!(fs::read(external).unwrap(), bytes);
}

#[test]
fn slot_names_are_closed_and_follow_steam_priority() {
    for (slot, base) in ArtworkSlot::GRID_SLOTS
        .into_iter()
        .zip(["44p", "44_hero", "44_logo", "44"])
    {
        assert_eq!(slot.as_str().parse::<ArtworkSlot>().unwrap(), slot);
        assert_eq!(
            slot.grid_filenames(44).collect::<Vec<_>>(),
            [format!("{base}.jpg"), format!("{base}.png")]
        );
    }
    assert_eq!("icon".parse::<ArtworkSlot>().unwrap(), Icon);
    assert_eq!(ArtworkSlot::ALL, [Icon, Capsule, Hero, Logo, Header]);
    assert!(Icon.is_icon() && !Icon.is_grid());
    assert!(Icon.grid_filenames(44).next().is_none());
    assert!("unknown".parse::<ArtworkSlot>().is_err());
}
