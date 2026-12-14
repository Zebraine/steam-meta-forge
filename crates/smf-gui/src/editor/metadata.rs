use std::collections::{BTreeMap, BTreeSet};

use smf_core::{AppDetail, AppMetadataView, PatchSet, PatchValue};

use super::{editable_metadata, matches_path, prune, revert_raw_field};
use crate::i18n::Strings;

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

pub fn revert_metadata_field(patches: &mut PatchSet, appid: u32, path: &[&str]) {
    if let Some(role) = company_role(path) {
        patches.revert_company(appid, role);
        prune(patches, appid);
    } else {
        revert_raw_field(patches, appid, path);
    }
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
