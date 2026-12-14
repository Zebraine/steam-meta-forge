use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
};

use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};

use super::{ArtworkFormat, ArtworkPatch};
use crate::{CoreError, atomic_write};

pub(crate) const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

pub(super) fn validate_hash(hash: &str) -> Result<(), CoreError> {
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(CoreError::InvalidPatch(
            "artwork SHA-256 must contain 64 lowercase hex digits".into(),
        ));
    }
    Ok(())
}

pub(super) fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hash, "{byte:02x}").unwrap();
    }
    hash
}

fn check_size(len: u64) -> Result<(), CoreError> {
    if len > MAX_IMAGE_BYTES {
        return Err(CoreError::InvalidArtwork(
            "image exceeds 32 MiB limit".into(),
        ));
    }
    Ok(())
}

fn read_image(path: &Path) -> Result<Vec<u8>, CoreError> {
    let file = File::open(path)?;
    check_size(file.metadata()?.len())?;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
    check_size(bytes.len() as u64)?;
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> Result<(ImageFormat, DynamicImage), CoreError> {
    check_size(bytes.len() as u64)?;
    let format = image::guess_format(bytes)?;
    if !matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Bmp
            | ImageFormat::Gif
    ) {
        return Err(CoreError::InvalidArtwork(
            "expected PNG, JPEG, WebP, BMP or GIF".into(),
        ));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?;
    if image.width() == 0 || image.height() == 0 {
        return Err(CoreError::InvalidArtwork("empty image".into()));
    }
    Ok((format, image))
}

pub(crate) fn verify_image(
    bytes: &[u8],
    hash: &str,
    format: ArtworkFormat,
) -> Result<(u32, u32), CoreError> {
    if digest(bytes) != hash {
        return Err(CoreError::InvalidArtwork(format!(
            "SHA-256 mismatch for {hash}"
        )));
    }
    let (actual, image) = decode(bytes)?;
    if !matches!(
        (actual, format),
        (ImageFormat::Png, ArtworkFormat::Png) | (ImageFormat::Jpeg, ArtworkFormat::Jpg)
    ) {
        return Err(CoreError::InvalidArtwork(format!(
            "format mismatch for {hash}"
        )));
    }
    Ok((image.width(), image.height()))
}

#[derive(Clone, Debug)]
pub struct ManagedArtworkStore {
    root: PathBuf,
}

impl ManagedArtworkStore {
    pub fn new(config_root: &Path) -> Self {
        Self {
            root: config_root.join("artwork"),
        }
    }

    pub fn ingest_file(&self, source_path: &Path) -> Result<ArtworkPatch, CoreError> {
        self.ingest_bytes(&read_image(source_path)?)
    }

    pub fn ingest_bytes(&self, bytes: &[u8]) -> Result<ArtworkPatch, CoreError> {
        let (format, image) = decode(bytes)?;
        let mut png = Cursor::new(Vec::new());
        let (format, stored) = match format {
            ImageFormat::Png => (ArtworkFormat::Png, bytes),
            ImageFormat::Jpeg => (ArtworkFormat::Jpg, bytes),
            _ => {
                image.write_to(&mut png, ImageFormat::Png)?;
                check_size(png.position())?;
                (ArtworkFormat::Png, png.get_ref().as_slice())
            }
        };
        let sha256 = digest(stored);
        self.write_verified(&sha256, format, stored)?;
        Ok(ArtworkPatch::Set {
            sha256,
            format,
            width: image.width(),
            height: image.height(),
        })
    }

    fn check_root(&self) -> Result<(), CoreError> {
        if self.root.is_symlink() {
            return Err(CoreError::InvalidArtwork(
                "artwork directory cannot be a symlink".into(),
            ));
        }
        Ok(())
    }

    pub fn asset_path(&self, sha256: &str, format: ArtworkFormat) -> Result<PathBuf, CoreError> {
        validate_hash(sha256)?;
        Ok(self.root.join(format!("{sha256}.{}", format.ext())))
    }

    pub(crate) fn write_verified(
        &self,
        hash: &str,
        format: ArtworkFormat,
        bytes: &[u8],
    ) -> Result<(), CoreError> {
        self.check_root()?;
        let path = self.asset_path(hash, format)?;
        fs::create_dir_all(&self.root)?;
        match path.symlink_metadata() {
            Ok(_) => {
                self.verify_asset(hash, format)?;
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => atomic_write(&path, bytes),
            Err(e) => Err(e.into()),
        }
    }

    pub(crate) fn verified_bytes(
        &self,
        hash: &str,
        format: ArtworkFormat,
    ) -> Result<Vec<u8>, CoreError> {
        self.check_root()?;
        let path = self.asset_path(hash, format)?;
        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(CoreError::InvalidArtwork(format!(
                "missing or unsafe managed asset {}",
                path.display()
            )));
        }
        let bytes = read_image(&path)?;
        if digest(&bytes) != hash {
            return Err(CoreError::InvalidArtwork(format!(
                "SHA-256 mismatch for {}",
                path.display()
            )));
        }
        Ok(bytes)
    }

    pub fn verify_asset(&self, sha256: &str, format: ArtworkFormat) -> Result<PathBuf, CoreError> {
        self.verified_bytes(sha256, format)?;
        self.asset_path(sha256, format)
    }

    pub fn gc_unreferenced(
        &self,
        keep: &BTreeSet<(String, ArtworkFormat)>,
    ) -> Result<usize, CoreError> {
        self.check_root()?;
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e.into()),
        };
        let mut removed = 0;
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if !entry.file_type()?.is_file() {
                continue;
            }
            let format = match path.extension().and_then(|ext| ext.to_str()) {
                Some("png") => Some(ArtworkFormat::Png),
                Some("jpg") => Some(ArtworkFormat::Jpg),
                _ => None,
            };
            if let (Some(stem), Some(format)) = (path.file_stem().and_then(|s| s.to_str()), format)
                && keep.contains(&(stem.to_owned(), format))
            {
                continue;
            }
            fs::remove_file(path)?;
            removed += 1;
        }
        Ok(removed)
    }
}
