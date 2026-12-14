use smf_vdf::{VdfMap, VdfValue};

use super::text;
use crate::{
    AppMetadataView, LaunchEntry, apply_association_role, apply_launch_entries,
    extract_associations, extract_launch_entries, extract_metadata,
};

const ASSOCIATIONS: &[&str] = &["appinfo", "common", "associations"];

fn association(role: &str, name: &str) -> VdfMap {
    let mut item = VdfMap::new();
    item.set("type", text(role));
    item.set("name", text(name));
    item
}

#[test]
fn association_edits_replace_only_the_role_at_its_first_position() {
    let mut vdf = VdfMap::new();
    let mut franchise = association("franchise", "Series");
    franchise
        .entries_mut()
        .push(("name".into(), VdfValue::RawString(vec![255])));
    let mut publisher = association("publisher", "Pub");
    publisher
        .set_path(&["opaque", "id"], VdfValue::Uint64(7))
        .unwrap();
    let mut list = VdfMap::new();
    for (id, entry) in [
        ("1", franchise.clone()),
        ("3", association("Developer", "Old")),
        ("8", publisher.clone()),
        ("9", association("developer", "Other")),
    ] {
        list.set(id, VdfValue::Map(entry));
    }
    vdf.set_path(ASSOCIATIONS, VdfValue::Map(list)).unwrap();
    assert_eq!(extract_associations(&vdf, "developer"), ["Old", "Other"]);
    assert_eq!(extract_metadata(1, &vdf).developer.as_deref(), Some("Old"));
    apply_association_role(&mut vdf, "developer", &["A".into(), "".into(), "B".into()]).unwrap();
    let mut expected = VdfMap::new();
    expected.set("0", VdfValue::Map(franchise));
    expected.set("1", VdfValue::Map(association("developer", "A")));
    expected.set("2", VdfValue::Map(association("developer", "B")));
    expected.set("3", VdfValue::Map(publisher));
    assert_eq!(
        vdf.get_path(ASSOCIATIONS),
        Some(&VdfValue::Map(expected.clone()))
    );
    apply_association_role(&mut vdf, "publisher", &["New".into()]).unwrap();
    expected.set("3", VdfValue::Map(association("publisher", "New")));
    assert_eq!(vdf.get_path(ASSOCIATIONS), Some(&VdfValue::Map(expected)));
    assert_eq!(extract_associations(&vdf, "DEVELOPER"), ["A", "B"]);
}

#[test]
fn associations_are_created_appended_and_removed_without_empty_placeholders() {
    let mut vdf = VdfMap::new();
    apply_association_role(&mut vdf, "publisher", &[]).unwrap();
    assert!(vdf.is_empty());
    apply_association_role(&mut vdf, "developer", &["A".into()]).unwrap();
    apply_association_role(&mut vdf, "publisher", &["B".into()]).unwrap();
    assert_eq!(
        vdf.get_path(&["appinfo", "common", "associations", "1", "name"]),
        Some(&text("B"))
    );
    apply_association_role(&mut vdf, "developer", &[]).unwrap();
    assert_eq!(
        vdf.get_path(&["appinfo", "common", "associations", "0", "name"]),
        Some(&text("B"))
    );
    apply_association_role(&mut vdf, "publisher", &[String::new()]).unwrap();
    assert!(vdf.get_path(ASSOCIATIONS).is_none());
}

#[test]
fn invalid_associations_are_rejected_before_editing() {
    let mut vdf = VdfMap::new();
    for (role, name) in [("", "Dev"), ("dev\0", "Dev"), ("developer", "D\0ev")] {
        assert!(apply_association_role(&mut vdf, role, &[name.into()]).is_err());
        assert!(vdf.is_empty());
    }
    vdf.set_path(ASSOCIATIONS, text("unknown")).unwrap();
    assert!(apply_association_role(&mut vdf, "publisher", &["Pub".into()]).is_err());
    assert_eq!(vdf.get_path(ASSOCIATIONS), Some(&text("unknown")));
}

#[test]
fn common_fields_dates_and_company_fallbacks() {
    let mut vdf = VdfMap::new();
    for (key, value) in [
        ("name", "Test Game"),
        ("sort_as", "Game"),
        ("type", "game"),
        ("developer", "fallback"),
        ("oslist", "linux,windows"),
        ("original_release_date", "901"),
        ("icon", "image"),
        ("controller_support", "full"),
        ("ReleaseState", "released"),
        ("parent", "4000000000"),
    ] {
        vdf.set_path(&["appinfo", "common", key], text(value))
            .unwrap();
    }
    for (lang, value) in [
        ("schinese", text("测试")),
        ("english", text("Test")),
        ("invalid", VdfValue::Int32(0)),
    ] {
        vdf.set_path(&["appinfo", "common", "name_localized", lang], value)
            .unwrap();
    }
    vdf.set_path(
        &["appinfo", "common", "steam_release_date"],
        VdfValue::Int32(1234),
    )
    .unwrap();
    for (key, value) in [("type", "publisher"), ("name", "Publisher")] {
        vdf.set_path(
            &["appinfo", "common", "associations", "0", key],
            text(value),
        )
        .unwrap();
    }
    vdf.set_path(&["appinfo", "extended", "developer"], text("Studio"))
        .unwrap();
    vdf.set_path(&["appinfo", "config", "installdir"], text("Games"))
        .unwrap();
    assert_eq!(
        extract_metadata(1, &vdf),
        AppMetadataView {
            appid: 1,
            name: Some("Test Game".into()),
            sort_as: Some("Game".into()),
            app_type: Some("game".into()),
            developer: Some("Studio".into()),
            publisher: Some("Publisher".into()),
            oslist: Some("linux,windows".into()),
            steam_release_date: Some(1234),
            original_release_date: Some(901),
            installdir: Some("Games".into()),
            icon: Some("image".into()),
            controller_support: Some("full".into()),
            release_state: Some("released".into()),
            parent_appid: Some(4000000000),
            list_of_dlc: Vec::new(),
            localized_names: [
                ("english".into(), "Test".into()),
                ("schinese".into(), "测试".into())
            ]
            .into(),
            launch_entries: Vec::new(),
        }
    );
    for (id, expected) in [(123, Some(123)), (-1, None)] {
        vdf.set_path(&["appinfo", "common", "parent"], VdfValue::Int32(id))
            .unwrap();
        assert_eq!(extract_metadata(1, &vdf).parent_appid, expected);
    }
    vdf.remove_path(&["appinfo", "extended"]);
    assert_eq!(
        extract_metadata(1, &vdf).developer.as_deref(),
        Some("fallback")
    );
}

#[test]
fn dlc_metadata_prefers_valid_common_parents_and_keeps_list_order() {
    let mut vdf = VdfMap::new();
    let parent = &["appinfo", "common", "parent"];
    let fallback = &["appinfo", "extended", "dlcforappid"];
    vdf.set_path(
        &["appinfo", "extended", "listofdlc"],
        text(" 91, 0, 4, , 091, -1, invalid, 4294967296, 4294967295, 4,"),
    )
    .unwrap();
    vdf.set_path(fallback, VdfValue::Int32(55)).unwrap();
    let metadata = extract_metadata(1, &vdf);
    assert_eq!(metadata.list_of_dlc, [91, 4, u32::MAX]);
    assert_eq!(metadata.parent_appid, Some(55));
    for value in [VdfValue::Uint64(88), VdfValue::Int32(88), text(" 88 ")] {
        vdf.set_path(parent, value).unwrap();
        assert_eq!(extract_metadata(1, &vdf).parent_appid, Some(88));
    }
    for value in [
        VdfValue::Int32(-1),
        VdfValue::Uint64(u64::MAX),
        text("0"),
        text("invalid"),
    ] {
        vdf.set_path(parent, value).unwrap();
        assert_eq!(extract_metadata(1, &vdf).parent_appid, Some(55));
    }
    for value in [text("77"), VdfValue::Uint64(77)] {
        vdf.set_path(fallback, value).unwrap();
        assert_eq!(extract_metadata(1, &vdf).parent_appid, Some(77));
    }
    vdf.set_path(fallback, VdfValue::Uint64(0)).unwrap();
    assert_eq!(extract_metadata(1, &vdf).parent_appid, None);
}

#[test]
fn launch_edits_preserve_nested_unknowns_duplicate_keys_and_unedited_types() {
    let mut raw = VdfMap::new();
    raw.set("description", text("Start"));
    raw.set("executable", text("game.bin"));
    raw.set("realm", VdfValue::Int32(1));
    raw.entries_mut()
        .push(("realm".into(), VdfValue::RawString(vec![255])));
    raw.set_path(&["description_loc", "de"], VdfValue::WideString(vec![123]))
        .unwrap();
    raw.set("type", text("default"));
    raw.set("arguments", text("-x"));
    raw.set("workingdir", text("bin"));
    raw.set_path(&["config", "oslist"], text("linux")).unwrap();
    raw.set_path(&["config", "future"], VdfValue::Color([1, 2, 3, 4]))
        .unwrap();
    raw.set_path(&["config", "osarch"], text("64")).unwrap();
    raw.set_path(&["config", "ownsdlc"], VdfValue::Int32(99))
        .unwrap();
    raw.set_path(&["config", "betakey"], text("beta")).unwrap();
    let path = &["appinfo", "config", "launch", "7"];
    let mut vdf = VdfMap::new();
    vdf.set_path(path, VdfValue::Map(raw.clone())).unwrap();
    let original = vdf.clone();
    let mut entries = extract_metadata(7, &vdf).launch_entries;
    let mut extras = VdfMap::new();
    extras.set("realm", VdfValue::Int32(1));
    extras
        .entries_mut()
        .push(("realm".into(), VdfValue::RawString(vec![255])));
    extras
        .set_path(&["description_loc", "de"], VdfValue::WideString(vec![123]))
        .unwrap();
    extras
        .set_path(&["config", "future"], VdfValue::Color([1, 2, 3, 4]))
        .unwrap();
    assert_eq!(
        entries,
        [LaunchEntry {
            id: "7".into(),
            executable: "game.bin".into(),
            arguments: Some("-x".into()),
            workingdir: Some("bin".into()),
            description: Some("Start".into()),
            launch_type: Some("default".into()),
            oslist: Some("linux".into()),
            osarch: Some("64".into()),
            betakey: Some("beta".into()),
            ownsdlc: Some("99".into()),
            extra_fields: extras,
        }]
    );
    apply_launch_entries(&mut vdf, &entries).unwrap();
    assert_eq!(vdf, original);
    entries[0].arguments = None;
    entries[0].executable = "start.bin".into();
    entries[0].oslist = Some("windows".into());
    entries[0].betakey = None;
    apply_launch_entries(&mut vdf, &entries).unwrap();
    raw.remove("arguments");
    raw.set("executable", text("start.bin"));
    raw.set_path(&["config", "oslist"], text("windows"))
        .unwrap();
    raw.remove_path(&["config", "betakey"]);
    assert_eq!(vdf.get_path(path), Some(&VdfValue::Map(raw)));
    assert_eq!(extract_launch_entries(&vdf), entries);
}

#[test]
fn menu_replacement_keeps_requested_order_and_removes_omitted_items() {
    let mut vdf = VdfMap::new();
    let mut entries = ["5", "1"].map(|id| LaunchEntry {
        id: id.into(),
        executable: format!("run{id}"),
        oslist: Some("linux".into()),
        ..LaunchEntry::default()
    });
    entries[0]
        .extra_fields
        .set_path(&["config", "custom"], text("x"))
        .unwrap();
    apply_launch_entries(&mut vdf, &entries).unwrap();
    assert_eq!(extract_launch_entries(&vdf), entries);
    entries[1].oslist = None;
    apply_launch_entries(&mut vdf, &entries[1..]).unwrap();
    assert_eq!(extract_launch_entries(&vdf), entries[1..]);
    assert!(
        vdf.get_path(&["appinfo", "config", "launch", "1", "config"])
            .is_none()
    );
}
