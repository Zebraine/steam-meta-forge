use smf_core::{PatchSet, PatchValue, VdfValue};
use smf_vdf::binary::MAX_DEPTH;

use super::prune;
use crate::i18n::Strings;

pub use self::{parse_raw_path as parse_vdf_path, parse_raw_value as parse_patch_value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RawValueType {
    #[default]
    String,
    Int32,
    Float32,
    Uint64,
    Pointer,
}

impl RawValueType {
    pub const ALL: [Self; 5] = [
        Self::String,
        Self::Int32,
        Self::Float32,
        Self::Uint64,
        Self::Pointer,
    ];

    pub fn for_leaf(value: &VdfValue) -> Option<(Self, String)> {
        Some(match value {
            VdfValue::String(s) => (Self::String, s.clone()),
            VdfValue::Int32(n) => (Self::Int32, n.to_string()),
            VdfValue::Float32(n) => (Self::Float32, n.to_string()),
            VdfValue::Uint64(n) => (Self::Uint64, n.to_string()),
            VdfValue::Pointer(n) => (Self::Pointer, n.to_string()),
            _ => return None,
        })
    }
}

pub fn parse_raw_path(s: &Strings, input: &str) -> Result<Vec<String>, String> {
    let path: Vec<String> = input.split('/').map(str::to_owned).collect();
    if path.iter().any(|p| p.trim().is_empty() || p.contains('\0')) {
        return Err(s.path_invalid.into());
    }
    if path.len() > MAX_DEPTH + 1 {
        return Err(if s.zh() {
            format!("路径最多可有 {} 段。", MAX_DEPTH + 1)
        } else {
            format!("Paths are limited to {} segments.", MAX_DEPTH + 1)
        });
    }
    Ok(path)
}

pub fn parse_raw_value(s: &Strings, kind: RawValueType, raw: &str) -> Result<PatchValue, String> {
    let invalid = || {
        if s.zh() {
            format!("请填写有效的 {kind:?} 数值。")
        } else {
            format!("Enter a valid {kind:?} value.")
        }
    };
    Ok(match kind {
        RawValueType::String if raw.contains('\0') => {
            return Err(s.string_nul.into());
        }
        RawValueType::String => PatchValue::String(raw.into()),
        RawValueType::Int32 => PatchValue::Int32(raw.parse().map_err(|_| invalid())?),
        RawValueType::Float32 => PatchValue::Float32(
            raw.parse::<f32>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or(s.float_invalid)?,
        ),
        RawValueType::Uint64 => PatchValue::Uint64(raw.parse().map_err(|_| invalid())?),
        RawValueType::Pointer => PatchValue::Pointer(raw.parse().map_err(|_| invalid())?),
    })
}

pub fn edit_raw_field(
    s: &Strings,
    patches: &mut PatchSet,
    appid: u32,
    path: &str,
    value: Option<(RawValueType, &str)>,
) -> Result<(), String> {
    let Some((kind, raw)) = value else {
        return remove_raw_field(s, patches, appid, path);
    };
    let path = parse_vdf_path(s, path)?;
    patches.set_field(appid, path, parse_patch_value(s, kind, raw)?);
    Ok(())
}

pub fn remove_raw_field(
    s: &Strings,
    patches: &mut PatchSet,
    appid: u32,
    path: &str,
) -> Result<(), String> {
    patches.remove_field(appid, parse_vdf_path(s, path)?);
    Ok(())
}

pub fn revert_raw_field(patches: &mut PatchSet, appid: u32, path: &[&str]) {
    patches.revert_field(appid, path);
    prune(patches, appid);
}
