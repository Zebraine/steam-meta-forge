use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use smf_vdf::{VdfMap, VdfValue};

use crate::CoreError;

const LAUNCH_PATH: &[&str] = &["appinfo", "config", "launch"];
const ASSOCIATIONS_PATH: &[&str] = &["appinfo", "common", "associations"];

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchEntry {
    pub id: String,
    pub executable: String,
    pub arguments: Option<String>,
    pub workingdir: Option<String>,
    pub description: Option<String>,
    pub launch_type: Option<String>,
    pub oslist: Option<String>,
    pub osarch: Option<String>,
    pub betakey: Option<String>,
    pub ownsdlc: Option<String>,
    #[serde(default)]
    pub extra_fields: VdfMap,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct AppMetadataView {
    pub appid: u32,
    pub name: Option<String>,
    pub localized_names: BTreeMap<String, String>,
    pub sort_as: Option<String>,
    pub app_type: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub oslist: Option<String>,
    pub steam_release_date: Option<i32>,
    pub original_release_date: Option<i32>,
    pub installdir: Option<String>,
    pub icon: Option<String>,
    pub controller_support: Option<String>,
    pub release_state: Option<String>,
    pub parent_appid: Option<u32>,
    pub list_of_dlc: Vec<u32>,
    pub launch_entries: Vec<LaunchEntry>,
}

fn has_role(item: &VdfValue, role: &str) -> bool {
    item.as_map()
        .and_then(|map| map.get("type"))
        .and_then(VdfValue::as_str)
        .is_some_and(|kind| kind.eq_ignore_ascii_case(role))
}

fn association_names<'a>(vdf: &'a VdfMap, role: &str) -> impl Iterator<Item = &'a str> {
    vdf.get_path(ASSOCIATIONS_PATH)
        .and_then(VdfValue::as_map)
        .into_iter()
        .flat_map(VdfMap::entries)
        .filter(move |(_, item)| has_role(item, role))
        .filter_map(|(_, item)| item.as_map()?.get("name")?.as_str())
}

pub fn extract_associations(vdf: &VdfMap, role: &str) -> Vec<String> {
    association_names(vdf, role).map(str::to_owned).collect()
}

pub fn apply_association_role(
    vdf: &mut VdfMap,
    role: &str,
    names: &[String],
) -> Result<(), CoreError> {
    if role.is_empty() || role.contains('\0') || names.iter().any(|name| name.contains('\0')) {
        return Err(CoreError::InvalidPatch(
            "invalid association role or name".into(),
        ));
    }
    if vdf.get_path(ASSOCIATIONS_PATH).is_none() {
        if names.iter().all(String::is_empty) {
            return Ok(());
        }
        vdf.set_path(ASSOCIATIONS_PATH, VdfValue::Map(VdfMap::new()))?;
    }
    let Some(VdfValue::Map(associations)) = vdf.get_path_mut(ASSOCIATIONS_PATH) else {
        return Err(CoreError::InvalidPatch(
            "expected an associations map".into(),
        ));
    };
    let replacements = names.iter().filter(|name| !name.is_empty()).map(|name| {
        let mut item = VdfMap::new();
        item.set("type", VdfValue::String(role.into()));
        item.set("name", VdfValue::String(name.clone()));
        (String::new(), VdfValue::Map(item))
    });
    // Keep the other entries intact, including duplicate keys and opaque values.
    let entries = associations.entries_mut();
    let first = entries
        .iter()
        .position(|(_, item)| has_role(item, role))
        .unwrap_or(entries.len());
    entries.retain(|(_, item)| !has_role(item, role));
    entries.splice(first..first, replacements);
    for (index, (key, _)) in entries.iter_mut().enumerate() {
        *key = index.to_string();
    }
    if entries.is_empty() {
        vdf.remove_path(ASSOCIATIONS_PATH);
    }
    Ok(())
}

pub(crate) fn company<'a>(vdf: &'a VdfMap, role: &str) -> Option<&'a str> {
    vdf.get_path(&["appinfo", "extended", role])
        .and_then(VdfValue::as_str)
        .or_else(|| vdf.get_path(&["appinfo", "common", role])?.as_str())
        .or_else(|| association_names(vdf, role).next())
}

fn app_id(value: &VdfValue) -> Option<u32> {
    let id = match value {
        VdfValue::Int32(id) => u32::try_from(*id).ok()?,
        VdfValue::Uint64(id) => u32::try_from(*id).ok()?,
        VdfValue::String(id) => id.trim().parse().ok()?,
        _ => return None,
    };
    (id != 0).then_some(id)
}

pub(crate) struct DlcLinks {
    pub parent_appid: Option<u32>,
    pub dlc_for_appid: Option<u32>,
    pub list_of_dlc: Vec<u32>,
}

pub(crate) fn dlc_links(vdf: &VdfMap) -> DlcLinks {
    let extended = vdf
        .get_path(&["appinfo", "extended"])
        .and_then(VdfValue::as_map);
    let dlc_for_appid = extended.and_then(|m| m.get("dlcforappid")).and_then(app_id);
    let parent_appid = vdf
        .get_path(&["appinfo", "common", "parent"])
        .and_then(app_id)
        .or(dlc_for_appid);
    let mut seen = HashSet::new();
    let list_of_dlc = extended
        .and_then(|m| m.get("listofdlc"))
        .and_then(VdfValue::as_str)
        .into_iter()
        .flat_map(|list| list.split(','))
        .filter_map(|id| id.trim().parse::<u32>().ok())
        .filter(|&id| id != 0 && seen.insert(id))
        .collect();
    DlcLinks {
        parent_appid,
        dlc_for_appid,
        list_of_dlc,
    }
}

pub fn extract_metadata(appid: u32, vdf: &VdfMap) -> AppMetadataView {
    let common = |key| vdf.get_path(&["appinfo", "common", key]);
    let text = |key| common(key)?.as_str().map(str::to_owned);
    let date = |key| {
        let value = common(key)?;
        value.as_i32().or_else(|| value.as_str()?.parse().ok())
    };
    let mut localized_names = BTreeMap::new();
    if let Some(names) = common("name_localized").and_then(VdfValue::as_map) {
        for (lang, value) in names.entries() {
            if let Some(name) = value.as_str() {
                localized_names
                    .entry(lang.clone())
                    .or_insert_with(|| name.to_owned());
            }
        }
    }
    let links = dlc_links(vdf);
    AppMetadataView {
        appid,
        name: text("name"),
        localized_names,
        sort_as: text("sort_as"),
        app_type: text("type"),
        developer: company(vdf, "developer").map(str::to_owned),
        publisher: company(vdf, "publisher").map(str::to_owned),
        oslist: text("oslist"),
        steam_release_date: date("steam_release_date"),
        original_release_date: date("original_release_date"),
        installdir: vdf
            .get_path(&["appinfo", "config", "installdir"])
            .and_then(VdfValue::as_str)
            .map(str::to_owned),
        icon: text("icon"),
        controller_support: text("controller_support"),
        release_state: text("ReleaseState"),
        parent_appid: links.parent_appid,
        list_of_dlc: links.list_of_dlc,
        launch_entries: extract_launch_entries(vdf),
    }
}

// Leave unrecognized types and later occurrences of a key in the extra fields.
fn take_text(map: &mut VdfMap, key: &str) -> Option<String> {
    let text = match map.get(key)? {
        VdfValue::String(s) => s.clone(),
        VdfValue::Int32(n) => n.to_string(),
        VdfValue::Uint64(n) => n.to_string(),
        _ => return None,
    };
    map.remove(key);
    Some(text)
}

impl LaunchEntry {
    fn from_map(id: &str, map: &VdfMap) -> Self {
        let mut extra = map.clone();
        let mut entry = Self {
            id: id.to_owned(),
            executable: take_text(&mut extra, "executable").unwrap_or_default(),
            arguments: take_text(&mut extra, "arguments"),
            workingdir: take_text(&mut extra, "workingdir"),
            description: take_text(&mut extra, "description"),
            launch_type: take_text(&mut extra, "type"),
            ..Self::default()
        };
        if let Some(config) = extra.get_mut("config").and_then(VdfValue::as_map_mut) {
            let was_empty = config.is_empty();
            entry.oslist = take_text(config, "oslist");
            entry.osarch = take_text(config, "osarch");
            entry.betakey = take_text(config, "betakey");
            entry.ownsdlc = take_text(config, "ownsdlc");
            if !was_empty && config.is_empty() {
                extra.remove("config");
            }
        }
        entry.extra_fields = extra;
        entry
    }

    fn to_map(&self, original: Option<&VdfMap>) -> Result<VdfMap, CoreError> {
        // Reuse the original layout for ordinary edits, including integer-valued
        // filters and unknown keys interleaved with modeled fields.
        let previous = original.map(|m| Self::from_map(&self.id, m));
        let same_extras = previous
            .as_ref()
            .is_some_and(|p| p.extra_fields == self.extra_fields);
        let mut map = original
            .filter(|_| same_extras)
            .unwrap_or(&self.extra_fields)
            .clone();
        let empty = Self::default();
        let old = previous.as_ref().filter(|_| same_extras).unwrap_or(&empty);
        let fields = [
            (
                "executable",
                Some(&self.executable),
                same_extras.then_some(&old.executable),
            ),
            ("arguments", self.arguments.as_ref(), old.arguments.as_ref()),
            (
                "workingdir",
                self.workingdir.as_ref(),
                old.workingdir.as_ref(),
            ),
            (
                "description",
                self.description.as_ref(),
                old.description.as_ref(),
            ),
            ("type", self.launch_type.as_ref(), old.launch_type.as_ref()),
        ];
        for (key, value, before) in fields {
            update_field(&mut map, &[key], value, before)?;
        }
        for (key, value, before) in [
            ("oslist", &self.oslist, &old.oslist),
            ("osarch", &self.osarch, &old.osarch),
            ("betakey", &self.betakey, &old.betakey),
            ("ownsdlc", &self.ownsdlc, &old.ownsdlc),
        ] {
            update_field(&mut map, &["config", key], value.as_ref(), before.as_ref())?;
        }
        if self.extra_fields.get("config").is_none()
            && map
                .get("config")
                .and_then(VdfValue::as_map)
                .is_some_and(VdfMap::is_empty)
        {
            map.remove("config");
        }
        Ok(map)
    }
}

fn update_field(
    map: &mut VdfMap,
    path: &[&str],
    value: Option<&String>,
    before: Option<&String>,
) -> Result<(), CoreError> {
    if value != before {
        if let Some(value) = value {
            map.set_path(path, VdfValue::String(value.clone()))?;
        } else {
            map.remove_path(path);
        }
    }
    Ok(())
}

pub(crate) fn launch_maps(vdf: &VdfMap) -> impl Iterator<Item = (&str, &VdfMap)> {
    vdf.get_path(LAUNCH_PATH)
        .and_then(VdfValue::as_map)
        .into_iter()
        .flat_map(VdfMap::entries)
        .filter_map(|(id, item)| Some((id.as_str(), item.as_map()?)))
}

pub fn extract_launch_entries(vdf: &VdfMap) -> Vec<LaunchEntry> {
    launch_maps(vdf)
        .map(|(id, item)| LaunchEntry::from_map(id, item))
        .collect()
}

pub fn apply_launch_entries(vdf: &mut VdfMap, entries: &[LaunchEntry]) -> Result<(), CoreError> {
    let existing = vdf.get_path(LAUNCH_PATH).and_then(VdfValue::as_map);
    let mut launch = VdfMap::new();
    for entry in entries {
        let original = existing
            .and_then(|m| m.get(&entry.id))
            .and_then(VdfValue::as_map);
        let map = entry.to_map(original)?;
        launch
            .entries_mut()
            .push((entry.id.clone(), VdfValue::Map(map)));
    }
    vdf.set_path(LAUNCH_PATH, VdfValue::Map(launch))?;
    Ok(())
}
