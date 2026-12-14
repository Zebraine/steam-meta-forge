use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde::{Deserialize, Serialize};
use smf_vdf::{VdfMap, VdfValue};

use crate::{
    ArtworkFormat, ArtworkPatch, ArtworkSlot, CoreError, LaunchEntry, apply_association_role,
    apply_launch_entries, atomic_write,
};

pub const PATCH_SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum PatchValue {
    String(String),
    Int32(i32),
    Float32(f32),
    Uint64(u64),
    Pointer(u32),
    Color([u8; 4]),
    Map(Vec<(String, PatchValue)>),
}

impl PatchValue {
    pub fn to_vdf_value(&self) -> VdfValue {
        match self {
            Self::String(s) => VdfValue::String(s.clone()),
            Self::Int32(n) => VdfValue::Int32(*n),
            Self::Float32(n) => VdfValue::Float32(*n),
            Self::Uint64(n) => VdfValue::Uint64(*n),
            Self::Pointer(n) => VdfValue::Pointer(*n),
            Self::Color(c) => VdfValue::Color(*c),
            Self::Map(entries) => {
                let mut map = VdfMap::new();
                map.entries_mut()
                    .extend(entries.iter().map(|(k, v)| (k.clone(), v.to_vdf_value())));
                VdfValue::Map(map)
            }
        }
    }
}

impl TryFrom<&VdfValue> for PatchValue {
    type Error = CoreError;

    fn try_from(value: &VdfValue) -> Result<Self, CoreError> {
        Ok(match value {
            VdfValue::String(s) => Self::String(s.clone()),
            VdfValue::Int32(n) => Self::Int32(*n),
            VdfValue::Float32(n) => Self::Float32(*n),
            VdfValue::Uint64(n) => Self::Uint64(*n),
            VdfValue::Pointer(n) => Self::Pointer(*n),
            VdfValue::Color(c) => Self::Color(*c),
            VdfValue::Map(map) => Self::Map(
                map.entries()
                    .iter()
                    .map(|(k, v)| Ok((k.clone(), Self::try_from(v)?)))
                    .collect::<Result<_, CoreError>>()?,
            ),
            VdfValue::RawString(_) | VdfValue::WideString(_) => {
                return Err(CoreError::InvalidPatch(
                    "raw and wide strings are unsupported in patch values".into(),
                ));
            }
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PatchOp {
    Set {
        path: Vec<String>,
        value: PatchValue,
    },
    Remove {
        path: Vec<String>,
    },
    ReplaceLaunchEntries {
        entries: Vec<LaunchEntry>,
    },
    SetAssociation {
        role: String,
        names: Vec<String>,
    },
}

impl PatchOp {
    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Set { path: a, .. } | Self::Remove { path: a },
                Self::Set { path: b, .. } | Self::Remove { path: b },
            ) => a == b,
            (Self::ReplaceLaunchEntries { .. }, Self::ReplaceLaunchEntries { .. }) => true,
            (Self::SetAssociation { role: a, .. }, Self::SetAssociation { role: b, .. }) => {
                a.eq_ignore_ascii_case(b)
            }
            _ => false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AppPatch {
    pub appid: u32,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    pub note: Option<String>,
    pub ops: Vec<PatchOp>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub artwork: BTreeMap<ArtworkSlot, ArtworkPatch>,
}

impl AppPatch {
    pub fn has_grid_artwork(&self) -> bool {
        self.artwork.keys().any(|slot| slot.is_grid())
    }

    pub(crate) fn is_grid_only(&self) -> bool {
        self.ops.is_empty()
            && !self.artwork.is_empty()
            && !self.artwork.contains_key(&ArtworkSlot::Icon)
    }

    pub fn patch_count(&self) -> usize {
        self.ops.len() + self.artwork.len()
    }
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PatchSet {
    pub schema_version: u32,
    pub name: String,
    pub apps: BTreeMap<u32, AppPatch>,
}

impl Default for PatchSet {
    fn default() -> Self {
        Self::new("default")
    }
}

fn owned_path(path: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<String> {
    path.into_iter()
        .map(|part| part.as_ref().to_owned())
        .collect()
}

impl PatchSet {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: PATCH_SCHEMA_VERSION,
            name: name.into(),
            apps: BTreeMap::new(),
        }
    }

    pub fn app_mut(&mut self, appid: u32) -> &mut AppPatch {
        self.apps.entry(appid).or_insert_with(|| AppPatch {
            appid,
            enabled: true,
            note: None,
            ops: Vec::new(),
            artwork: BTreeMap::new(),
        })
    }

    pub fn set_artwork(&mut self, appid: u32, slot: ArtworkSlot, patch: ArtworkPatch) {
        self.app_mut(appid).artwork.insert(slot, patch);
    }

    pub fn revert_artwork(&mut self, appid: u32, slot: ArtworkSlot) {
        if let Some(app) = self.apps.get_mut(&appid) {
            app.artwork.remove(&slot);
            if app.patch_count() == 0 && app.note.is_none() {
                self.remove_app(appid);
            }
        }
    }

    pub fn referenced_artwork_assets(&self) -> BTreeSet<(String, ArtworkFormat)> {
        self.apps
            .values()
            .flat_map(|app| app.artwork.values())
            .filter_map(|patch| match patch {
                ArtworkPatch::Set { sha256, format, .. } => Some((sha256.clone(), *format)),
                ArtworkPatch::Clear => None,
            })
            .collect()
    }

    pub fn has_enabled_artwork(&self) -> bool {
        self.apps
            .values()
            .any(|app| app.enabled && !app.artwork.is_empty())
    }

    pub fn has_enabled_grid_artwork(&self) -> bool {
        self.apps
            .values()
            .any(|p| p.enabled && p.has_grid_artwork())
    }

    pub(crate) fn metadata_patches(&self) -> impl Iterator<Item = &AppPatch> {
        // Only pure grid overrides are independent of appinfo. Icons need common.icon.
        self.apps
            .values()
            .filter(|p| p.enabled && !p.is_grid_only())
    }

    pub(crate) fn require_vdf_only(&self) -> Result<(), CoreError> {
        if self.has_enabled_artwork() {
            return Err(CoreError::InvalidSetting(
                "managed artwork requires a profile. Use SmfWorkspace to plan or apply it".into(),
            ));
        }
        Ok(())
    }

    pub fn upsert_app_op(&mut self, appid: u32, op: PatchOp) {
        let ops = &mut self.app_mut(appid).ops;
        ops.retain(|existing| !existing.same_target(&op));
        ops.push(op);
    }

    pub fn set_field(
        &mut self,
        appid: u32,
        path: impl IntoIterator<Item = impl AsRef<str>>,
        value: PatchValue,
    ) {
        self.upsert_app_op(
            appid,
            PatchOp::Set {
                path: owned_path(path),
                value,
            },
        );
    }

    pub fn remove_field(&mut self, appid: u32, path: impl IntoIterator<Item = impl AsRef<str>>) {
        self.upsert_app_op(
            appid,
            PatchOp::Remove {
                path: owned_path(path),
            },
        );
    }

    pub fn revert_field(&mut self, appid: u32, path: &[&str]) {
        if let Some(app) = self.apps.get_mut(&appid) {
            let before = app.ops.len();
            app.ops.retain(|op| {
                !matches!(op,
                    PatchOp::Set { path: key, .. } | PatchOp::Remove { path: key } if key == path
                )
            });
            if before != 0 && app.patch_count() == 0 && app.enabled && app.note.is_none() {
                self.remove_app(appid);
            }
        }
    }

    pub fn set_launch_entries(&mut self, appid: u32, entries: Vec<LaunchEntry>) {
        self.upsert_app_op(appid, PatchOp::ReplaceLaunchEntries { entries });
    }

    pub fn set_association(&mut self, appid: u32, role: impl Into<String>, names: Vec<String>) {
        self.upsert_app_op(
            appid,
            PatchOp::SetAssociation {
                role: role.into(),
                names,
            },
        );
    }

    pub fn set_company(&mut self, appid: u32, role: &str, name: impl Into<String>) {
        let name = name.into();
        self.set_field(
            appid,
            ["appinfo", "extended", role],
            PatchValue::String(name.clone()),
        );
        self.set_association(
            appid,
            role,
            if name.is_empty() { vec![] } else { vec![name] },
        );
    }

    pub fn revert_company(&mut self, appid: u32, role: &str) {
        if let Some(app) = self.apps.get_mut(&appid) {
            app.ops.retain(|op| match op {
                PatchOp::Set { path, .. } | PatchOp::Remove { path } => {
                    path != &["appinfo", "extended", role]
                }
                PatchOp::SetAssociation { role: other, .. } => !other.eq_ignore_ascii_case(role),
                PatchOp::ReplaceLaunchEntries { .. } => true,
            });
        }
    }

    pub fn set_app_enabled(&mut self, appid: u32, enabled: bool) {
        self.app_mut(appid).enabled = enabled;
    }

    pub fn remove_app(&mut self, appid: u32) -> Option<AppPatch> {
        self.apps.remove(&appid)
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        if self.schema_version != PATCH_SCHEMA_VERSION {
            return Err(CoreError::UnsupportedPatchSchema {
                version: self.schema_version,
            });
        }
        for (&key, patch) in &self.apps {
            for (&slot, artwork) in &patch.artwork {
                artwork.validate(slot)?;
            }
            if key != patch.appid {
                return Err(CoreError::InvalidPatch(format!(
                    "app key {key} does not match appid {}",
                    patch.appid
                )));
            }
        }
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Result<Self, CoreError> {
        Self::from_json(&fs::read(path)?)
    }

    pub(crate) fn from_json(bytes: &[u8]) -> Result<Self, CoreError> {
        // A future schema may also change the representation of operations.
        #[derive(Deserialize)]
        struct Header {
            schema_version: Option<u32>,
        }
        let header: Header = serde_json::from_slice(bytes)?;
        if let Some(version) = header.schema_version.filter(|&v| v != PATCH_SCHEMA_VERSION) {
            return Err(CoreError::UnsupportedPatchSchema { version });
        }
        let patches: Self = serde_json::from_slice(bytes)?;
        patches.validate()?;
        Ok(patches)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), CoreError> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        // serde_json silently writes non-finite floats as null, including ones
        // buried in a launch entry's extra fields. Keep the previous file intact.
        if serde_json::from_slice::<Self>(&bytes)? != *self {
            return Err(CoreError::InvalidPatch("lossy JSON conversion".into()));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        atomic_write(path, &bytes)
    }
}

// Stage all operations on one copy. A failed operation must not leak earlier edits.
pub(crate) fn patched_vdf(vdf: &VdfMap, patch: &AppPatch) -> Result<Option<VdfMap>, CoreError> {
    if !patch.enabled || patch.ops.is_empty() {
        return Ok(None);
    }
    let mut updated = vdf.clone();
    for op in &patch.ops {
        match op {
            PatchOp::Set { path, value } => {
                updated.set_path(&path_refs(path)?, value.to_vdf_value())?
            }
            PatchOp::Remove { path } => {
                updated.remove_path(&path_refs(path)?);
            }
            PatchOp::ReplaceLaunchEntries { entries } => {
                apply_launch_entries(&mut updated, entries)?
            }
            PatchOp::SetAssociation { role, names } => {
                apply_association_role(&mut updated, role, names)?
            }
        }
    }
    Ok((updated != *vdf).then_some(updated))
}

fn path_refs(path: &[String]) -> Result<Vec<&str>, CoreError> {
    if path.is_empty() || path.iter().any(|p| p.is_empty() || p.contains('\0')) {
        return Err(CoreError::InvalidPatch("invalid VDF path".into()));
    }
    Ok(path.iter().map(String::as_str).collect())
}

pub fn apply_app_patch(vdf: &mut VdfMap, patch: &AppPatch) -> Result<bool, CoreError> {
    if let Some(updated) = patched_vdf(vdf, patch)? {
        *vdf = updated;
        return Ok(true);
    }
    Ok(false)
}
