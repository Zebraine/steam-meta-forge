mod layout;
mod store;

use std::{borrow::Cow, str};

use serde::Serialize;

use crate::{
    KeyEncoding, VdfError, VdfMap,
    binary::{self, Encoder, sha1},
    reader::Reader,
};
pub use layout::ShardHeader;
use layout::{EncodedApp, HEADER_SIZE, SHA1_SIZE, is_packed, read_index};
pub use store::V42Store;

pub fn shard_index_for_app(appid: u32) -> u8 {
    let mut h = appid;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    (h & 0xFF) as u8
}

pub fn shard_filename(shard: u8) -> String {
    format!("appinfo_{shard:02x}.vdf")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppPayload {
    Raw(Vec<u8>),
    Modified(VdfMap),
}

impl AppPayload {
    pub(crate) fn decode(
        &self,
        encoding: KeyEncoding,
        strings: &[String],
    ) -> Result<Cow<'_, VdfMap>, VdfError> {
        match self {
            Self::Raw(bytes) => binary::decode(bytes, encoding, strings).map(Cow::Owned),
            Self::Modified(map) => Ok(Cow::Borrowed(map)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardAppEntry {
    pub appid: u32,
    pub raw_meta: Vec<u8>,
    // The input digest stays available until the serialized shard is reloaded.
    pub binary_vdf_sha1: [u8; SHA1_SIZE],
    pub payload: AppPayload,
}

pub use ShardAppEntry as AppEntry;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppEntryInfo {
    pub appid: u32,
    pub change_number: Option<u32>,
    pub last_updated: Option<u32>,
    pub access_token: Option<u64>,
    pub binary_vdf_sha1: [u8; SHA1_SIZE],
}

impl ShardAppEntry {
    fn meta_prefix(&self) -> Option<&[u8]> {
        self.raw_meta.get(..16)
    }

    pub fn change_number(&self) -> Option<u32> {
        Some(u32::from_le_bytes(
            self.meta_prefix()?[..4].try_into().ok()?,
        ))
    }

    pub fn last_updated(&self) -> Option<u32> {
        Some(u32::from_le_bytes(
            self.meta_prefix()?[4..8].try_into().ok()?,
        ))
    }

    pub fn access_token(&self) -> Option<u64> {
        Some(u64::from_le_bytes(
            self.meta_prefix()?[8..].try_into().ok()?,
        ))
    }

    pub fn info(&self) -> AppEntryInfo {
        AppEntryInfo {
            appid: self.appid,
            change_number: self.change_number(),
            last_updated: self.last_updated(),
            access_token: self.access_token(),
            binary_vdf_sha1: self.binary_vdf_sha1,
        }
    }

    pub(crate) fn decode(&self, strings: &[String]) -> Result<Cow<'_, VdfMap>, VdfError> {
        self.payload.decode(KeyEncoding::StringTable, strings)
    }
}

#[derive(Debug, Clone)]
pub struct Shard {
    header: ShardHeader,
    strings: Vec<String>,
    entries: Vec<ShardAppEntry>,
    // Only unusual layouts with gaps or out-of-order blobs need this fallback.
    original_nonpacked: Option<Vec<u8>>,
}

impl Shard {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, VdfError> {
        let header = ShardHeader::read(bytes, bytes.len() as u64)?;
        let mut sections = Reader(&bytes[HEADER_SIZE..]);
        let index = sections.take(header.index_size as usize)?;
        let table = sections.take(header.string_table_size as usize)?;
        let data = sections.take(header.data_size as usize)?;
        let data_start = bytes.len() - data.len();
        if crc32fast::hash(&bytes[HEADER_SIZE..data_start]) != header.index_and_strings_crc32 {
            return Err(VdfError::IndexAndStringsCrcMismatch);
        }

        let records = read_index(index, &header)?;
        let packed = is_packed(&records, data.len())?;
        let mut table = Reader(table);
        let mut strings = Vec::new();
        for _ in 0..header.string_count {
            strings.push(str::from_utf8(table.c_string()?)?.to_owned());
        }
        table.finish()?;

        let mut entries = Vec::with_capacity(records.len());
        for record in records {
            let mut blob = Reader(&data[record.blob]);
            let binary_vdf_sha1 = blob.array()?;
            let payload = blob.0;
            if sha1(payload) != binary_vdf_sha1 {
                return Err(VdfError::Sha1Mismatch {
                    appid: record.appid,
                });
            }
            entries.push(ShardAppEntry {
                appid: record.appid,
                raw_meta: record.raw_meta.to_vec(),
                binary_vdf_sha1,
                payload: AppPayload::Raw(payload.to_vec()),
            });
        }
        Ok(Self {
            header,
            strings,
            entries,
            original_nonpacked: (!packed).then(|| bytes.to_vec()),
        })
    }

    pub fn header(&self) -> &ShardHeader {
        &self.header
    }

    pub fn string_table(&self) -> &[String] {
        &self.strings
    }

    pub fn entries(&self) -> &[ShardAppEntry] {
        &self.entries
    }

    pub fn app(&self, appid: u32) -> Option<&ShardAppEntry> {
        let pos = self
            .entries
            .binary_search_by_key(&appid, |app| app.appid)
            .ok()?;
        Some(&self.entries[pos])
    }

    pub fn parse_app(&self, appid: u32) -> Result<Option<VdfMap>, VdfError> {
        self.app(appid)
            .map(|entry| entry.decode(&self.strings).map(Cow::into_owned))
            .transpose()
    }

    pub fn set_app_vdf(&mut self, appid: u32, vdf: VdfMap) -> Result<(), VdfError> {
        let pos = self
            .entries
            .binary_search_by_key(&appid, |app| app.appid)
            .map_err(|_| VdfError::AppNotFound { appid })?;
        self.entries[pos].payload = AppPayload::Modified(vdf);
        self.original_nonpacked = None;
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, VdfError> {
        if let Some(bytes) = &self.original_nonpacked {
            return Ok(bytes.clone());
        }
        self.serialize(false)
    }

    pub fn compact_to_bytes(&self) -> Result<Vec<u8>, VdfError> {
        self.serialize(true)
    }

    fn serialize(&self, compact: bool) -> Result<Vec<u8>, VdfError> {
        let original_keys: &[String] = if compact { &[] } else { &self.strings };
        let mut encoder = Encoder::with_table(original_keys);
        let mut apps = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let (sha1, payload) = match &entry.payload {
                AppPayload::Raw(bytes) if !compact => {
                    (entry.binary_vdf_sha1, Cow::Borrowed(bytes.as_slice()))
                }
                _ => {
                    let map = entry.decode(&self.strings)?;
                    let bytes = encoder.encode_map(&map)?;
                    (sha1(&bytes), Cow::Owned(bytes))
                }
            };
            apps.push(EncodedApp {
                appid: entry.appid,
                raw_meta: &entry.raw_meta,
                sha1,
                payload,
            });
        }
        self.header
            .assemble(&apps, original_keys, &encoder.new_keys)
    }
}
