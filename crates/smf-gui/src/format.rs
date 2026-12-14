use std::collections::BTreeSet;

use crate::editor::RawValueType;
use smf_core::{
    AppDetail, AppInfoVersion, AppMetadataView, ApplyPlan, ApplyReport, BackupManifest,
    CatalogSort, RestoreReport, VdfMap, VdfValue,
};

pub const SORTS: [(CatalogSort, &str); 4] = [
    (CatalogSort::NameAsc, "Name"),
    (CatalogSort::AppIdAsc, "AppID"),
    (CatalogSort::InstalledFirst, "Installed"),
    (CatalogSort::ModifiedFirst, "Modified"),
];

pub fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

pub fn app_ids(ids: &[u32]) -> String {
    if ids.is_empty() {
        "None".into()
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

pub fn apply_summary(plan: &ApplyPlan) -> String {
    let apps = count(plan.total_changed_apps(), "app");
    if plan.version == AppInfoVersion::V42 {
        format!(
            "{apps} across {}",
            count(plan.total_changed_shards(), "shard")
        )
    } else {
        format!("{apps} in appinfo.vdf")
    }
}

pub fn backup_summary(backup: &BackupManifest) -> String {
    match &backup.monolithic {
        Some(record) => format!("appinfo.vdf ({})", version_label(record.version)),
        None => count(backup.shards.len(), "shard"),
    }
}

pub fn changed_files(report: &ApplyReport) -> String {
    if report.touched_monolithic {
        "Changed file  ·  appinfo.vdf".into()
    } else {
        format!("Changed shards  ·  {}", shard_names(&report.touched_shards))
    }
}

pub fn restored_files(report: &RestoreReport) -> String {
    if report.restored_monolithic {
        "Restored  ·  appinfo.vdf".into()
    } else {
        format!(
            "Restored shards  ·  {}",
            shard_names(&report.restored_shards)
        )
    }
}

fn shard_names(shards: &[u8]) -> String {
    shards
        .iter()
        .copied()
        .map(smf_vdf::shard_filename)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn install_status(detail: &AppDetail) -> String {
    match (detail.installed, detail.size_on_disk) {
        (false, _) => "Not Installed".into(),
        (true, None) => "Installed".into(),
        (true, Some(bytes)) => format!("Installed ({:.2} GiB)", bytes as f64 / 1_073_741_824.),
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

pub fn metadata_fields(before: &AppMetadataView, after: &AppMetadataView) -> Vec<Field> {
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
        ("Name", &before.name, &after.name),
        ("Sort As", &before.sort_as, &after.sort_as),
        ("Type", &before.app_type, &after.app_type),
        ("Developer", &before.developer, &after.developer),
        ("Publisher", &before.publisher, &after.publisher),
        ("OS", &before.oslist, &after.oslist),
        (
            "Controller Support",
            &before.controller_support,
            &after.controller_support,
        ),
        ("Release State", &before.release_state, &after.release_state),
        ("Install Directory", &before.installdir, &after.installdir),
        ("Icon", &before.icon, &after.icon),
    ] {
        push(label, a.clone(), b.clone());
    }
    push(
        "Steam Release",
        before.steam_release_date.map(date_value),
        after.steam_release_date.map(date_value),
    );
    push(
        "Original Release",
        before.original_release_date.map(date_value),
        after.original_release_date.map(date_value),
    );
    push(
        "Parent AppID",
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
            &format!("Name · {language}"),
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

pub fn diff_value(value: Option<&VdfValue>) -> String {
    match value {
        None => "(absent)".into(),
        Some(VdfValue::Map(map)) => {
            let values = map
                .entries()
                .iter()
                .map(|(key, v)| format!("{key:?} = {}", diff_value(Some(v))))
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
        let preview = diff_value(Some(&VdfValue::Map(map)));
        assert!(preview.contains("Int32  -42"));
        assert!(preview.contains("WideString  [D800]"));
        assert_ne!(
            diff_value(None),
            diff_value(Some(&VdfValue::String(String::new())))
        );
    }
}
