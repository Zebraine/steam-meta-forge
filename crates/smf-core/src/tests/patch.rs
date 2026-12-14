use std::fs;

use smf_vdf::{VdfMap, VdfValue};
use tempfile::tempdir;

use super::{NAME, text};
use crate::{
    AppPatch, CoreError, LaunchEntry, PATCH_SCHEMA_VERSION, PatchOp, PatchSet, PatchValue,
    apply_app_patch, extract_associations, extract_launch_entries,
};

#[test]
fn schema_one_legacy_operations_still_load_and_apply_unchanged() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("legacy.json");
    fs::write(&path, r#"{
        "schema_version":1,"apps":{"42":{"appid":42,"ops":[
            {"op":"set","path":["appinfo","extended","developer"],"value":{"type":"string","value":"Old"}},
            {"op":"remove","path":["obsolete"]},
            {"op":"replace_launch_entries","entries":[{"id":"0","executable":"game"}]}
        ]}}
    }"#).unwrap();
    let patches = PatchSet::load_from_file(&path).unwrap();
    let mut vdf = VdfMap::new();
    vdf.set("obsolete", text("x"));
    assert!(apply_app_patch(&mut vdf, &patches.apps[&42]).unwrap());
    assert_eq!(
        vdf.get_path(&["appinfo", "extended", "developer"]),
        Some(&text("Old"))
    );
    assert!(extract_associations(&vdf, "developer").is_empty());
    assert!(vdf.get("obsolete").is_none());
    assert_eq!(extract_launch_entries(&vdf)[0].executable, "game");
}

#[test]
fn company_operations_round_trip_and_revert_independently_of_other_targets() {
    let mut patches = PatchSet::default();
    patches.set_launch_entries(42, vec![]);
    patches.remove_field(42, NAME);
    patches.set_association(42, "franchise", vec!["Series".into()]);
    let unrelated = patches.clone();
    patches.set_association(42, "DEVELOPER", vec!["Old".into()]);
    patches.set_company(42, "developer", "Studio");
    patches.set_company(42, "publisher", "Pub");
    assert_eq!(patches.apps[&42].ops.len(), 7);
    let json = serde_json::to_value(&patches).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(
        json["apps"]["42"]["ops"][4],
        serde_json::json!({
            "op":"set_association", "role":"developer", "names":["Studio"]
        })
    );
    assert_eq!(serde_json::from_value::<PatchSet>(json).unwrap(), patches);
    let mut vdf = VdfMap::new();
    apply_app_patch(&mut vdf, &patches.apps[&42]).unwrap();
    for (role, name) in [("developer", "Studio"), ("publisher", "Pub")] {
        assert_eq!(
            vdf.get_path(&["appinfo", "extended", role]),
            Some(&text(name))
        );
        assert_eq!(extract_associations(&vdf, role), [name]);
    }
    assert!(!apply_app_patch(&mut vdf, &patches.apps[&42]).unwrap());
    patches.set_company(42, "developer", "");
    assert!(
        matches!(patches.apps[&42].ops.last(), Some(PatchOp::SetAssociation { names, .. }) if names.is_empty())
    );
    apply_app_patch(&mut vdf, &patches.apps[&42]).unwrap();
    assert_eq!(
        vdf.get_path(&["appinfo", "extended", "developer"]),
        Some(&text(""))
    );
    assert!(extract_associations(&vdf, "developer").is_empty());
    assert_eq!(extract_associations(&vdf, "publisher"), ["Pub"]);
    patches.revert_company(42, "developer");
    assert_eq!(patches.apps[&42].ops.len(), 5);
    patches.remove_field(42, ["appinfo", "extended", "publisher"]);
    patches.set_association(42, "PUBLISHER", vec!["Other".into()]);
    patches.revert_company(42, "publisher");
    assert_eq!(patches, unrelated);
}

#[test]
fn tagged_json_round_trips_all_types_order_duplicates_and_launch_extras() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("nested").join("patch.json");
    let value = PatchValue::Map(vec![
        ("same".into(), PatchValue::Int32(-42)),
        ("same".into(), PatchValue::String("-42".into())),
        ("color".into(), PatchValue::Color([1, 2, 3, 4])),
        ("float".into(), PatchValue::Float32(-0.25)),
        ("pointer".into(), PatchValue::Pointer(u32::MAX)),
        ("id".into(), PatchValue::Uint64(u64::MAX)),
    ]);
    let vdf = value.to_vdf_value();
    assert_eq!(PatchValue::try_from(&vdf).unwrap(), value);
    let mut launch = LaunchEntry {
        id: "0".into(),
        executable: "run".into(),
        ..LaunchEntry::default()
    };
    launch
        .extra_fields
        .set("opaque", VdfValue::RawString(vec![255]));
    let mut set = PatchSet::new("custom");
    set.set_field(42, ["fields"], value);
    set.set_launch_entries(42, vec![launch]);
    set.remove_field(3, NAME);
    set.save_to_file(&path).unwrap();
    let json = fs::read_to_string(&path).unwrap();
    assert!(json.contains("\"type\": \"int32\""));
    assert!(json.contains("\"op\": \"replace_launch_entries\""));
    let loaded = PatchSet::load_from_file(&path).unwrap();
    assert_eq!(loaded, set);
    let mut map = VdfMap::new();
    assert!(apply_app_patch(&mut map, &loaded.apps[&42]).unwrap());
    assert_eq!(map.get("fields"), Some(&vdf));
    assert_eq!(
        map.get_path(&["fields", "same"]),
        Some(&VdfValue::Int32(-42))
    );
    assert!(!apply_app_patch(&mut map, &loaded.apps[&42]).unwrap());
    for unsupported in [
        VdfValue::RawString(vec![255]),
        VdfValue::WideString(vec![1]),
    ] {
        assert!(matches!(
            PatchValue::try_from(&unsupported),
            Err(CoreError::InvalidPatch(_))
        ));
    }
}

#[test]
fn schema_defaults_and_rejection_of_unsupported_or_misrouted_patches() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("patch.json");
    fs::write(&path, r#"{"apps":{"3":{"appid":3,"ops":[]}}}"#).unwrap();
    let set = PatchSet::load_from_file(&path).unwrap();
    assert_eq!(set.schema_version, PATCH_SCHEMA_VERSION);
    assert_eq!(set.name, "default");
    assert!(set.apps[&3].enabled);
    assert_eq!(set.apps[&3].note, None);
    fs::write(&path, r#"{"schema_version":77,"apps":"future format"}"#).unwrap();
    assert!(matches!(
        PatchSet::load_from_file(&path),
        Err(CoreError::UnsupportedPatchSchema { version: 77 })
    ));
    fs::write(&path, r#"{"apps":{"3":{"appid":4,"ops":[]}}}"#).unwrap();
    assert!(matches!(
        PatchSet::load_from_file(&path),
        Err(CoreError::InvalidPatch(_))
    ));
}

#[test]
fn unrepresentable_floats_never_replace_a_readable_patch_file() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("patch.json");
    let original = PatchSet::default();
    original.save_to_file(&path).unwrap();
    let mut patch = original.clone();
    patch.set_field(7, ["x"], PatchValue::Float32(f32::INFINITY));
    assert!(patch.save_to_file(&path).is_err());
    assert_eq!(PatchSet::load_from_file(&path).unwrap(), original);
    let mut entry = LaunchEntry::default();
    entry
        .extra_fields
        .set("future", VdfValue::Float32(f32::NAN));
    patch.remove_app(7);
    patch.set_launch_entries(7, vec![entry]);
    assert!(patch.save_to_file(&path).is_err());
    assert_eq!(PatchSet::load_from_file(&path).unwrap(), original);
}

#[test]
fn editing_replaces_per_path_and_disabled_apps_are_ignored() {
    let mut vdf = VdfMap::new();
    vdf.set("old", text("old"));
    let mut patches = PatchSet::default();
    patches.set_field(1, NAME, PatchValue::String("before".into()));
    patches.set_field(1, NAME, PatchValue::String("after".into()));
    patches.set_field(1, ["old"], PatchValue::Int32(7));
    patches.remove_field(1, ["old"]);
    let entry = LaunchEntry {
        id: "0".into(),
        executable: "run".into(),
        ..LaunchEntry::default()
    };
    patches.set_launch_entries(1, Vec::new());
    patches.set_launch_entries(1, vec![entry.clone()]);
    patches.set_app_enabled(1, false);
    assert_eq!(patches.apps[&1].ops.len(), 3);
    let before = vdf.clone();
    assert!(!apply_app_patch(&mut vdf, &patches.apps[&1]).unwrap());
    assert_eq!(vdf, before);
    patches.set_app_enabled(1, true);
    assert!(apply_app_patch(&mut vdf, &patches.apps[&1]).unwrap());
    assert_eq!(vdf.get_path(NAME), Some(&text("after")));
    assert_eq!(vdf.get("old"), None);
    assert_eq!(extract_launch_entries(&vdf), [entry]);
    assert!(!apply_app_patch(&mut vdf, &patches.apps[&1]).unwrap());
    patches.remove_app(1);
    assert!(patches.apps.is_empty());
}

#[test]
fn ordered_ops_compare_final_state_and_fail_without_partial_edits() {
    let mut vdf = VdfMap::new();
    let mut patch = AppPatch {
        artwork: Default::default(),
        appid: 1,
        enabled: true,
        note: None,
        ops: vec![
            PatchOp::Set {
                path: vec!["x".into()],
                value: PatchValue::Int32(1),
            },
            PatchOp::Remove {
                path: vec!["x".into()],
            },
        ],
    };
    assert!(!apply_app_patch(&mut vdf, &patch).unwrap());
    patch.ops[1] = PatchOp::Remove { path: Vec::new() };
    assert!(matches!(
        apply_app_patch(&mut vdf, &patch),
        Err(CoreError::InvalidPatch(_))
    ));
    assert!(vdf.is_empty());
    patch.ops[1] = PatchOp::Set {
        path: vec!["x".into(), "y".into()],
        value: PatchValue::Int32(2),
    };
    assert!(matches!(
        apply_app_patch(&mut vdf, &patch),
        Err(CoreError::Vdf(_))
    ));
    assert!(vdf.is_empty());
}
