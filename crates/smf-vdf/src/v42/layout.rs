use std::{borrow::Cow, ops::Range};

use serde::Serialize;

use crate::{
    AppInfoVersion, MAGIC_V42, VdfError, binary::write_string, error::size32, reader::Reader,
};

pub(super) const HEADER_SIZE: usize = 44;
pub(super) const SHA1_SIZE: usize = 20;

pub(super) struct EncodedApp<'a> {
    pub appid: u32,
    pub raw_meta: &'a [u8],
    pub sha1: [u8; SHA1_SIZE],
    pub payload: Cow<'a, [u8]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ShardHeader {
    pub magic: u32,
    pub universe: u32,
    pub shard_index: u32,
    pub shard_count: u32,
    pub app_count: u32,
    pub index_size: u32,
    pub string_count: u32,
    pub string_table_size: u32,
    pub data_size: u32,
    pub index_and_strings_crc32: u32,
    pub header_crc32: u32,
}

impl ShardHeader {
    pub(super) fn read(bytes: &[u8], file_len: u64) -> Result<Self, VdfError> {
        let mut reader = Reader(bytes);
        let magic = reader.u32()?;
        match AppInfoVersion::from_magic(magic) {
            AppInfoVersion::V42 => {}
            AppInfoVersion::Unknown(_) => return Err(VdfError::InvalidMagic(magic)),
            version => return Err(VdfError::UnsupportedVersion { version }),
        }
        let header = Self {
            magic,
            universe: reader.u32()?,
            shard_index: reader.u32()?,
            shard_count: reader.u32()?,
            app_count: reader.u32()?,
            index_size: reader.u32()?,
            string_count: reader.u32()?,
            string_table_size: reader.u32()?,
            data_size: reader.u32()?,
            index_and_strings_crc32: reader.u32()?,
            header_crc32: reader.u32()?,
        };
        if crc32fast::hash(&bytes[..40]) != header.header_crc32 {
            return Err(VdfError::HeaderCrcMismatch);
        }
        let expected = HEADER_SIZE as u64
            + u64::from(header.index_size)
            + u64::from(header.string_table_size)
            + u64::from(header.data_size);
        if file_len != expected {
            return Err(VdfError::InvalidShard("file size does not match header"));
        }
        if header.shard_index > 255 || header.shard_index >= header.shard_count {
            return Err(VdfError::InvalidShard("shard index out of range"));
        }
        if header.app_count > header.index_size / 16
            || header.string_count > header.string_table_size
        {
            return Err(VdfError::InvalidShard("impossible app or string count"));
        }
        Ok(header)
    }

    pub(super) fn check_shard(&self, shard: u8) -> Result<(), VdfError> {
        if self.shard_index != u32::from(shard) {
            return Err(VdfError::InvalidShard(
                "shard index does not match file name",
            ));
        }
        Ok(())
    }

    pub(super) fn assemble(
        &self,
        apps: &[EncodedApp<'_>],
        original_keys: &[String],
        new_keys: &[String],
    ) -> Result<Vec<u8>, VdfError> {
        let mut out = vec![0; HEADER_SIZE];
        let mut data_size = 0u32;
        for app in apps {
            let size = size32(SHA1_SIZE + app.payload.len())?;
            for field in [app.appid, data_size, size, size32(app.raw_meta.len())?] {
                out.extend_from_slice(&field.to_le_bytes());
            }
            out.extend_from_slice(app.raw_meta);
            data_size = data_size.checked_add(size).ok_or(VdfError::SizeOverflow)?;
        }
        let index_size = size32(out.len() - HEADER_SIZE)?;
        let string_count = size32(original_keys.len() + new_keys.len())?;
        let table_start = out.len();
        for key in original_keys.iter().chain(new_keys) {
            write_string(&mut out, key.as_bytes())?;
        }
        let string_table_size = size32(out.len() - table_start)?;
        let index_and_strings_crc32 = crc32fast::hash(&out[HEADER_SIZE..]);
        let fields = [
            MAGIC_V42,
            self.universe,
            self.shard_index,
            self.shard_count,
            size32(apps.len())?,
            index_size,
            string_count,
            string_table_size,
            data_size,
            index_and_strings_crc32,
        ];
        for (slot, field) in out[..40].chunks_exact_mut(4).zip(fields) {
            slot.copy_from_slice(&field.to_le_bytes());
        }
        let header_crc32 = crc32fast::hash(&out[..40]);
        out[40..HEADER_SIZE].copy_from_slice(&header_crc32.to_le_bytes());
        out.try_reserve_exact(data_size as usize)?;
        for app in apps {
            out.extend_from_slice(&app.sha1);
            out.extend_from_slice(&app.payload);
        }
        Ok(out)
    }
}

pub(super) struct IndexEntry<'a> {
    pub appid: u32,
    pub blob: Range<usize>,
    pub raw_meta: &'a [u8],
}

pub(super) fn read_index<'a>(
    bytes: &'a [u8],
    header: &ShardHeader,
) -> Result<Vec<IndexEntry<'a>>, VdfError> {
    let mut input = Reader(bytes);
    let mut entries = Vec::new();
    let mut last_id = None;
    for _ in 0..header.app_count {
        let appid = input.u32()?;
        if last_id.is_some_and(|prev| appid <= prev) {
            return Err(VdfError::InvalidShard(
                "app IDs must be strictly increasing",
            ));
        }
        last_id = Some(appid);
        let offset = input.u32()?;
        let size = input.u32()?;
        let end = offset
            .checked_add(size)
            .filter(|&end| end <= header.data_size && size >= SHA1_SIZE as u32)
            .ok_or(VdfError::InvalidDataRange { appid })?;
        let meta_size = input.u32()?;
        entries.push(IndexEntry {
            appid,
            blob: offset as usize..end as usize,
            raw_meta: input.take(meta_size as usize)?,
        });
    }
    input.finish()?;
    Ok(entries)
}

// Offsets are relative to the data block. Validate before copying any payloads,
// so repeated references cannot expand a small input into many large blobs.
pub(super) fn is_packed(entries: &[IndexEntry<'_>], data_len: usize) -> Result<bool, VdfError> {
    let mut next = 0;
    for entry in entries {
        if entry.blob.start != next {
            let mut ranges: Vec<_> = entries.iter().map(|e| &e.blob).collect();
            ranges.sort_unstable_by_key(|r| r.start);
            if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
                return Err(VdfError::InvalidShard("overlapping app data"));
            }
            return Ok(false);
        }
        next = entry.blob.end;
    }
    Ok(next == data_len)
}
