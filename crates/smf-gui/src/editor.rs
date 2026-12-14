use std::{borrow::Cow, collections::HashSet};

use smf_core::{
    AppDetail, AppMetadataView, LaunchEntry, PatchOp, PatchSet, PatchValue, VdfValue,
    apply_app_patch, extract_metadata,
};
use smf_vdf::binary::MAX_DEPTH;

// Disabled patches have no effective diff, but their stored edits must remain editable.
pub fn editable_metadata(detail: &AppDetail) -> Cow<'_, AppMetadataView> {
    if let Some(patch) = &detail.patch
        && !patch.enabled
    {
        let mut preview = patch.clone();
        preview.enabled = true;
        let mut vdf = detail.raw_vdf.clone();
        if apply_app_patch(&mut vdf, &preview).is_ok() {
            return Cow::Owned(extract_metadata(detail.appid, &vdf));
        }
    }
    Cow::Borrowed(&detail.effective_metadata)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetadataDraft {
    pub name: String,
    pub sort_as: String,
    pub app_type: String,
    pub developer: String,
    pub publisher: String,
    pub oslist: String,
    pub controller_support: String,
    pub release_state: String,
    pub installdir: String,
    pub steam_release_date: String,
    pub original_release_date: String,
    pub note: String,
}

pub struct MetadataField<'a> {
    pub label: &'static str,
    pub path: [&'static str; 3],
    pub value: &'a mut String,
    pub date: bool,
}

impl MetadataDraft {
    pub fn from_detail(detail: &AppDetail) -> Self {
        let mut draft = Self::original(&editable_metadata(detail));
        draft.note = detail
            .patch
            .as_ref()
            .and_then(|p| p.note.clone())
            .unwrap_or_default();
        draft
    }

    pub fn original(m: &AppMetadataView) -> Self {
        Self {
            name: m.name.clone().unwrap_or_default(),
            sort_as: m.sort_as.clone().unwrap_or_default(),
            app_type: m.app_type.clone().unwrap_or_default(),
            developer: m.developer.clone().unwrap_or_default(),
            publisher: m.publisher.clone().unwrap_or_default(),
            oslist: m.oslist.clone().unwrap_or_default(),
            controller_support: m.controller_support.clone().unwrap_or_default(),
            release_state: m.release_state.clone().unwrap_or_default(),
            installdir: m.installdir.clone().unwrap_or_default(),
            steam_release_date: m
                .steam_release_date
                .map(|n| n.to_string())
                .unwrap_or_default(),
            original_release_date: m
                .original_release_date
                .map(|n| n.to_string())
                .unwrap_or_default(),
            note: String::new(),
        }
    }

    // Keep form order, labels and CLI-compatible patch paths together.
    pub fn fields(&mut self) -> [MetadataField<'_>; 11] {
        fn field<'a>(
            label: &'static str,
            section: &'static str,
            key: &'static str,
            value: &'a mut String,
        ) -> MetadataField<'a> {
            MetadataField {
                label,
                path: ["appinfo", section, key],
                value,
                date: key.ends_with("_release_date"),
            }
        }
        [
            field("Name", "common", "name", &mut self.name),
            field("Sort As", "common", "sort_as", &mut self.sort_as),
            field("Type", "common", "type", &mut self.app_type),
            field("Developer", "extended", "developer", &mut self.developer),
            field("Publisher", "extended", "publisher", &mut self.publisher),
            field("OS", "common", "oslist", &mut self.oslist),
            field(
                "Controller Support",
                "common",
                "controller_support",
                &mut self.controller_support,
            ),
            field(
                "Release State",
                "common",
                "ReleaseState",
                &mut self.release_state,
            ),
            field(
                "Install Directory",
                "config",
                "installdir",
                &mut self.installdir,
            ),
            field(
                "Steam Release",
                "common",
                "steam_release_date",
                &mut self.steam_release_date,
            ),
            field(
                "Original Release",
                "common",
                "original_release_date",
                &mut self.original_release_date,
            ),
        ]
    }
}

fn prune(patches: &mut PatchSet, appid: u32) {
    if patches
        .apps
        .get(&appid)
        .is_some_and(|p| p.enabled && p.ops.is_empty() && p.note.is_none())
    {
        patches.remove_app(appid);
    }
}

pub fn matches_path(op: &PatchOp, path: &[&str]) -> bool {
    matches!(op, PatchOp::Set { path: key, .. } | PatchOp::Remove { path: key } if key == path)
}

pub fn revert_metadata_field(patches: &mut PatchSet, appid: u32, path: &[&str]) {
    if let Some(app) = patches.apps.get_mut(&appid) {
        app.ops.retain(|op| !matches_path(op, path));
    }
    prune(patches, appid);
}

pub fn toggle_app_patch_enabled(patches: &mut PatchSet, appid: u32) {
    if let Some(app) = patches.apps.get_mut(&appid) {
        app.enabled = !app.enabled;
    }
    prune(patches, appid);
}

pub fn drop_app_patch(patches: &mut PatchSet, appid: u32) {
    patches.remove_app(appid);
}

pub fn apply_metadata_draft(
    patches: &mut PatchSet,
    detail: &AppDetail,
    draft: &MetadataDraft,
) -> Result<bool, String> {
    let mut input = draft.clone();
    // Validate the entire form before mutating any operation. Normalize equivalent timestamps.
    for field in input.fields() {
        if field.date && !field.value.is_empty() {
            let seconds = field.value.parse::<i32>().map_err(|_| {
                format!(
                    "{} must be a signed 32-bit Unix timestamp or blank.",
                    field.label
                )
            })?;
            *field.value = seconds.to_string();
        } else if field.value.contains('\0') {
            return Err(format!("{} cannot contain NUL.", field.label));
        }
    }
    let id = detail.appid;
    let before = patches.apps.get(&id).cloned();
    let mut original = MetadataDraft::original(&detail.metadata);
    let mut saved = MetadataDraft::from_detail(detail);
    for ((field, base), current) in input
        .fields()
        .into_iter()
        .zip(original.fields())
        .zip(saved.fields())
    {
        let path = field.path;
        if field.value == base.value {
            revert_metadata_field(patches, id, &path);
        } else if field.value == current.value
            && before
                .as_ref()
                .is_some_and(|p| p.ops.iter().any(|op| matches_path(op, &path)))
        {
            // A raw Remove or a differently typed value should survive an unrelated edit.
            continue;
        } else if field.date {
            if field.value.is_empty() {
                patches.remove_field(id, path);
            } else {
                patches.set_field(
                    id,
                    path,
                    PatchValue::Int32(field.value.parse().expect("validated date")),
                );
            }
        } else {
            patches.set_field(id, path, PatchValue::String(field.value.clone()));
        }
    }
    let note = (!draft.note.is_empty()).then(|| draft.note.clone());
    if note.is_some() && !patches.apps.contains_key(&id) {
        patches.set_app_enabled(id, true);
    }
    if let Some(app) = patches.apps.get_mut(&id) {
        app.note = note;
    }
    prune(patches, id);
    Ok(patches.apps.get(&id) != before.as_ref())
}

pub fn next_launch_id(entries: &[LaunchEntry]) -> String {
    let used: HashSet<_> = entries.iter().map(|e| e.id.as_str()).collect();
    (0..)
        .map(|n: usize| n.to_string())
        .find(|id| !used.contains(id.as_str()))
        .unwrap()
}

pub fn upsert_launch_entry(
    entries: &mut Vec<LaunchEntry>,
    index: Option<usize>,
    mut updated: LaunchEntry,
) -> Result<(), String> {
    if updated.id.trim().is_empty() || updated.executable.trim().is_empty() {
        return Err("ID and Executable are required.".into());
    }
    if launch_values(&updated)
        .iter()
        .any(|text| text.contains('\0'))
    {
        return Err("Launch fields cannot contain NUL.".into());
    }
    if entries
        .iter()
        .enumerate()
        .any(|(i, entry)| Some(i) != index && entry.id == updated.id)
    {
        return Err(format!("Launch ID {} is already in use.", updated.id));
    }
    if let Some(i) = index {
        let entry = entries.get_mut(i).ok_or("Launch entry no longer exists.")?;
        updated.extra_fields = std::mem::take(&mut entry.extra_fields);
        *entry = updated;
    } else {
        entries.push(updated);
    }
    Ok(())
}

pub const LAUNCH_LABELS: [&str; 10] = [
    "ID",
    "Executable",
    "Arguments",
    "Working Directory",
    "Description",
    "Type",
    "OS",
    "Arch",
    "BetaKey",
    "OwnsDLC",
];

pub fn launch_values(entry: &LaunchEntry) -> [&str; 10] {
    [
        &entry.id,
        &entry.executable,
        entry.arguments.as_deref().unwrap_or_default(),
        entry.workingdir.as_deref().unwrap_or_default(),
        entry.description.as_deref().unwrap_or_default(),
        entry.launch_type.as_deref().unwrap_or_default(),
        entry.oslist.as_deref().unwrap_or_default(),
        entry.osarch.as_deref().unwrap_or_default(),
        entry.betakey.as_deref().unwrap_or_default(),
        entry.ownsdlc.as_deref().unwrap_or_default(),
    ]
}

pub fn launch_from_values(original: &LaunchEntry, values: [String; 10]) -> LaunchEntry {
    fn optional(original: &Option<String>, value: String) -> Option<String> {
        // Do not collapse an existing explicit empty string to an absent key.
        (!value.is_empty() || original.as_deref() == Some("")).then_some(value)
    }
    let [id, executable, args, dir, desc, kind, os, arch, beta, dlc] = values;
    LaunchEntry {
        id,
        executable,
        arguments: optional(&original.arguments, args),
        workingdir: optional(&original.workingdir, dir),
        description: optional(&original.description, desc),
        launch_type: optional(&original.launch_type, kind),
        oslist: optional(&original.oslist, os),
        osarch: optional(&original.osarch, arch),
        betakey: optional(&original.betakey, beta),
        ownsdlc: optional(&original.ownsdlc, dlc),
        extra_fields: original.extra_fields.clone(),
    }
}

pub fn remove_launch_entry(entries: &mut Vec<LaunchEntry>, index: usize) {
    if index < entries.len() {
        entries.remove(index);
    }
}

pub fn move_launch_entry(entries: &mut [LaunchEntry], index: usize, delta: isize) -> Option<usize> {
    let to = index.checked_add_signed(delta)?;
    if index >= entries.len() || to >= entries.len() {
        return None;
    }
    if index < to {
        entries[index..=to].rotate_left(1);
    } else {
        entries[to..=index].rotate_right(1);
    }
    Some(to)
}

pub fn save_launch_entries(patches: &mut PatchSet, detail: &AppDetail, entries: Vec<LaunchEntry>) {
    if entries == detail.metadata.launch_entries {
        revert_launch_entries(patches, detail.appid);
    } else {
        patches.set_launch_entries(detail.appid, entries);
    }
}

pub fn revert_launch_entries(patches: &mut PatchSet, appid: u32) {
    if let Some(app) = patches.apps.get_mut(&appid) {
        app.ops
            .retain(|op| !matches!(op, PatchOp::ReplaceLaunchEntries { .. }));
    }
    prune(patches, appid);
}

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

pub fn parse_vdf_path(input: &str) -> Result<Vec<String>, String> {
    let path: Vec<String> = input.split('/').map(str::to_owned).collect();
    if path.iter().any(|p| p.trim().is_empty() || p.contains('\0')) {
        return Err("Use a slash-separated path without blank segments or NUL.".into());
    }
    if path.len() > MAX_DEPTH + 1 {
        return Err(format!("Paths are limited to {} segments.", MAX_DEPTH + 1));
    }
    Ok(path)
}

pub fn parse_patch_value(kind: RawValueType, raw: &str) -> Result<PatchValue, String> {
    let invalid = || format!("Enter a valid {kind:?} value.");
    Ok(match kind {
        RawValueType::String if raw.contains('\0') => {
            return Err("Strings cannot contain NUL.".into());
        }
        RawValueType::String => PatchValue::String(raw.into()),
        RawValueType::Int32 => PatchValue::Int32(raw.parse().map_err(|_| invalid())?),
        RawValueType::Float32 => PatchValue::Float32(
            raw.parse::<f32>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or("Enter a finite Float32 value.")?,
        ),
        RawValueType::Uint64 => PatchValue::Uint64(raw.parse().map_err(|_| invalid())?),
        RawValueType::Pointer => PatchValue::Pointer(raw.parse().map_err(|_| invalid())?),
    })
}

pub fn edit_raw_field(
    patches: &mut PatchSet,
    appid: u32,
    path: &str,
    value: Option<(RawValueType, &str)>,
) -> Result<(), String> {
    let path = parse_vdf_path(path)?;
    if let Some((kind, raw)) = value {
        patches.set_field(appid, path, parse_patch_value(kind, raw)?);
    } else {
        patches.remove_field(appid, path);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
