use std::{
    borrow::Cow,
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader, Cursor, Read, Seek},
    ops::Range,
    path::{Path, PathBuf},
    str,
};

use serde::Serialize;

use crate::{
    AppEntryInfo, AppInfoVersion, AppPayload, KeyEncoding, MAGIC_V40, MAGIC_V41, VdfError, VdfMap,
    binary::{Encoder, sha1, write_string},
    error::size32,
    reader::Reader,
};

const ENTRY_HEADER_SIZE: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct MonolithicHeader {
    pub version: AppInfoVersion,
    pub universe: u32,
    pub string_table_offset: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonolithicAppEntry {
    pub appid: u32,
    pub info_state: u32,
    pub last_updated: u32,
    pub pics_token: u64,
    pub text_vdf_sha1: [u8; 20],
    pub change_number: u32,
    pub binary_vdf_sha1: [u8; 20],
    pub payload: AppPayload,
}

impl MonolithicAppEntry {
    fn read(appid: u32, bytes: &[u8]) -> Result<Self, VdfError> {
        let mut input = Reader(bytes);
        let info_state = input.u32()?;
        let last_updated = input.u32()?;
        let pics_token = u64::from_le_bytes(input.array()?);
        let text_vdf_sha1 = input.array()?;
        let change_number = input.u32()?;
        let binary_vdf_sha1 = input.array()?;
        if sha1(input.0) != binary_vdf_sha1 {
            return Err(VdfError::Sha1Mismatch { appid });
        }
        Ok(Self {
            appid,
            info_state,
            last_updated,
            pics_token,
            text_vdf_sha1,
            change_number,
            binary_vdf_sha1,
            payload: AppPayload::Raw(input.0.to_vec()),
        })
    }

    pub fn info(&self) -> AppEntryInfo {
        AppEntryInfo {
            appid: self.appid,
            change_number: Some(self.change_number),
            last_updated: Some(self.last_updated),
            access_token: Some(self.pics_token),
            binary_vdf_sha1: self.binary_vdf_sha1,
        }
    }
}

fn read_array<const N: usize>(input: &mut impl Read) -> Result<[u8; N], VdfError> {
    let mut bytes = [0; N];
    match input.read_exact(&mut bytes) {
        Ok(()) => Ok(bytes),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Err(VdfError::Truncated),
        Err(e) => Err(e.into()),
    }
}

fn read_version(input: &mut impl Read) -> Result<AppInfoVersion, VdfError> {
    let magic = u32::from_le_bytes(read_array(input)?);
    match AppInfoVersion::from_magic(magic) {
        version @ (AppInfoVersion::V40 | AppInfoVersion::V41) => Ok(version),
        AppInfoVersion::Unknown(_) => Err(VdfError::InvalidMagic(magic)),
        version => Err(VdfError::UnsupportedVersion { version }),
    }
}

// A cursor over loaded bytes and the on-disk ID scan use the same range checks.
// Track the position locally so buffered skips don't need a seek syscall per app.
fn scan_entries(
    mut input: impl Read + Seek,
    file_len: u64,
    mut visit: impl FnMut(u32, Range<u64>) -> Result<(), VdfError>,
) -> Result<(MonolithicHeader, u64), VdfError> {
    let version = read_version(&mut input)?;
    let universe = u32::from_le_bytes(read_array(&mut input)?);
    let mut pos = 8;
    let string_table_offset = if version == AppInfoVersion::V41 {
        let offset = i64::from_le_bytes(read_array(&mut input)?);
        pos = 16;
        // Leave space for the terminating AppID and the table's string count.
        if offset < 20 || offset as u64 + 4 > file_len {
            return Err(VdfError::InvalidMonolithic("invalid string table offset"));
        }
        Some(offset as u64)
    } else {
        None
    };
    let header = MonolithicHeader {
        version,
        universe,
        string_table_offset,
    };
    let end = string_table_offset.unwrap_or(file_len);
    loop {
        if end.saturating_sub(pos) < 4 {
            return Err(VdfError::InvalidMonolithic("missing AppID terminator"));
        }
        let appid = u32::from_le_bytes(read_array(&mut input)?);
        pos += 4;
        if appid == 0 {
            if string_table_offset.is_none() && pos != end {
                return Err(VdfError::TrailingBytes((end - pos) as usize));
            }
            return Ok((header, pos));
        }
        if end - pos < 4 {
            return Err(VdfError::Truncated);
        }
        let size = u32::from_le_bytes(read_array(&mut input)?);
        pos += 4;
        // Even the last record must leave room for the zero AppID.
        if size < ENTRY_HEADER_SIZE || u64::from(size) + 4 > end - pos {
            return Err(VdfError::InvalidDataRange { appid });
        }
        let next = pos + u64::from(size);
        visit(appid, pos..next)?;
        input.seek_relative(i64::from(size))?;
        pos = next;
    }
}

#[derive(Clone, Debug)]
pub struct MonolithicAppInfo {
    header: MonolithicHeader,
    entries: Vec<MonolithicAppEntry>,
    // AppIDs need not be sorted. Keep file order separate from the lookup index.
    positions: HashMap<u32, usize>,
    table_padding: Vec<u8>,
    strings: Vec<String>,
}

impl MonolithicAppInfo {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, VdfError> {
        let mut entries = Vec::new();
        let mut positions = HashMap::new();
        let (header, entries_end) =
            scan_entries(Cursor::new(bytes), bytes.len() as u64, |appid, range| {
                if positions.insert(appid, entries.len()).is_some() {
                    return Err(VdfError::DuplicateAppId { appid });
                }
                let data = &bytes[range.start as usize..range.end as usize];
                entries.push(MonolithicAppEntry::read(appid, data)?);
                Ok(())
            })?;

        let mut strings = Vec::new();
        let mut table_padding = Vec::new();
        if let Some(offset) = header.string_table_offset {
            // A nonstandard gap before the absolute table offset is opaque.
            table_padding.extend_from_slice(&bytes[entries_end as usize..offset as usize]);
            let mut table = Reader(&bytes[offset as usize..]);
            for _ in 0..table.u32()? {
                strings.push(str::from_utf8(table.c_string()?)?.to_owned());
            }
            table.finish()?;
        }
        Ok(Self {
            header,
            entries,
            positions,
            table_padding,
            strings,
        })
    }

    pub fn header(&self) -> &MonolithicHeader {
        &self.header
    }

    pub fn version(&self) -> AppInfoVersion {
        self.header.version
    }

    pub fn string_table(&self) -> &[String] {
        &self.strings
    }

    pub fn entries(&self) -> &[MonolithicAppEntry] {
        &self.entries
    }

    pub fn app(&self, appid: u32) -> Option<&MonolithicAppEntry> {
        self.positions.get(&appid).map(|&pos| &self.entries[pos])
    }

    pub(crate) fn decode(&self, entry: &MonolithicAppEntry) -> Result<VdfMap, VdfError> {
        entry
            .payload
            .decode(self.encoding(), &self.strings)
            .map(Cow::into_owned)
    }

    fn encoding(&self) -> KeyEncoding {
        if self.header.string_table_offset.is_some() {
            KeyEncoding::StringTable
        } else {
            KeyEncoding::Inline
        }
    }

    pub fn parse_app(&self, appid: u32) -> Result<Option<VdfMap>, VdfError> {
        self.app(appid).map(|entry| self.decode(entry)).transpose()
    }

    pub fn set_app_vdf(&mut self, appid: u32, vdf: VdfMap) -> Result<(), VdfError> {
        let &pos = self
            .positions
            .get(&appid)
            .ok_or(VdfError::AppNotFound { appid })?;
        self.entries[pos].payload = AppPayload::Modified(vdf);
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, VdfError> {
        self.serialize(false)
    }

    pub fn compact_to_bytes(&self) -> Result<Vec<u8>, VdfError> {
        self.serialize(true)
    }

    fn serialize(&self, compact: bool) -> Result<Vec<u8>, VdfError> {
        let original_keys: &[String] = if compact { &[] } else { &self.strings };
        let encoding = self.encoding();
        let (magic, mut encoder) = match encoding {
            KeyEncoding::Inline => (MAGIC_V40, Encoder::default()),
            KeyEncoding::StringTable => (MAGIC_V41, Encoder::with_table(original_keys)),
        };
        let mut out = magic.to_le_bytes().to_vec();
        out.extend(self.header.universe.to_le_bytes());
        if encoding == KeyEncoding::StringTable {
            out.extend([0; 8]);
        }

        for entry in &self.entries {
            let (digest, payload) = match &entry.payload {
                AppPayload::Raw(bytes) if !compact => {
                    (entry.binary_vdf_sha1, Cow::Borrowed(bytes.as_slice()))
                }
                _ => {
                    let map = entry.payload.decode(encoding, &self.strings)?;
                    let bytes = encoder.encode_map(&map)?;
                    (sha1(&bytes), Cow::Owned(bytes))
                }
            };
            let size = size32(payload.len())?
                .checked_add(ENTRY_HEADER_SIZE)
                .ok_or(VdfError::SizeOverflow)?;
            out.extend(entry.appid.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend(entry.info_state.to_le_bytes());
            out.extend(entry.last_updated.to_le_bytes());
            out.extend(entry.pics_token.to_le_bytes());
            out.extend(entry.text_vdf_sha1);
            out.extend(entry.change_number.to_le_bytes());
            out.extend(digest);
            out.extend_from_slice(&payload);
        }
        out.extend(0u32.to_le_bytes());

        if encoding == KeyEncoding::StringTable {
            out.extend_from_slice(&self.table_padding);
            let offset = i64::try_from(out.len()).map_err(|_| VdfError::SizeOverflow)?;
            out[8..16].copy_from_slice(&offset.to_le_bytes());
            out.extend(size32(original_keys.len() + encoder.new_keys.len())?.to_le_bytes());
            for key in original_keys.iter().chain(&encoder.new_keys) {
                write_string(&mut out, key.as_bytes())?;
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Debug)]
pub struct MonolithicStore {
    path: PathBuf,
    version: AppInfoVersion,
}

impl MonolithicStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, VdfError> {
        let path = path.as_ref();
        let version = read_version(&mut File::open(path)?)?;
        Ok(Self {
            path: path.to_owned(),
            version,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn version(&self) -> AppInfoVersion {
        self.version
    }

    pub fn load(&self) -> Result<MonolithicAppInfo, VdfError> {
        MonolithicAppInfo::from_bytes(&fs::read(&self.path)?)
    }

    pub fn load_app(&self, appid: u32) -> Result<Option<(AppEntryInfo, VdfMap)>, VdfError> {
        let source = self.load()?;
        let Some(entry) = source.app(appid) else {
            return Ok(None);
        };
        Ok(Some((entry.info(), source.decode(entry)?)))
    }

    pub fn list_app_ids(&self) -> Result<Vec<u32>, VdfError> {
        let file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        let mut ids = Vec::new();
        scan_entries(BufReader::new(file), len, |appid, _| {
            ids.push(appid);
            Ok(())
        })?;
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }
}
