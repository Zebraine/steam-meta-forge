mod launch;
mod metadata;
mod raw;

use std::borrow::Cow;

use smf_core::{AppDetail, AppMetadataView, PatchOp, PatchSet, apply_app_patch, extract_metadata};

use launch::TokenKind::{Dlc, OsList};
pub use launch::{remove_token as remove_dlc_token, remove_token as remove_oslist_token, *};
pub use metadata::*;
pub use raw::*;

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

pub fn toggle_app_patch_enabled(patches: &mut PatchSet, appid: u32) {
    if let Some(app) = patches.apps.get_mut(&appid) {
        app.enabled = !app.enabled;
    }
    prune(patches, appid);
}

pub fn drop_app_patch(patches: &mut PatchSet, appid: u32) {
    patches.remove_app(appid);
}

pub const OS_LIST: usize = 6;
pub const OWNS_DLC: usize = 9;
pub const OS_OPTIONS: [(&str, &str); 3] = [
    ("windows", "Windows"),
    ("linux", "Linux"),
    ("macos", "macOS"),
];

pub fn oslist_display_label(token: &str) -> &str {
    OS_OPTIONS
        .into_iter()
        .find(|(value, _)| value.eq_ignore_ascii_case(token))
        .map_or(token, |(_, label)| label)
}

pub fn parse_oslist_tokens(raw: &str) -> Vec<String> {
    OsList.parse_tokens(raw)
}

pub fn oslist_contains(tokens: &[String], target: &str) -> bool {
    OsList.contains_token(tokens, target)
}

pub fn toggle_oslist_token(tokens: &mut Vec<String>, target: &str) {
    OsList.toggle_token(tokens, target);
}

pub fn commit_oslist_input(tokens: &mut Vec<String>, draft: &str) {
    OsList.commit_tokens(tokens, draft);
}

pub fn dlc_capsule_label(token: &str, name: Option<&str>) -> String {
    match name {
        Some(name) if !name.is_empty() => format!("{token} · {name}"),
        _ => token.to_owned(),
    }
}

pub fn parse_dlc_tokens(raw: &str) -> Vec<String> {
    Dlc.parse_tokens(raw)
}

pub fn dlc_contains(tokens: &[String], appid: &str) -> bool {
    Dlc.contains_token(tokens, appid)
}

pub fn toggle_dlc_token(tokens: &mut Vec<String>, appid: &str) {
    Dlc.toggle_token(tokens, appid.trim());
}

pub fn commit_dlc_input(tokens: &mut Vec<String>, draft: &str) {
    Dlc.commit_tokens(tokens, draft);
}

#[cfg(test)]
use {
    smf_core::{LaunchEntry, PatchValue, VdfValue},
    smf_vdf::binary::MAX_DEPTH,
    std::{collections::BTreeMap, path::Path},
};

#[cfg(test)]
mod tests;
