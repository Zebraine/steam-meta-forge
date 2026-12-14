use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

use smf_core::{AppDetail, LaunchEntry, PatchOp, PatchSet};

use super::prune;
use crate::i18n::Strings;

#[derive(Clone, Copy)]
pub(super) enum TokenKind {
    OsList,
    Dlc,
}

impl TokenKind {
    fn matches(self, token: &str, target: &str) -> bool {
        match self {
            Self::OsList => token.eq_ignore_ascii_case(target),
            Self::Dlc => token == target,
        }
    }

    pub(super) fn parse_tokens(self, raw: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        self.commit_tokens(&mut tokens, raw);
        tokens
    }

    pub(super) fn contains_token(self, tokens: &[String], target: &str) -> bool {
        tokens.iter().any(|token| self.matches(token, target))
    }

    pub(super) fn toggle_token(self, tokens: &mut Vec<String>, target: &str) {
        if let Some(index) = tokens.iter().position(|token| self.matches(token, target)) {
            tokens.remove(index);
        } else if matches!(self, Self::OsList) || !target.is_empty() {
            tokens.push(target.to_owned());
        }
    }

    pub(super) fn commit_tokens(self, tokens: &mut Vec<String>, draft: &str) {
        for token in draft.split(',').map(str::trim) {
            if !token.is_empty() && !self.contains_token(tokens, token) {
                tokens.push(token.to_owned());
            }
        }
    }

    fn serialize_tokens(self, tokens: &[String], draft: &str) -> String {
        // OS capsules are kept verbatim. DLC also normalizes the existing tokens.
        if matches!(self, Self::OsList) {
            let mut tokens = tokens.to_vec();
            self.commit_tokens(&mut tokens, draft);
            return tokens.join(",");
        }
        let mut seen = HashSet::new();
        let stored = tokens.iter().map(String::as_str);
        stored
            .chain(draft.split(','))
            .map(str::trim)
            .filter(|&token| !token.is_empty() && seen.insert(token))
            .collect::<Vec<_>>()
            .join(",")
    }
}

pub fn remove_token(tokens: &mut Vec<String>, index: usize) {
    if index < tokens.len() {
        tokens.remove(index);
    }
}

pub fn serialize_oslist(tokens: &[String], draft: &str) -> String {
    TokenKind::OsList.serialize_tokens(tokens, draft)
}

pub fn serialize_dlc_tokens(tokens: &[String], draft: &str) -> String {
    TokenKind::Dlc.serialize_tokens(tokens, draft)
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

pub(super) fn matches_platform(oslist: Option<&str>, target_os: &str) -> bool {
    let list = oslist.unwrap_or_default().trim();
    target_os.is_empty()
        || list.is_empty()
        || list.split(',').map(str::trim).any(|os| {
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
    let [id, executable, args, dir, desc, kind, os, arch, beta, dlc] = values;
    LaunchEntry {
        id,
        executable,
        arguments: optional(&original.arguments, args),
        workingdir: optional(&original.workingdir, dir),
        description: optional(&original.description, desc),
        launch_type: optional(&original.launch_type, kind),
        // Parsing into capsules loses original separators, whitespace and duplicates.
        oslist: if !oslist_dirty && os.trim().is_empty() {
            original.oslist.clone()
        } else {
            optional(&original.oslist, serialize_oslist(oslist_tokens, &os))
        },
        osarch: optional(&original.osarch, arch),
        betakey: optional(&original.betakey, beta),
        ownsdlc: if !ownsdlc_dirty && dlc.trim().is_empty() {
            original.ownsdlc.clone()
        } else {
            optional(
                &original.ownsdlc,
                serialize_dlc_tokens(ownsdlc_tokens, &dlc),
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
