use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufRead, Cursor, Read},
    path::{Path, PathBuf},
};

use image::{
    ImageDecoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage,
    codecs::jpeg::JpegEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use sha2::{Digest, Sha256};

use super::{ArtworkFormat, ArtworkPatch, ArtworkSlot};
use crate::{CoreError, atomic_write};

pub(crate) const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DIMENSION: u32 = 16384;
const MAX_ALLOC: u64 = 256 * 1024 * 1024;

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

fn image_reader(bytes: &[u8], format: ImageFormat) -> ImageReader<Cursor<&[u8]>> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    reader
}

fn validate_png(bytes: &[u8]) -> Result<(), CoreError> {
    let invalid = || CoreError::InvalidArtwork("invalid or truncated PNG chunk".into());
    let mut chunks = bytes
        .strip_prefix(b"\x89PNG\r\n\x1a\n")
        .ok_or_else(invalid)?;
    let mut first = true;
    let mut idat_bytes = 0;
    let mut ended_idat = false;
    loop {
        let (length, chunk) = chunks.split_first_chunk::<4>().ok_or_else(invalid)?;
        let len = u32::from_be_bytes(*length) as usize;
        // The CRC covers the four-byte type and the payload, excluding the length.
        let end = len.checked_add(4).ok_or_else(invalid)?;
        let (body, rest) = chunk.split_at_checked(end).ok_or_else(invalid)?;
        let (crc, rest) = rest.split_first_chunk::<4>().ok_or_else(invalid)?;
        if crc32fast::hash(body) != u32::from_be_bytes(*crc) {
            return Err(CoreError::InvalidArtwork("PNG chunk CRC mismatch".into()));
        }
        let kind = &body[..4];
        if !kind.iter().all(u8::is_ascii_alphabetic) {
            return Err(invalid());
        }
        match kind {
            b"IHDR" if first && len == 13 => {}
            _ if first => return Err(invalid()),
            b"PLTE" if idat_bytes == 0 => {}
            b"IDAT" if ended_idat => return Err(invalid()),
            b"IDAT" => idat_bytes += len,
            // A zlib stream contains at least a header, a block and an Adler-32.
            b"IEND" if len == 0 && idat_bytes >= 8 && rest.is_empty() => return Ok(()),
            _ if kind[0].is_ascii_lowercase() => ended_idat = idat_bytes > 0,
            _ => return Err(invalid()),
        }
        first = false;
        chunks = rest;
    }
}

fn validate_jpeg(bytes: &[u8]) -> Result<(), CoreError> {
    let invalid = || CoreError::InvalidArtwork("invalid or truncated JPEG marker".into());
    let mut rest = bytes.strip_prefix(&[0xff, 0xd8]).ok_or_else(invalid)?;
    let mut in_scan = false;
    let mut saw_data = false;
    loop {
        if in_scan {
            // Skip entropy data in bulk. FF00 and restart markers continue the scan.
            saw_data |= rest.skip_until(0xff)? > 1;
        } else {
            rest = rest.strip_prefix(&[0xff]).ok_or_else(invalid)?;
        }
        while let Some(next) = rest.strip_prefix(&[0xff]) {
            rest = next;
        }
        let (&marker, next) = rest.split_first().ok_or_else(invalid)?;
        rest = next;
        match marker {
            0x00 if in_scan => {
                saw_data = true;
                continue;
            }
            0xd0..=0xd7 if in_scan => continue,
            0xd9 if saw_data => return Ok(()),
            0x01 => continue, // Standalone TEM marker
            0xc0..=0xcf | 0xda..=0xfe => {}
            _ => return Err(invalid()),
        }
        // Segment lengths include the length field, but exclude the marker.
        let len = u16::from_be_bytes(*rest.first_chunk().ok_or_else(invalid)?) as usize;
        if len < 2 || (in_scan && !saw_data) {
            return Err(invalid());
        }
        let (segment, next) = rest.split_at_checked(len).ok_or_else(invalid)?;
        in_scan = marker == 0xda; // SOS, possibly one of several progressive scans
        if in_scan {
            if len < 8 || len != 6 + 2 * usize::from(segment[2]) {
                return Err(invalid());
            }
            saw_data = false;
        }
        rest = next;
    }
}

fn passthrough_format(bytes: &[u8], format: ImageFormat) -> Result<ArtworkFormat, CoreError> {
    match format {
        ImageFormat::Png => {
            validate_png(bytes)?;
            Ok(ArtworkFormat::Png)
        }
        ImageFormat::Jpeg => {
            validate_jpeg(bytes)?;
            Ok(ArtworkFormat::Jpg)
        }
        _ => Err(CoreError::InvalidArtwork("expected PNG or JPEG".into())),
    }
}

pub(crate) fn verify_image(
    bytes: &[u8],
    hash: &str,
    format: ArtworkFormat,
) -> Result<(u32, u32), CoreError> {
    check_size(bytes.len() as u64)?;
    if digest(bytes) != hash {
        return Err(CoreError::InvalidArtwork(format!(
            "SHA-256 mismatch for {hash}"
        )));
    }
    let actual = image::guess_format(bytes)?;
    if passthrough_format(bytes, actual)? != format {
        return Err(CoreError::InvalidArtwork(format!(
            "format mismatch for {hash}"
        )));
    }
    // Bundles cross a trust boundary. Also decode their compressed pixel data.
    let image = image_reader(bytes, actual).decode()?;
    if image.width() == 0 || image.height() == 0 {
        return Err(CoreError::InvalidArtwork("empty image".into()));
    }
    Ok((image.width(), image.height()))
}

fn encode_icon(image: image::DynamicImage, output: &mut Vec<u8>) -> Result<(), CoreError> {
    let (width, height) = (image.width(), image.height());
    if u64::from(width) * u64::from(height) * 4 > MAX_ALLOC {
        return Err(CoreError::InvalidArtwork(
            "decoded icon exceeds 256 MiB limit".into(),
        ));
    }
    let rgb = if image.color().has_alpha() {
        let rgba = image.into_rgba8();
        RgbImage::from_fn(width, height, |x, y| {
            let [r, g, b, a] = rgba.get_pixel(x, y).0;
            let alpha = u16::from(a);
            let blend = |channel: u8, background: u16| {
                ((u16::from(channel) * alpha + background * (255 - alpha) + 127) / 255) as u8
            };
            Rgb([blend(r, 0x1b), blend(g, 0x28), blend(b, 0x38)])
        })
    } else {
        image.into_rgb8()
    };
    JpegEncoder::new_with_quality(output, 92).encode_image(&rgb)?;
    Ok(())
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

    pub fn ingest_file_for_slot(
        &self,
        slot: ArtworkSlot,
        source_path: &Path,
    ) -> Result<ArtworkPatch, CoreError> {
        self.ingest_bytes_for_slot(slot, &read_image(source_path)?)
    }

    pub fn ingest_bytes(&self, bytes: &[u8]) -> Result<ArtworkPatch, CoreError> {
        self.ingest_bytes_for_slot(ArtworkSlot::Capsule, bytes)
    }

    pub fn ingest_bytes_for_slot(
        &self,
        slot: ArtworkSlot,
        bytes: &[u8],
    ) -> Result<ArtworkPatch, CoreError> {
        check_size(bytes.len() as u64)?;
        let format = image::guess_format(bytes)?;
        let reader = image_reader(bytes, format);
        let mut encoded = Vec::new();
        let (format, stored, width, height) = match format {
            ImageFormat::Png | ImageFormat::Jpeg
                if slot.is_grid() || format == ImageFormat::Jpeg =>
            {
                let (width, height) = reader.into_dimensions()?;
                // into_dimensions checks the side limits but skips decode's allocation
                // check. Only very large images can exceed it, even at 8 bytes/pixel.
                if u64::from(width) * u64::from(height) * 8 > MAX_ALLOC
                    && image_reader(bytes, format).into_decoder()?.total_bytes() > MAX_ALLOC
                {
                    return Err(CoreError::InvalidArtwork(
                        "decoded image exceeds 256 MiB limit".into(),
                    ));
                }
                (passthrough_format(bytes, format)?, bytes, width, height)
            }
            ImageFormat::Png | ImageFormat::WebP | ImageFormat::Bmp | ImageFormat::Gif => {
                let image = reader.decode()?;
                let (width, height) = (image.width(), image.height());
                let format = if slot.is_icon() {
                    encode_icon(image, &mut encoded)?;
                    ArtworkFormat::Jpg
                } else {
                    image.write_with_encoder(PngEncoder::new_with_quality(
                        &mut encoded,
                        CompressionType::Fast,
                        FilterType::Sub,
                    ))?;
                    ArtworkFormat::Png
                };
                check_size(encoded.len() as u64)?;
                (format, encoded.as_slice(), width, height)
            }
            _ => {
                return Err(CoreError::InvalidArtwork(
                    "expected PNG, JPEG, WebP, BMP or GIF".into(),
                ));
            }
        };
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidArtwork("empty image".into()));
        }
        let sha256 = digest(stored);
        self.write_verified(&sha256, format, stored)?;
        Ok(ArtworkPatch::Set {
            sha256,
            format,
            width,
            height,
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

    // Preview only. Writes and exports must still verify the file contents.
    pub fn existing_asset_path(
        &self,
        sha256: &str,
        format: ArtworkFormat,
    ) -> Result<PathBuf, CoreError> {
        self.check_root()?;
        let path = self.asset_path(sha256, format)?;
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => check_size(meta.len())?,
            _ => {
                return Err(CoreError::InvalidArtwork(format!(
                    "missing or unsafe managed asset {}",
                    path.display()
                )));
            }
        }
        Ok(path)
    }

    pub(crate) fn verified_bytes(
        &self,
        hash: &str,
        format: ArtworkFormat,
    ) -> Result<Vec<u8>, CoreError> {
        let path = self.existing_asset_path(hash, format)?;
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
