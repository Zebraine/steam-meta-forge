use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

use image::ImageFormat;
use tempfile::tempdir;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::artwork::image_bytes;
use crate::{ArtworkFormat, ArtworkPatch, ArtworkSlot, CoreError, PatchSet, ProfileStore};

fn store(root: &Path) -> ProfileStore {
    let store = ProfileStore::open(root).unwrap();
    store.ensure_initialized().unwrap();
    store
}

fn profile(store: &ProfileStore) -> PatchSet {
    let mut patches = PatchSet::new("Bundle");
    let patch = store
        .artwork_store()
        .ingest_bytes(&image_bytes(ImageFormat::Png))
        .unwrap();
    patches.set_artwork(44, ArtworkSlot::Capsule, patch.clone());
    patches.set_artwork(55, ArtworkSlot::Logo, patch);
    patches.set_app_enabled(55, false);
    patches.set_artwork(44, ArtworkSlot::Header, ArtworkPatch::Clear);
    store.save_profile("default", &patches).unwrap();
    patches
}

#[test]
fn bundles_deduplicate_images_autodetect_by_magic_and_require_local_assets_for_json() {
    let dir = tempdir().unwrap();
    let src = store(&dir.path().join("source"));
    let dest = store(&dir.path().join("dest"));
    let p = profile(&src);
    let zip = dir.path().join("export.smf.ZIP");
    let json = dir.path().join("export.json");
    assert!(
        src.export_profile("default", &json)
            .unwrap_err()
            .to_string()
            .contains(".zip")
    );
    assert!(!json.exists());
    src.export_profile("default", &zip).unwrap();
    let (hash, format) = p.referenced_artwork_assets().pop_first().unwrap();
    {
        let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();
        assert_eq!(archive.len(), 2);
        assert_eq!(
            archive.by_name("profile.json").unwrap().compression(),
            CompressionMethod::Deflated
        );
        assert_eq!(
            archive
                .by_name(&format!("artwork/{hash}.png"))
                .unwrap()
                .compression(),
            CompressionMethod::Stored
        );
    }
    let raw = src.profile_path("default").unwrap();
    assert!(dest.import_profile(&raw, "missing", false).is_err());
    assert!(!dest.profile_path("missing").unwrap().exists());
    fs::rename(&zip, &json).unwrap();
    assert!(matches!(
        dest.import_profile(&json, "default", false),
        Err(CoreError::ProfileAlreadyExists(_))
    ));
    let asset = dest.artwork_store().asset_path(&hash, format).unwrap();
    assert!(!asset.exists());
    assert_eq!(dest.import_profile(&json, "default", true).unwrap(), p);
    assert_eq!(fs::read(&asset).unwrap(), image_bytes(ImageFormat::Png));
    assert_eq!(dest.import_profile(&raw, "copy", false).unwrap(), p);
    let mut clear = PatchSet::default();
    clear.set_artwork(44, ArtworkSlot::Logo, ArtworkPatch::Clear);
    src.save_profile("clear", &clear).unwrap();
    src.export_profile("clear", &json).unwrap();
    dest.import_profile(&json, "default", true).unwrap();
    assert!(asset.exists());
    dest.delete_profile("copy").unwrap();
    assert!(!asset.exists());
}

#[test]
fn failed_exports_preserve_the_destination_and_leave_no_temp_files() {
    let dir = tempdir().unwrap();
    let src = store(&dir.path().join("config"));
    let p = profile(&src);
    let (hash, format) = p.referenced_artwork_assets().pop_first().unwrap();
    let path = src.artwork_store().asset_path(&hash, format).unwrap();
    let zip = dir.path().join("profile.zip");
    fs::write(&zip, b"original").unwrap();
    fs::write(&path, b"broken").unwrap();
    assert!(src.export_profile("default", &zip).is_err());
    assert_eq!(fs::read(&zip).unwrap(), b"original");
    fs::remove_file(path).unwrap();
    assert!(src.export_profile("default", &zip).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

fn make_zip(file: &Path, p: &PatchSet, extra: Option<(&str, &[u8])>) {
    let mut writer = ZipWriter::new(File::create(file).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    writer.start_file("profile.json", options).unwrap();
    writer.write_all(&serde_json::to_vec(p).unwrap()).unwrap();
    if let Some((name, bytes)) = extra {
        writer.start_file(name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn per_file_and_aggregate_zip_limits_apply_to_unreferenced_entries() {
    let dir = tempdir().unwrap();
    let store = store(dir.path());
    let zip = dir.path().join("large.zip");
    for (count, declared_size) in [(1, 32_u32 * 1024 * 1024 + 1), (9, 32 * 1024 * 1024)] {
        // Inflate only the declared uncompressed sizes in this synthetic central
        // directory. The importer must reject them before reading any payload.
        let mut writer = ZipWriter::new(File::create(&zip).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file("profile.json", options).unwrap();
        writer.write_all(b"{}").unwrap();
        for i in 0..count {
            writer.start_file(format!("extra{i}"), options).unwrap();
            writer.write_all(b"x").unwrap();
        }
        drop(writer.finish().unwrap());
        let mut bytes = fs::read(&zip).unwrap();
        let offsets: Vec<_> = bytes
            .windows(4)
            .enumerate()
            .filter_map(|(i, sig)| (sig == b"PK\x01\x02").then_some(i))
            .collect();
        for &offset in &offsets[1..] {
            bytes[offset + 24..offset + 28].copy_from_slice(&declared_size.to_le_bytes());
        }
        fs::write(&zip, bytes).unwrap();
        let error = store.import_profile(&zip, "large", false).unwrap_err();
        assert!(error.to_string().contains("exceeds"), "{error}");
        assert!(!store.profile_path("large").unwrap().exists());
    }
}

#[test]
fn unsafe_zip_entries_are_rejected_even_when_unreferenced() {
    let dir = tempdir().unwrap();
    let dest = store(dir.path());
    let zip = dir.path().join("bad.zip");
    for name in [
        "../escape",
        "artwork/../bad",
        "/absolute",
        r"artwork\bad",
        "C:/outside",
    ] {
        make_zip(&zip, &PatchSet::default(), Some((name, b"bad")));
        assert!(dest.import_profile(&zip, "bad", false).is_err(), "{name}");
    }
    assert!(!dest.profile_path("bad").unwrap().exists());
}

#[test]
fn missing_hash_format_and_dimensions_are_checked_before_writing() {
    let dir = tempdir().unwrap();
    let src = store(&dir.path().join("source"));
    let dest = store(&dir.path().join("dest"));
    let mut p = profile(&src);
    let (hash, _) = p.referenced_artwork_assets().pop_first().unwrap();
    let name = format!("artwork/{hash}.png");
    let zip = dir.path().join("bad.zip");
    let png = image_bytes(ImageFormat::Png);
    let check = |p: &PatchSet, extra: Option<(&str, &[u8])>, reason: &str| {
        make_zip(&zip, p, extra);
        let err = dest.import_profile(&zip, "default", true).unwrap_err();
        assert!(err.to_string().contains(reason), "{err}");
        assert_eq!(dest.load_active_profile().unwrap(), PatchSet::default());
        assert!(!dest.config_root().join("artwork").exists());
    };
    check(&p, None, "missing");
    check(&p, Some((&name, b"changed")), "SHA-256");
    p.set_artwork(
        55,
        ArtworkSlot::Logo,
        ArtworkPatch::Set {
            sha256: hash.clone(),
            format: ArtworkFormat::Png,
            width: 1,
            height: 1,
        },
    );
    check(&p, Some((&name, &png)), "dimension");
    p.remove_app(55);
    p.set_artwork(
        44,
        ArtworkSlot::Capsule,
        ArtworkPatch::Set {
            sha256: hash.clone(),
            format: ArtworkFormat::Jpg,
            width: 3,
            height: 2,
        },
    );
    check(&p, Some((&format!("artwork/{hash}.jpg"), &png)), "format");
}
