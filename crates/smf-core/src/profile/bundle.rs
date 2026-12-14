use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Seek, Write},
    path::Path,
};

use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{
    ArtworkFormat, ArtworkPatch, CoreError, ManagedArtworkStore, PatchSet,
    apply::StagedWrite,
    artwork::{MAX_IMAGE_BYTES, verify_image},
};

const PROFILE: &str = "profile.json";
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

fn asset_name(hash: &str, format: ArtworkFormat) -> String {
    format!("artwork/{hash}.{}", format.ext())
}

fn check_size(total: &mut u64, size: u64) -> Result<(), CoreError> {
    if size > MAX_IMAGE_BYTES || size > MAX_TOTAL - *total {
        return Err(CoreError::InvalidSetting(
            "ZIP profile exceeds 32 MiB per file or 256 MiB total".into(),
        ));
    }
    *total += size;
    Ok(())
}

fn check_count(entries: usize) -> Result<(), CoreError> {
    if entries > MAX_ENTRIES {
        return Err(CoreError::InvalidSetting(
            "too many files in ZIP profile".into(),
        ));
    }
    Ok(())
}

pub(super) fn export(
    dest: &Path,
    patches: &PatchSet,
    store: &ManagedArtworkStore,
) -> Result<(), CoreError> {
    let assets = patches.referenced_artwork_assets();
    if !dest
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        if !assets.is_empty() {
            return Err(CoreError::InvalidSetting(
                "export to a .zip file (e.g. profile.smf.zip) to include managed artwork".into(),
            ));
        }
        return patches.save_to_file(dest);
    }
    check_count(assets.len() + 1)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    StagedWrite::new(dest, |file| {
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        let mut total = 0;
        let json = serde_json::to_vec_pretty(patches)?;
        check_size(&mut total, json.len() as u64)?;
        writer.start_file(
            PROFILE,
            options.compression_method(CompressionMethod::Deflated),
        )?;
        writer.write_all(&json)?;
        for (hash, format) in assets {
            let bytes = store.verified_bytes(&hash, format)?;
            check_size(&mut total, bytes.len() as u64)?;
            writer.start_file(
                asset_name(&hash, format),
                options.compression_method(CompressionMethod::Stored),
            )?;
            writer.write_all(&bytes)?;
        }
        writer.finish()?;
        Ok(())
    })?
    .commit()
}

pub(super) struct Import {
    pub patches: PatchSet,
    pub images: BTreeMap<(String, ArtworkFormat), Vec<u8>>,
}

pub(super) fn read(src: &Path) -> Result<Import, CoreError> {
    let mut file = File::open(src)?;
    let mut magic = [0; 4];
    let is_zip = match file.read_exact(&mut magic) {
        Ok(()) => &magic == b"PK\x03\x04",
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => false,
        Err(e) => return Err(e.into()),
    };
    file.rewind()?;
    let mut images = BTreeMap::new();
    if !is_zip {
        let mut json = Vec::new();
        file.read_to_end(&mut json)?;
        return Ok(Import {
            patches: PatchSet::from_json(&json)?,
            images,
        });
    }

    let mut archive = ZipArchive::new(file)?;
    check_count(archive.len())?;
    let mut names = BTreeSet::new();
    let mut total = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index_data(i)?;
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| CoreError::InvalidSetting("invalid ZIP path".into()))?;
        if name.contains("..")
            || name.starts_with('/')
            || name.contains(['\\', ':', '\0'])
            || entry.is_symlink()
            || !names.insert(name.to_owned())
        {
            return Err(CoreError::InvalidSetting(format!(
                "unsafe or duplicate ZIP path {name:?}"
            )));
        }
        check_size(&mut total, entry.size())?;
    }

    // Read only generated names. Bound the actual decompressed stream too.
    let mut entry_bytes = |name: &str| -> Result<Vec<u8>, CoreError> {
        if !names.contains(name) {
            return Err(CoreError::InvalidSetting(format!(
                "missing {name} in ZIP profile"
            )));
        }
        let entry = archive.by_name(name)?;
        let size = entry.size();
        let mut bytes = Vec::new();
        entry.take(size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(CoreError::InvalidSetting(format!(
                "invalid ZIP entry size for {name}"
            )));
        }
        Ok(bytes)
    };
    let patches = PatchSet::from_json(&entry_bytes(PROFILE)?)?;
    let mut dimensions = BTreeMap::new();
    for (hash, format) in patches.referenced_artwork_assets() {
        let bytes = entry_bytes(&asset_name(&hash, format))?;
        dimensions.insert(hash.clone(), verify_image(&bytes, &hash, format)?);
        images.insert((hash, format), bytes);
    }
    for patch in patches.apps.values().flat_map(|app| app.artwork.values()) {
        if let ArtworkPatch::Set {
            sha256,
            width,
            height,
            ..
        } = patch
            && dimensions[sha256] != (*width, *height)
        {
            return Err(CoreError::InvalidArtwork(format!(
                "dimension mismatch for {sha256}"
            )));
        }
    }
    Ok(Import { patches, images })
}
