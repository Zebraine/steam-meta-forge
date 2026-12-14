use std::collections::BTreeSet;

use crate::{editor::RawValueType, i18n::Strings};
use smf_core::{
    AppDetail, AppInfoVersion, AppMetadataView, ApplyPlan, ApplyReport, ArtworkPatch,
    ArtworkPlannedChange, ArtworkSlot, BackupManifest, CatalogSort, RestoreReport, SteamAccount,
    VdfMap, VdfValue, assets::icon_filename,
};

pub fn sorts(s: &Strings) -> [(CatalogSort, &'static str); 4] {
    [
        (CatalogSort::NameAsc, s.name),
        (CatalogSort::AppIdAsc, s.app_id),
        (CatalogSort::InstalledFirst, s.installed),
        (CatalogSort::ModifiedFirst, s.modified),
    ]
}

pub fn app_ids(ids: &[u32], s: &Strings) -> String {
    if ids.is_empty() {
        s.none.into()
    } else {
        ids.iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub fn version_label(version: AppInfoVersion) -> &'static str {
    match version {
        AppInfoVersion::V40 => "v40",
        AppInfoVersion::V41 => "v41",
        AppInfoVersion::V42 => "v42",
        AppInfoVersion::Unknown(_) => "Unknown",
    }
}

pub fn appinfo_filename(shard: Option<u8>) -> String {
    shard.map_or_else(|| "appinfo.vdf".into(), smf_vdf::shard_filename)
}

pub fn account_label(account: &SteamAccount) -> String {
    account
        .persona_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .or(account.account_name.as_deref())
        .filter(|name| !name.trim().is_empty())
        .map_or_else(
            || account.account_id.clone(),
            |name| format!("{name} · {}", account.account_id),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtworkStatus {
    PendingCustom,
    PendingClear,
    Custom,
    Official,
    Missing,
}

pub fn can_modify_artwork(detail: &AppDetail, slot: ArtworkSlot) -> bool {
    slot.is_grid() || icon_filename(detail.effective_metadata.icon.as_deref()).is_some()
}

pub fn artwork_status(detail: &AppDetail, slot: ArtworkSlot) -> ArtworkStatus {
    match detail.patch.as_ref().and_then(|p| p.artwork.get(&slot)) {
        Some(ArtworkPatch::Set { .. }) => ArtworkStatus::PendingCustom,
        Some(ArtworkPatch::Clear) => ArtworkStatus::PendingClear,
        None if detail.custom_grid.get(slot).is_some() => ArtworkStatus::Custom,
        None if detail.official_artwork.get(slot).is_some() => ArtworkStatus::Official,
        None => ArtworkStatus::Missing,
    }
}

pub fn pending_count(detail: &AppDetail) -> usize {
    detail.pending_changes.len() + detail.pending_artwork_changes.len()
}

fn filenames<'a>(paths: impl IntoIterator<Item = &'a std::path::PathBuf>) -> String {
    paths
        .into_iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn artwork_tooltip(detail: &AppDetail, slot: ArtworkSlot, s: &Strings) -> String {
    let mut lines = Vec::new();
    if let Some(path) = detail.artwork.get(slot) {
        lines.push(path.display().to_string());
    }
    if let Some(patch) = detail.patch.as_ref().and_then(|p| p.artwork.get(&slot)) {
        let target = match patch {
            ArtworkPatch::Set {
                width,
                height,
                format,
                ..
            } => {
                lines.push(format!("{width}×{height} {}", format.ext().to_uppercase()));
                if slot.is_icon() {
                    if let Some(name) = icon_filename(detail.effective_metadata.icon.as_deref()) {
                        lines.push(format!("{} · {}/{name}", s.icon_cache, detail.appid));
                    } else {
                        lines.push(s.no_icon_hash.into());
                    }
                    return lines.join("\n");
                }
                slot.grid_filename(detail.appid, *format)
                    .unwrap_or_default()
            }
            ArtworkPatch::Clear => detail
                .pending_artwork_changes
                .iter()
                .find(|change| change.slot == slot)
                .map_or_else(
                    || {
                        slot.grid_filenames(detail.appid)
                            .collect::<Vec<_>>()
                            .join(", ")
                    },
                    |change| filenames(&change.remove_files),
                ),
        };
        lines.push(format!("{} · {target}", s.grid_target));
    }
    lines.join("\n")
}

pub fn artwork_change(change: &ArtworkPlannedChange, s: &Strings) -> String {
    match &change.patch {
        ArtworkPatch::Clear => format!("{} · {}", s.clear_artwork, filenames(&change.remove_files)),
        ArtworkPatch::Set { .. } => {
            let target = filenames(&change.target_path);
            if change.slot.is_icon() {
                return format!(
                    "{} · {} · {}/{target}",
                    s.set_artwork, s.icon_cache, change.appid
                );
            }
            let mut line = format!("{} · {target}", s.set_artwork);
            if !change.existing_files.is_empty() {
                line.push_str(&format!(
                    "   ·   {} {}",
                    s.replaces,
                    filenames(&change.existing_files)
                ));
            }
            line
        }
    }
}

pub fn artwork_targets(
    changes: &[ArtworkPlannedChange],
    account: Option<&str>,
    s: &Strings,
) -> String {
    let mut targets = Vec::new();
    if changes.iter().any(|change| change.slot.is_icon()) {
        targets.push(s.icon_cache.to_owned());
    }
    if changes.iter().any(|change| change.slot.is_grid()) {
        targets.push(format!(
            "{} {}",
            s.steam_account,
            account.unwrap_or(s.unknown)
        ));
    }
    targets.join("  ·  ")
}

pub fn can_compact(plan: &ApplyPlan) -> bool {
    matches!(plan.version, AppInfoVersion::V41 | AppInfoVersion::V42)
        && (!plan.shards.is_empty() || !plan.monolithic_apps.is_empty())
}

pub fn apply_summary(plan: &ApplyPlan, s: &Strings) -> String {
    let apps = s.app_count(plan.total_changed_apps());
    let mut summary = if !plan.shards.is_empty() {
        let shards = s.shard_count(plan.total_changed_shards());
        if s.zh() {
            format!("{apps}，共 {shards}")
        } else {
            format!("{apps} across {shards}")
        }
    } else if plan.monolithic_apps.is_empty() {
        apps
    } else if s.zh() {
        format!("{apps}，位于 appinfo.vdf")
    } else {
        format!("{apps} in appinfo.vdf")
    };
    if !plan.artwork_changes.is_empty() {
        summary.push_str(&format!(
            "  ·  {}",
            s.artwork_count(plan.artwork_changes.len())
        ));
    }
    summary
}

pub fn artwork_only(backup: &BackupManifest) -> bool {
    backup.shards.is_empty() && backup.monolithic.is_none() && backup.artwork.is_some()
}

pub fn backup_compatible(backup: &BackupManifest, version: Option<AppInfoVersion>) -> bool {
    artwork_only(backup) || version == Some(backup.appinfo_version())
}

pub fn backup_badge(backup: &BackupManifest, s: &Strings) -> String {
    let version = version_label(backup.appinfo_version());
    if artwork_only(backup) {
        s.artwork.into()
    } else if backup.artwork.is_some() {
        format!("{version} + {}", s.artwork)
    } else {
        version.into()
    }
}

pub fn backup_summary(backup: &BackupManifest, s: &Strings) -> String {
    let mut parts = vec![];
    if let Some(record) = &backup.monolithic {
        parts.push(format!("appinfo.vdf ({})", version_label(record.version)));
    } else if !backup.shards.is_empty() {
        parts.push(s.shard_count(backup.shards.len()));
    }
    if let Some(art) = &backup.artwork {
        parts.push(s.artwork_count(art.slot_count()));
        if !art.icons.is_empty() {
            parts.push(format!("{} · {}", s.icon, s.icon_cache));
        }
        if let Some(id) = &art.account_id {
            parts.push(format!("{} {id}", s.steam_account));
        }
    }
    parts.join("  ·  ")
}

pub fn changed_files(report: &ApplyReport, s: &Strings) -> String {
    let mut lines = vec![];
    if report.touched_monolithic {
        lines.push(format!("{}  ·  appinfo.vdf", s.changed_file));
    } else if !report.touched_shards.is_empty() {
        lines.push(format!(
            "{}  ·  {}",
            s.changed_shards,
            shard_names(&report.touched_shards)
        ));
    }
    if !report.artwork_changes.is_empty() {
        let files = report
            .artwork_changes
            .iter()
            .flat_map(|change| change.target_path.iter().chain(&change.remove_files));
        lines.push(format!(
            "{}  ·  {}",
            s.artwork_count(report.artwork_changes.len()),
            artwork_targets(
                &report.artwork_changes,
                report.artwork_account_id.as_deref(),
                s
            )
        ));
        lines.push(filenames(files));
    }
    lines.join("\n")
}

pub fn restored_files(report: &RestoreReport, s: &Strings) -> String {
    let mut lines = vec![];
    if report.restored_monolithic {
        lines.push(format!("{}  ·  appinfo.vdf", s.restored));
    } else if !report.restored_shards.is_empty() {
        lines.push(format!(
            "{}  ·  {}",
            s.restored_shards,
            shard_names(&report.restored_shards)
        ));
    }
    if report.restored_artwork_slots != 0 {
        lines.push(format!(
            "{}  ·  {}",
            s.restored,
            s.artwork_count(report.restored_artwork_slots)
        ));
    }
    lines.join("\n")
}

fn shard_names(shards: &[u8]) -> String {
    shards
        .iter()
        .copied()
        .map(smf_vdf::shard_filename)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn install_status(detail: &AppDetail, s: &Strings) -> String {
    match (detail.installed, detail.size_on_disk) {
        (false, _) => s.not_installed.into(),
        (true, None) => s.installed.into(),
        (true, Some(bytes)) => {
            format!("{} ({:.2} GiB)", s.installed, bytes as f64 / 1_073_741_824.)
        }
    }
}

pub fn date(seconds: i32) -> String {
    jiff::Timestamp::from_second(seconds.into())
        .expect("all i32 timestamps are representable")
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date()
        .to_string()
}

pub fn display(value: Option<&str>) -> String {
    match value {
        None => "—".into(),
        Some("") => "\"\"".into(),
        Some(text) => text.to_owned(),
    }
}

pub struct Field {
    pub label: String,
    pub original: Option<String>,
    pub effective: Option<String>,
}

pub fn metadata_fields(
    before: &AppMetadataView,
    after: &AppMetadataView,
    s: &Strings,
) -> Vec<Field> {
    fn date_value(timestamp: i32) -> String {
        format!("{}  ({timestamp})", date(timestamp))
    }

    let mut fields = Vec::new();
    let mut push = |label: &str, original, effective| {
        fields.push(Field {
            label: label.to_owned(),
            original,
            effective,
        });
    };
    for (label, a, b) in [
        (s.name, &before.name, &after.name),
        (s.sort_as, &before.sort_as, &after.sort_as),
        (s.kind, &before.app_type, &after.app_type),
        (s.developer, &before.developer, &after.developer),
        (s.publisher, &before.publisher, &after.publisher),
        (s.os, &before.oslist, &after.oslist),
        (
            s.controller,
            &before.controller_support,
            &after.controller_support,
        ),
        (s.release_state, &before.release_state, &after.release_state),
        (s.install_dir, &before.installdir, &after.installdir),
        (s.icon, &before.icon, &after.icon),
    ] {
        push(label, a.clone(), b.clone());
    }
    push(
        s.steam_release,
        before.steam_release_date.map(date_value),
        after.steam_release_date.map(date_value),
    );
    push(
        s.original_release,
        before.original_release_date.map(date_value),
        after.original_release_date.map(date_value),
    );
    push(
        s.parent_app,
        before.parent_appid.map(|n| n.to_string()),
        after.parent_appid.map(|n| n.to_string()),
    );
    let languages: BTreeSet<_> = before
        .localized_names
        .keys()
        .chain(after.localized_names.keys())
        .collect();
    for language in languages {
        push(
            &format!("{} · {language}", s.name),
            before.localized_names.get(language).cloned(),
            after.localized_names.get(language).cloned(),
        );
    }
    fields
}

pub struct VdfLine {
    pub depth: usize,
    pub path: Vec<String>,
    pub input: Option<(RawValueType, String)>,
    pub addressable: bool,
    pub key: String,
    pub kind: &'static str,
    pub value: String,
}

pub struct VdfTree {
    pub lines: Vec<VdfLine>,
    pub widest: Option<usize>,
}

fn vdf_value(value: &VdfValue) -> (&'static str, String) {
    match value {
        VdfValue::Map(map) => ("Map", format!("{{ {} }}", map.len())),
        VdfValue::String(text) => ("String", format!("{text:?}")),
        VdfValue::RawString(bytes) => ("RawString", format!("{bytes:02X?}")),
        VdfValue::Int32(n) => ("Int32", n.to_string()),
        VdfValue::Float32(n) => ("Float32", format!("{n:?}")),
        VdfValue::Pointer(n) => ("Pointer", format!("0x{n:08x}")),
        VdfValue::WideString(words) => (
            "WideString",
            match String::from_utf16(words) {
                Ok(text) => format!("{text:?}"),
                Err(_) => format!("{words:04X?}"),
            },
        ),
        VdfValue::Color(bytes) => ("Color", format!("{bytes:?}")),
        VdfValue::Uint64(n) => ("Uint64", n.to_string()),
    }
}

pub fn vdf_tree(map: &VdfMap) -> VdfTree {
    fn collect(
        map: &VdfMap,
        path: &mut Vec<String>,
        parent_addressable: bool,
        lines: &mut Vec<VdfLine>,
    ) {
        let mut seen = BTreeSet::new();
        for (key, value) in map.entries() {
            // Core path lookup addresses the first occurrence, never a later duplicate.
            let addressable = parent_addressable
                && seen.insert(key)
                && !key.contains('/')
                && !key.trim().is_empty();
            path.push(key.clone());
            let (kind, text) = vdf_value(value);
            lines.push(VdfLine {
                depth: path.len() - 1,
                path: path.clone(),
                input: RawValueType::for_leaf(value),
                addressable,
                key: key.escape_debug().to_string(),
                kind,
                value: text,
            });
            if let VdfValue::Map(children) = value {
                collect(children, path, addressable, lines);
            }
            path.pop();
        }
    }
    let mut lines = Vec::new();
    collect(map, &mut Vec::new(), true, &mut lines);
    // UniformList measures a single row for horizontal scrolling.
    let widest = lines
        .iter()
        .enumerate()
        .max_by_key(|(_, line)| {
            line.depth * 2 + line.key.len() + line.kind.len() + line.value.len()
        })
        .map(|(index, _)| index);
    VdfTree { lines, widest }
}

pub fn diff_value(value: Option<&VdfValue>, s: &Strings) -> String {
    match value {
        None => s.absent.into(),
        Some(VdfValue::Map(map)) => {
            let values = map
                .entries()
                .iter()
                .map(|(key, v)| format!("{key:?} = {}", diff_value(Some(v), s)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("Map {{ {values} }}")
        }
        Some(value) => {
            let (kind, text) = vdf_value(value);
            format!("{kind}  {text}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::EN;

    #[test]
    fn utc_dates_and_empty_fields_are_unambiguous() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(-1), "1969-12-31");
        assert_eq!(date(i32::MAX), "2038-01-19");
        assert_ne!(display(None), display(Some("")));
    }

    #[test]
    fn raw_tree_retains_key_order_duplicates_types_and_escaped_values() {
        let mut map = VdfMap::new();
        map.set_path(&["A", "B"], VdfValue::String("line one\nline two".into()))
            .unwrap();
        map.entries_mut().push(("A".into(), VdfValue::Int32(-42)));
        map.set("C", VdfValue::WideString(vec![0xD800]));
        map.set("D", VdfValue::RawString(vec![0xff, 0x01]));
        let tree = vdf_tree(&map);
        let lines = tree.lines;
        assert_eq!(tree.widest, Some(1));
        assert_eq!(
            lines.iter().map(|line| line.depth).collect::<Vec<_>>(),
            [0, 1, 0, 0, 0]
        );
        assert_eq!(lines[0].key, lines[2].key);
        assert_eq!(lines[1].path, ["A", "B"]);
        assert!(lines[1].addressable);
        assert_eq!(
            lines[1].input,
            Some((RawValueType::String, "line one\nline two".into()))
        );
        assert!(!lines[2].addressable);
        assert_eq!(lines[0].kind, "Map");
        assert_eq!(lines[1].value, "\"line one\\nline two\"");
        assert_eq!(lines[2].kind, "Int32");
        assert_eq!(lines[3].value, "[D800]");
        assert_eq!(lines[4].value, "[FF, 01]");
        let preview = diff_value(Some(&VdfValue::Map(map)), &EN);
        assert!(preview.contains("Int32  -42"));
        assert!(preview.contains("WideString  [D800]"));
        assert_ne!(
            diff_value(None, &EN),
            diff_value(Some(&VdfValue::String(String::new())), &EN)
        );
    }
}
