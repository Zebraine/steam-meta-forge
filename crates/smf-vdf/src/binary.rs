use std::{borrow::Cow, collections::HashMap, str};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::{VdfError, error::size32, reader::Reader};

pub const MAX_DEPTH: usize = 128;
const END: u8 = 0x08;
const ALT_END: u8 = 0x0B;

pub(crate) fn sha1(bytes: &[u8]) -> [u8; 20] {
    Sha1::digest(bytes).into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEncoding {
    StringTable,
    Inline,
}

// Keep duplicate keys in input order. Named lookups always select the first one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VdfMap(Vec<(String, VdfValue)>);

impl VdfMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[(String, VdfValue)] {
        &self.0
    }

    pub fn entries_mut(&mut self) -> &mut Vec<(String, VdfValue)> {
        &mut self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&VdfValue> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut VdfValue> {
        self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_ignore_ascii_case(&self, key: &str) -> Option<&VdfValue> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    pub fn set(&mut self, key: impl Into<String>, value: VdfValue) {
        let key = key.into();
        if let Some(existing) = self.get_mut(&key) {
            *existing = value;
        } else {
            self.0.push((key, value));
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<VdfValue> {
        let pos = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(pos).1)
    }

    pub fn get_path(&self, path: &[&str]) -> Option<&VdfValue> {
        let (key, parents) = path.split_last()?;
        parents
            .iter()
            .try_fold(self, |map, k| map.get(k)?.as_map())?
            .get(key)
    }

    fn parent_mut(&mut self, parents: &[&str]) -> Option<&mut Self> {
        parents
            .iter()
            .try_fold(self, |map, k| map.get_mut(k)?.as_map_mut())
    }

    pub fn get_path_mut(&mut self, path: &[&str]) -> Option<&mut VdfValue> {
        let (key, parents) = path.split_last()?;
        self.parent_mut(parents)?.get_mut(key)
    }

    pub fn set_path(&mut self, path: &[&str], value: VdfValue) -> Result<(), VdfError> {
        let (&key, parents) = path.split_last().ok_or(VdfError::EmptyPath)?;
        if parents.len() > MAX_DEPTH {
            return Err(VdfError::DepthLimitExceeded);
        }
        let mut map = self;
        for &parent in parents {
            let pos = map
                .0
                .iter()
                .position(|(k, _)| k == parent)
                .unwrap_or_else(|| {
                    map.0.push((parent.into(), VdfValue::Map(Self::new())));
                    map.0.len() - 1
                });
            map = map.0[pos]
                .1
                .as_map_mut()
                .ok_or_else(|| VdfError::ExpectedMap { key: parent.into() })?;
        }
        map.set(key, value);
        Ok(())
    }

    pub fn remove_path(&mut self, path: &[&str]) -> Option<VdfValue> {
        let (key, parents) = path.split_last()?;
        self.parent_mut(parents)?.remove(key)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum VdfValue {
    Map(VdfMap),
    String(String),
    RawString(Vec<u8>),
    Int32(i32),
    Float32(f32),
    Pointer(u32),
    WideString(Vec<u16>),
    Color([u8; 4]),
    Uint64(u64),
}

// Binary equality distinguishes signed zeros and preserves every NaN payload.
impl PartialEq for VdfValue {
    fn eq(&self, other: &Self) -> bool {
        use VdfValue::*;
        match (self, other) {
            (Map(a), Map(b)) => a == b,
            (String(a), String(b)) => a == b,
            (RawString(a), RawString(b)) => a == b,
            (Int32(a), Int32(b)) => a == b,
            (Float32(a), Float32(b)) => a.to_bits() == b.to_bits(),
            (Pointer(a), Pointer(b)) => a == b,
            (WideString(a), WideString(b)) => a == b,
            (Color(a), Color(b)) => a == b,
            (Uint64(a), Uint64(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for VdfValue {}

impl VdfValue {
    pub fn as_map(&self) -> Option<&VdfMap> {
        match self {
            Self::Map(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_map_mut(&mut self) -> Option<&mut VdfMap> {
        match self {
            Self::Map(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int32(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Uint64(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match self {
            Self::Float32(v) => Some(*v),
            _ => None,
        }
    }

    fn tag(&self) -> u8 {
        match self {
            Self::Map(_) => 0,
            Self::String(_) | Self::RawString(_) => 1,
            Self::Int32(_) => 2,
            Self::Float32(_) => 3,
            Self::Pointer(_) => 4,
            Self::WideString(_) => 5,
            Self::Color(_) => 6,
            Self::Uint64(_) => 7,
        }
    }
}

pub fn decode(bytes: &[u8], encoding: KeyEncoding, strings: &[String]) -> Result<VdfMap, VdfError> {
    let mut input = Reader(bytes);
    let map = read_map(&mut input, encoding, strings, 0)?;
    input.finish()?;
    Ok(map)
}

fn read_map(
    input: &mut Reader<'_>,
    encoding: KeyEncoding,
    strings: &[String],
    depth: usize,
) -> Result<VdfMap, VdfError> {
    if depth > MAX_DEPTH {
        return Err(VdfError::DepthLimitExceeded);
    }
    let mut map = VdfMap::new();
    loop {
        let [tag] = input.array()?;
        match tag {
            END | ALT_END => return Ok(map),
            0..=7 => {}
            _ => return Err(VdfError::UnknownType(tag)),
        }
        let key = match encoding {
            KeyEncoding::StringTable => {
                let index = input.u32()?;
                strings
                    .get(index as usize)
                    .ok_or(VdfError::InvalidStringIndex(index))?
                    .clone()
            }
            KeyEncoding::Inline => str::from_utf8(input.c_string()?)?.to_owned(),
        };
        let value = match tag {
            0 => VdfValue::Map(read_map(input, encoding, strings, depth + 1)?),
            1 => {
                let bytes = input.c_string()?;
                match str::from_utf8(bytes) {
                    Ok(s) => VdfValue::String(s.to_owned()),
                    Err(_) => VdfValue::RawString(bytes.to_vec()),
                }
            }
            2 => VdfValue::Int32(i32::from_le_bytes(input.array()?)),
            3 => VdfValue::Float32(f32::from_le_bytes(input.array()?)),
            4 => VdfValue::Pointer(input.u32()?),
            5 => {
                let mut units = Vec::new();
                loop {
                    let unit = u16::from_le_bytes(input.array()?);
                    if unit == 0 {
                        break;
                    }
                    units.push(unit);
                }
                VdfValue::WideString(units)
            }
            6 => VdfValue::Color(input.array()?),
            7 => VdfValue::Uint64(u64::from_le_bytes(input.array()?)),
            _ => unreachable!(),
        };
        map.0.push((key, value));
    }
}

// Append only new keys, committing changes to the caller's table on success.
pub fn encode(
    map: &VdfMap,
    encoding: KeyEncoding,
    strings: &mut Vec<String>,
) -> Result<Vec<u8>, VdfError> {
    let mut encoder = match encoding {
        KeyEncoding::Inline => Encoder::default(),
        KeyEncoding::StringTable => Encoder::with_table(strings),
    };
    let bytes = encoder.encode_map(map)?;
    strings.extend(encoder.new_keys);
    Ok(bytes)
}

// Reuse the same key index across all modified apps in a shard.
#[derive(Default)]
pub(crate) struct Encoder<'a> {
    original: Option<&'a [String]>,
    indices: HashMap<Cow<'a, str>, u32>,
    pub new_keys: Vec<String>,
}

impl<'a> Encoder<'a> {
    pub fn with_table(strings: &'a [String]) -> Self {
        Self {
            original: Some(strings),
            ..Self::default()
        }
    }

    pub fn encode_map(&mut self, map: &VdfMap) -> Result<Vec<u8>, VdfError> {
        let mut bytes = Vec::new();
        self.write_map(map, &mut bytes, 0)?;
        Ok(bytes)
    }

    fn write_key(&mut self, key: &str, bytes: &mut Vec<u8>) -> Result<(), VdfError> {
        let Some(original) = self.original else {
            return write_string(bytes, key.as_bytes());
        };
        // A pass-through shard never looks up keys and needs no hash table.
        if self.indices.is_empty() {
            self.indices.reserve(original.len());
            for (i, key) in original.iter().enumerate() {
                self.indices
                    .entry(key.as_str().into())
                    .or_insert(size32(i)?);
            }
        }
        if key.as_bytes().contains(&0) {
            return Err(VdfError::EmbeddedNul);
        }
        let index = if let Some(&index) = self.indices.get(key) {
            index
        } else {
            let index = size32(original.len() + self.new_keys.len())?;
            self.new_keys.push(key.to_owned());
            self.indices.insert(key.to_owned().into(), index);
            index
        };
        bytes.extend_from_slice(&index.to_le_bytes());
        Ok(())
    }

    fn write_map(
        &mut self,
        map: &VdfMap,
        bytes: &mut Vec<u8>,
        depth: usize,
    ) -> Result<(), VdfError> {
        if depth > MAX_DEPTH {
            return Err(VdfError::DepthLimitExceeded);
        }
        for (key, value) in map.entries() {
            bytes.push(value.tag());
            self.write_key(key, bytes)?;
            match value {
                VdfValue::Map(child) => self.write_map(child, bytes, depth + 1)?,
                VdfValue::String(s) => write_string(bytes, s.as_bytes())?,
                VdfValue::RawString(s) => write_string(bytes, s)?,
                VdfValue::Int32(v) => bytes.extend_from_slice(&v.to_le_bytes()),
                VdfValue::Float32(v) => bytes.extend_from_slice(&v.to_le_bytes()),
                VdfValue::Pointer(v) => bytes.extend_from_slice(&v.to_le_bytes()),
                VdfValue::WideString(units) => {
                    for &unit in units {
                        if unit == 0 {
                            return Err(VdfError::EmbeddedNul);
                        }
                        bytes.extend_from_slice(&unit.to_le_bytes());
                    }
                    bytes.extend_from_slice(&[0, 0]);
                }
                VdfValue::Color(v) => bytes.extend_from_slice(v),
                VdfValue::Uint64(v) => bytes.extend_from_slice(&v.to_le_bytes()),
            }
        }
        bytes.push(END);
        Ok(())
    }
}

pub(crate) fn write_string(bytes: &mut Vec<u8>, string: &[u8]) -> Result<(), VdfError> {
    if string.contains(&0) {
        return Err(VdfError::EmbeddedNul);
    }
    bytes.extend_from_slice(string);
    bytes.push(0);
    Ok(())
}
