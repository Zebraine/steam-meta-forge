use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Component, Path, PathBuf},
};

use crate::i18n::Strings;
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
    pub localized_names: BTreeMap<String, String>,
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
            localized_names: m.localized_names.clone(),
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
    pub fn fields(&mut self, s: &Strings) -> [MetadataField<'_>; 11] {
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
            field(s.name, "common", "name", &mut self.name),
            field(s.sort_as, "common", "sort_as", &mut self.sort_as),
            field(s.kind, "common", "type", &mut self.app_type),
            field(s.developer, "extended", "developer", &mut self.developer),
            field(s.publisher, "extended", "publisher", &mut self.publisher),
            field(s.os, "common", "oslist", &mut self.oslist),
            field(
                s.controller,
                "common",
                "controller_support",
                &mut self.controller_support,
            ),
            field(
                s.release_state,
                "common",
                "ReleaseState",
                &mut self.release_state,
            ),
            field(s.install_dir, "config", "installdir", &mut self.installdir),
            field(
                s.steam_release,
                "common",
                "steam_release_date",
                &mut self.steam_release_date,
            ),
            field(
                s.original_release,
                "common",
                "original_release_date",
                &mut self.original_release_date,
            ),
        ]
    }
}

pub fn localized_path(lang: &str) -> [&str; 4] {
    ["appinfo", "common", "name_localized", lang]
}

pub fn validate_localized_addition<'a>(
    s: &Strings,
    mut languages: impl Iterator<Item = &'a String>,
    lang: &str,
    name: &str,
) -> Result<(), String> {
    if lang.is_empty()
        || !lang
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(s.invalid_language.into());
    }
    if languages.any(|key| key.eq_ignore_ascii_case(lang)) {
        return Err(s.duplicate_language.into());
    }
    if name.contains('\0') {
        return Err(s.string_nul.into());
    }
    Ok(())
}

pub fn company_role<'a>(path: &[&'a str]) -> Option<&'a str> {
    match path {
        ["appinfo", "extended", role @ ("developer" | "publisher")] => Some(role),
        _ => None,
    }
}

fn prune(patches: &mut PatchSet, appid: u32) {
    if patches
        .apps
        .get(&appid)
        .is_some_and(|p| p.enabled && p.patch_count() == 0 && p.note.is_none())
    {
        patches.remove_app(appid);
    }
}

pub fn matches_path(op: &PatchOp, path: &[&str]) -> bool {
    match op {
        PatchOp::Set { path: key, .. } | PatchOp::Remove { path: key } => key == path,
        PatchOp::SetAssociation { role, .. } => {
            company_role(path).is_some_and(|key| key.eq_ignore_ascii_case(role))
        }
        PatchOp::ReplaceLaunchEntries { .. } => false,
    }
}

pub fn revert_metadata_field(patches: &mut PatchSet, appid: u32, path: &[&str]) {
    if let Some(role) = company_role(path) {
        patches.revert_company(appid, role);
    } else {
        patches.revert_field(appid, path);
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
    s: &Strings,
    patches: &mut PatchSet,
    detail: &AppDetail,
    draft: &MetadataDraft,
) -> Result<bool, String> {
    let mut input = draft.clone();
    // Validate the entire form before mutating any operation. Normalize equivalent timestamps.
    for field in input.fields(s) {
        if field.date && !field.value.is_empty() {
            let seconds = field.value.parse::<i32>().map_err(|_| {
                if s.zh() {
                    format!("{}须为 32 位有符号 Unix 时间戳或留空。", field.label)
                } else {
                    format!(
                        "{} must be a signed 32-bit Unix timestamp or blank.",
                        field.label
                    )
                }
            })?;
            *field.value = seconds.to_string();
        } else if field.value.contains('\0') {
            return Err(if s.zh() {
                format!("{}不能包含空字符。", field.label)
            } else {
                format!("{} cannot contain NUL.", field.label)
            });
        }
    }
    let id = detail.appid;
    let before = patches.apps.get(&id).cloned();
    let mut original = MetadataDraft::original(&detail.metadata);
    let mut saved = MetadataDraft::from_detail(detail);
    for (lang, name) in &draft.localized_names {
        if !saved.localized_names.contains_key(lang) {
            let others = draft.localized_names.keys().filter(|key| *key != lang);
            validate_localized_addition(s, others, lang, name)?;
        } else if name.contains('\0') {
            return Err(s.string_nul.into());
        }
    }
    for ((field, base), current) in input
        .fields(s)
        .into_iter()
        .zip(original.fields(s))
        .zip(saved.fields(s))
    {
        let path = field.path;
        let role = company_role(&path);
        // Preserve a raw edit or multi-name association on unrelated saves.
        if role.is_some() && field.value == current.value {
            continue;
        }
        if field.value == base.value {
            revert_metadata_field(patches, id, &path);
        } else if let Some(role) = role {
            patches.set_company(id, role, field.value.clone());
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
    let languages: BTreeSet<_> = saved
        .localized_names
        .keys()
        .chain(draft.localized_names.keys())
        .collect();
    for lang in languages {
        let value = draft.localized_names.get(lang);
        if value == saved.localized_names.get(lang) {
            continue;
        }
        let path = localized_path(lang);
        if value == original.localized_names.get(lang) {
            revert_metadata_field(patches, id, &path);
        } else if let Some(name) = value {
            patches.set_field(id, path, PatchValue::String(name.clone()));
        } else {
            patches.remove_field(id, path);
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

pub fn current_steam_platform() -> &'static str {
    match std::env::consts::OS {
        os @ ("linux" | "macos" | "windows") => os,
        _ => "",
    }
}

pub const OS_LIST: usize = 6;
pub const OWNS_DLC: usize = 9;
pub const OS_OPTIONS: [(&str, &str); 3] = [
    ("windows", "Windows"),
    ("linux", "Linux"),
    ("macos", "macOS"),
];

pub fn parse_oslist_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    commit_oslist_input(&mut tokens, raw);
    tokens
}

pub fn oslist_contains(tokens: &[String], target: &str) -> bool {
    tokens
        .iter()
        .any(|token| token.eq_ignore_ascii_case(target))
}

pub fn toggle_oslist_token(tokens: &mut Vec<String>, target: &str) {
    if let Some(index) = tokens
        .iter()
        .position(|token| token.eq_ignore_ascii_case(target))
    {
        tokens.remove(index);
    } else {
        tokens.push(target.to_owned());
    }
}

pub fn commit_oslist_input(tokens: &mut Vec<String>, draft: &str) {
    for token in draft.split(',').map(str::trim) {
        if !token.is_empty() && !oslist_contains(tokens, token) {
            tokens.push(token.to_owned());
        }
    }
}

pub fn remove_oslist_token(tokens: &mut Vec<String>, index: usize) {
    if index < tokens.len() {
        tokens.remove(index);
    }
}

pub fn serialize_oslist(tokens: &[String], draft: &str) -> String {
    let mut tokens = tokens.to_vec();
    commit_oslist_input(&mut tokens, draft);
    tokens.join(",")
}

pub fn oslist_display_label(token: &str) -> &str {
    OS_OPTIONS
        .into_iter()
        .find(|(value, _)| value.eq_ignore_ascii_case(token))
        .map_or(token, |(_, label)| label)
}

pub fn parse_dlc_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    commit_dlc_input(&mut tokens, raw);
    tokens
}

pub fn dlc_contains(tokens: &[String], appid: &str) -> bool {
    tokens.iter().any(|token| token == appid)
}

pub fn toggle_dlc_token(tokens: &mut Vec<String>, appid: &str) {
    let appid = appid.trim();
    if let Some(index) = tokens.iter().position(|token| token == appid) {
        tokens.remove(index);
    } else if !appid.is_empty() {
        tokens.push(appid.to_owned());
    }
}

pub fn commit_dlc_input(tokens: &mut Vec<String>, draft: &str) {
    for token in draft.split(',').map(str::trim) {
        if !token.is_empty() && !dlc_contains(tokens, token) {
            tokens.push(token.to_owned());
        }
    }
}

pub fn remove_dlc_token(tokens: &mut Vec<String>, index: usize) {
    if index < tokens.len() {
        tokens.remove(index);
    }
}

pub fn serialize_dlc_tokens(tokens: &[String], draft: &str) -> String {
    let mut seen = HashSet::new();
    tokens
        .iter()
        .map(String::as_str)
        .chain(draft.split(','))
        .map(str::trim)
        .filter(|&token| !token.is_empty() && seen.insert(token))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn dlc_capsule_label(token: &str, name: Option<&str>) -> String {
    match name {
        Some(name) if !name.is_empty() => format!("{token} · {name}"),
        _ => token.to_owned(),
    }
}

fn matches_platform(oslist: Option<&str>, target_os: &str) -> bool {
    let list = oslist.unwrap_or_default().trim();
    target_os.is_empty()
        || list.is_empty()
        || list.split(',').any(|token| {
            let os = token.trim();
            os.eq_ignore_ascii_case(target_os)
                || (os.eq_ignore_ascii_case("osx") && target_os.eq_ignore_ascii_case("macos"))
        })
}

// All three indices refer to the full list, even when some cards are hidden.
pub struct LaunchRow {
    pub index: usize,
    pub up: Option<usize>,
    pub down: Option<usize>,
}

pub fn launch_rows(
    entries: &[LaunchEntry],
    target_os: &str,
    editing: Option<usize>,
) -> Vec<LaunchRow> {
    let mut rows: Vec<LaunchRow> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if editing != Some(index) && !matches_platform(entry.oslist.as_deref(), target_os) {
            continue;
        }
        let up = rows.last_mut().map(|previous| {
            previous.down = Some(index);
            previous.index
        });
        rows.push(LaunchRow {
            index,
            up,
            down: None,
        });
    }
    rows
}

pub fn launch_game_dir(detail: &AppDetail) -> Option<PathBuf> {
    let library = detail.install_folder.as_ref()?;
    let name = detail.effective_metadata.installdir.as_deref()?;
    // Steam metadata can come from another OS. Accept only a single directory name.
    if !detail.installed
        || name.trim().is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', ':', '\0'])
    {
        return None;
    }
    Some(library.join("steamapps").join("common").join(name))
}

pub fn format_launch_picked_path(
    picked: &Path,
    game_dir: Option<&Path>,
    is_working_dir: bool,
) -> String {
    let relative = |path: &Path, root: &Path| {
        let suffix = path.strip_prefix(root).ok()?;
        if suffix.as_os_str().is_empty() {
            return is_working_dir.then(|| ".".to_owned());
        }
        if suffix.components().any(|c| c == Component::ParentDir) {
            return None;
        }
        Some(suffix.display().to_string())
    };
    game_dir
        .and_then(|root| {
            relative(picked, root)
                .or_else(|| relative(&picked.canonicalize().ok()?, &root.canonicalize().ok()?))
        })
        .unwrap_or_else(|| picked.display().to_string())
}

pub fn upsert_launch_entry(
    s: &Strings,
    entries: &mut Vec<LaunchEntry>,
    index: Option<usize>,
    mut updated: LaunchEntry,
) -> Result<(), String> {
    if updated.id.trim().is_empty() || updated.executable.trim().is_empty() {
        return Err(s.launch_required.into());
    }
    if launch_values(&updated)
        .iter()
        .any(|text| text.contains('\0'))
    {
        return Err(s.launch_nul.into());
    }
    if entries
        .iter()
        .enumerate()
        .any(|(i, entry)| Some(i) != index && entry.id == updated.id)
    {
        return Err(if s.zh() {
            format!("启动 ID {} 已被使用。", updated.id)
        } else {
            format!("Launch ID {} is already in use.", updated.id)
        });
    }
    if let Some(i) = index {
        let entry = entries.get_mut(i).ok_or(s.launch_gone)?;
        updated.extra_fields = std::mem::take(&mut entry.extra_fields);
        *entry = updated;
    } else {
        entries.push(updated);
    }
    Ok(())
}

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

pub fn launch_from_values(
    original: &LaunchEntry,
    values: [String; 10],
    oslist_tokens: &[String],
    oslist_dirty: bool,
    ownsdlc_tokens: &[String],
    ownsdlc_dirty: bool,
) -> LaunchEntry {
    fn optional(original: &Option<String>, value: String) -> Option<String> {
        // Do not collapse an existing explicit empty string to an absent key.
        (!value.is_empty() || original.as_deref() == Some("")).then_some(value)
    }
    let [
        id,
        executable,
        args,
        dir,
        desc,
        kind,
        os_draft,
        arch,
        beta,
        dlc_draft,
    ] = values;
    LaunchEntry {
        id,
        executable,
        arguments: optional(&original.arguments, args),
        workingdir: optional(&original.workingdir, dir),
        description: optional(&original.description, desc),
        launch_type: optional(&original.launch_type, kind),
        // Parsing into capsules loses original separators, whitespace and duplicates.
        oslist: if !oslist_dirty && os_draft.trim().is_empty() {
            original.oslist.clone()
        } else {
            optional(&original.oslist, serialize_oslist(oslist_tokens, &os_draft))
        },
        osarch: optional(&original.osarch, arch),
        betakey: optional(&original.betakey, beta),
        ownsdlc: if !ownsdlc_dirty && dlc_draft.trim().is_empty() {
            original.ownsdlc.clone()
        } else {
            optional(
                &original.ownsdlc,
                serialize_dlc_tokens(ownsdlc_tokens, &dlc_draft),
            )
        },
        extra_fields: original.extra_fields.clone(),
    }
}

pub fn remove_launch_entry(entries: &mut Vec<LaunchEntry>, index: usize) {
    if index < entries.len() {
        entries.remove(index);
    }
}

pub fn move_launch_entry(
    entries: &mut [LaunchEntry],
    index: usize,
    target: Option<usize>,
) -> Option<()> {
    let to = target?;
    entries.get(index)?;
    entries.get(to)?;
    entries.swap(index, to);
    Some(())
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

pub fn parse_vdf_path(s: &Strings, input: &str) -> Result<Vec<String>, String> {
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

pub fn parse_patch_value(s: &Strings, kind: RawValueType, raw: &str) -> Result<PatchValue, String> {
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
    let path = parse_vdf_path(s, path)?;
    if let Some((kind, raw)) = value {
        patches.set_field(appid, path, parse_patch_value(s, kind, raw)?);
    } else {
        patches.remove_field(appid, path);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
