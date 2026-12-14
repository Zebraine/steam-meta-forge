use super::*;
use crate::i18n::EN;
use smf_core::{AppArtwork, VdfMap, apply_association_role, diff_vdf, extract_associations};

const NAME: [&str; 3] = ["appinfo", "common", "name"];

fn detail(patches: &PatchSet) -> AppDetail {
    let mut raw = VdfMap::new();
    raw.set_path(&NAME, VdfValue::String("Local".into()))
        .unwrap();
    raw.set_path(
        &["appinfo", "common", "steam_release_date"],
        VdfValue::Int32(15),
    )
    .unwrap();
    detail_from_raw(patches, raw)
}

fn detail_from_raw(patches: &PatchSet, raw: VdfMap) -> AppDetail {
    let mut effective = raw.clone();
    let patch = patches.apps.get(&42).cloned();
    if let Some(p) = &patch {
        apply_app_patch(&mut effective, p).unwrap();
    }
    AppDetail {
        appid: 42,
        shard: Some(smf_vdf::shard_index_for_app(42)),
        version: smf_core::AppInfoVersion::V42,
        metadata: extract_metadata(42, &raw),
        effective_metadata: extract_metadata(42, &effective),
        artwork: AppArtwork::default(),
        official_artwork: AppArtwork::default(),
        custom_grid: Default::default(),
        pending_artwork_changes: Vec::new(),
        active_account: None,
        installed: false,
        install_folder: None,
        size_on_disk: None,
        pending_changes: diff_vdf(&raw, &effective),
        raw_vdf: raw,
        effective_vdf: effective,
        patch,
    }
}

#[test]
fn dates_are_validated_before_any_mutation() {
    let mut patches = PatchSet::default();
    patches.remove_field(42, ["custom"]);
    let app = detail(&patches);
    let before = patches.clone();
    let mut draft = MetadataDraft::from_detail(&app);
    draft.name = "Changed".into();
    draft.steam_release_date = "2147483648".into();
    assert!(
        apply_metadata_draft(&EN, &mut patches, &app, &draft)
            .unwrap_err()
            .contains("Steam Release")
    );
    draft.steam_release_date = "-1".into();
    draft.original_release_date = "3.5".into();
    assert!(
        apply_metadata_draft(&EN, &mut patches, &app, &draft)
            .unwrap_err()
            .contains("Original Release")
    );
    assert_eq!(patches, before);
}

#[test]
fn all_metadata_paths_and_note_round_trip_then_prune() {
    let mut patches = PatchSet::default();
    let app = detail(&patches);
    let original = MetadataDraft::from_detail(&app);
    assert!(!apply_metadata_draft(&EN, &mut patches, &app, &original).unwrap());
    let draft = MetadataDraft {
        name: "Test".into(),
        localized_names: BTreeMap::new(),
        sort_as: "test".into(),
        app_type: "Tool".into(),
        developer: "A".into(),
        publisher: "B".into(),
        oslist: "linux".into(),
        controller_support: "full".into(),
        release_state: "released".into(),
        installdir: "Game".into(),
        steam_release_date: i32::MIN.to_string(),
        original_release_date: i32::MAX.to_string(),
        note: "memo".into(),
    };
    assert!(apply_metadata_draft(&EN, &mut patches, &app, &draft).unwrap());
    assert_eq!(patches.apps[&42].ops.len(), 13);
    let edited = detail(&patches);
    assert_eq!(MetadataDraft::from_detail(&edited), draft);
    assert_eq!(
        edited
            .effective_vdf
            .get_path(&["appinfo", "extended", "developer"]),
        Some(&VdfValue::String("A".into()))
    );
    assert_eq!(
        edited
            .effective_vdf
            .get_path(&["appinfo", "common", "steam_release_date"]),
        Some(&VdfValue::Int32(i32::MIN))
    );
    assert!(!apply_metadata_draft(&EN, &mut patches, &edited, &draft).unwrap());
    assert!(apply_metadata_draft(&EN, &mut patches, &edited, &original).unwrap());
    assert!(patches.apps.is_empty());
}

#[test]
fn editing_and_reverting_companies_preserves_other_associations() {
    let mut patches = PatchSet::default();
    let mut raw = VdfMap::new();
    for (role, name) in [
        ("developer", "Old"),
        ("franchise", "Series"),
        ("publisher", "Press"),
    ] {
        apply_association_role(&mut raw, role, &[name.into()]).unwrap();
    }
    let app = detail_from_raw(&patches, raw.clone());
    let mut draft = MetadataDraft::from_detail(&app);
    draft.developer = "Studio".into();
    draft.publisher = "New".into();
    apply_metadata_draft(&EN, &mut patches, &app, &draft).unwrap();
    let edited = detail_from_raw(&patches, raw.clone());
    assert_eq!(patches.apps[&42].ops.len(), 4);
    for (role, name) in [("developer", "Studio"), ("publisher", "New")] {
        let path = ["appinfo", "extended", role];
        assert_eq!(
            patches.apps[&42]
                .ops
                .iter()
                .filter(|op| matches_path(op, &path))
                .count(),
            2
        );
        assert_eq!(
            edited
                .effective_vdf
                .get_path(&path)
                .and_then(VdfValue::as_str),
            Some(name)
        );
        assert_eq!(extract_associations(&edited.effective_vdf, role), [name]);
    }
    assert_eq!(
        extract_associations(&edited.effective_vdf, "franchise"),
        ["Series"]
    );
    draft.developer = "Old".into();
    apply_metadata_draft(&EN, &mut patches, &edited, &draft).unwrap();
    assert_eq!(patches.apps[&42].ops.len(), 2);
    assert!(
        patches.apps[&42]
            .ops
            .iter()
            .all(|op| matches_path(op, &["appinfo", "extended", "publisher"]))
    );
    let reverted = detail_from_raw(&patches, raw.clone());
    assert_eq!(
        extract_associations(&reverted.effective_vdf, "developer"),
        ["Old"]
    );
    revert_metadata_field(&mut patches, 42, &["appinfo", "extended", "publisher"]);
    assert!(patches.apps.is_empty());
    assert_eq!(detail_from_raw(&patches, raw.clone()).effective_vdf, raw);
}

#[test]
fn localized_names_edit_remove_new_and_existing_and_revert_independently() {
    let mut raw = VdfMap::new();
    for (lang, name) in [("schinese", "原名"), ("japanese", "元の名前")] {
        raw.set_path(&localized_path(lang), VdfValue::String(name.into()))
            .unwrap();
    }
    let mut patches = PatchSet::default();
    let app = detail_from_raw(&patches, raw.clone());
    let mut draft = MetadataDraft::from_detail(&app);
    draft
        .localized_names
        .insert("schinese".into(), "新名".into());
    draft.localized_names.remove("japanese");
    draft
        .localized_names
        .insert("pt_BR-2".into(), "Novo".into());
    apply_metadata_draft(&EN, &mut patches, &app, &draft).unwrap();
    let edited = detail_from_raw(&patches, raw.clone());
    assert_eq!(
        edited.effective_metadata.localized_names,
        draft.localized_names
    );
    assert_eq!(patches.apps[&42].ops.len(), 3);
    assert!(
        patches.apps[&42].ops.iter().any(
            |op| matches!(op, PatchOp::Remove { path } if path == &localized_path("japanese"))
        )
    );
    assert!(!apply_metadata_draft(&EN, &mut patches, &edited, &draft).unwrap());
    draft.localized_names.remove("pt_BR-2");
    apply_metadata_draft(&EN, &mut patches, &edited, &draft).unwrap();
    assert_eq!(patches.apps[&42].ops.len(), 2);
    assert!(
        !patches.apps[&42]
            .ops
            .iter()
            .any(|op| matches_path(op, &localized_path("pt_BR-2")))
    );
    revert_metadata_field(&mut patches, 42, &localized_path("japanese"));
    let reverted = detail_from_raw(&patches, raw.clone());
    assert_eq!(
        reverted.effective_metadata.localized_names["japanese"],
        "元の名前"
    );
    assert_eq!(
        reverted.effective_metadata.localized_names["schinese"],
        "新名"
    );
    revert_metadata_field(&mut patches, 42, &localized_path("schinese"));
    assert!(patches.apps.is_empty());
}

#[test]
fn invalid_localized_edits_reject_the_entire_draft_and_disabled_edits_remain_visible() {
    let mut patches = PatchSet::default();
    patches.set_field(
        42,
        localized_path("english"),
        PatchValue::String("Saved".into()),
    );
    patches.set_app_enabled(42, false);
    let app = detail(&patches);
    let draft = MetadataDraft::from_detail(&app);
    assert_eq!(draft.localized_names["english"], "Saved");
    assert!(app.effective_metadata.localized_names.is_empty());
    assert!(
        validate_localized_addition(&EN, draft.localized_names.keys(), "english", "Other").is_err()
    );
    let before = patches.clone();
    for (lang, name) in [
        ("", "x"),
        ("a/b", "x"),
        ("a b", "x"),
        ("中文", "x"),
        ("a\0b", "x"),
        ("English", "duplicate"),
        ("english", "bad\0value"),
        ("schinese", "bad\0value"),
    ] {
        let mut invalid = draft.clone();
        invalid.name = "Changed".into();
        invalid.developer = "Dev".into();
        invalid.localized_names.insert(lang.into(), name.into());
        assert!(apply_metadata_draft(&EN, &mut patches, &app, &invalid).is_err());
        assert_eq!(patches, before);
    }
    let mut duplicate = draft;
    duplicate
        .localized_names
        .insert("german".into(), "A".into());
    duplicate
        .localized_names
        .insert("German".into(), "B".into());
    assert_eq!(
        apply_metadata_draft(&EN, &mut patches, &app, &duplicate).unwrap_err(),
        EN.duplicate_language
    );
    assert_eq!(patches, before);
}

#[test]
fn clearing_date_reverting_field_and_reset_preserve_other_edits() {
    let mut patches = PatchSet::default();
    let app = detail(&patches);
    let mut draft = MetadataDraft::from_detail(&app);
    draft.steam_release_date.clear();
    draft.note = "memo".into();
    draft.name = "Test".into();
    apply_metadata_draft(&EN, &mut patches, &app, &draft).unwrap();
    revert_metadata_field(&mut patches, 42, &NAME);
    assert!(matches!(
        patches.apps[&42].ops.as_slice(),
        [PatchOp::Remove { .. }]
    ));
    toggle_app_patch_enabled(&mut patches, 42);
    let disabled = detail(&patches);
    assert_eq!(disabled.effective_metadata.steam_release_date, Some(15));
    assert!(
        MetadataDraft::from_detail(&disabled)
            .steam_release_date
            .is_empty()
    );
    revert_metadata_field(
        &mut patches,
        42,
        &["appinfo", "common", "steam_release_date"],
    );
    assert_eq!(patches.apps[&42].note.as_deref(), Some("memo"));
    assert!(!patches.apps[&42].enabled);
    drop_app_patch(&mut patches, 42);
    assert!(patches.apps.is_empty());
}

#[test]
fn reverting_last_metadata_op_keeps_artwork() {
    use smf_core::{ArtworkPatch, ArtworkSlot};
    let mut patches = PatchSet::default();
    patches.set_field(42, NAME, PatchValue::String("Edited".into()));
    patches.set_artwork(42, ArtworkSlot::Hero, ArtworkPatch::Clear);
    revert_metadata_field(&mut patches, 42, &NAME);
    let patch = &patches.apps[&42];
    assert!(patch.ops.is_empty());
    assert_eq!(patch.patch_count(), 1);
    assert_eq!(patch.artwork[&ArtworkSlot::Hero], ArtworkPatch::Clear);
}

#[test]
fn note_only_and_disabled_empty_patches_are_retained() {
    let mut patches = PatchSet::default();
    let app = detail(&patches);
    let mut draft = MetadataDraft::from_detail(&app);
    draft.note = "note".into();
    apply_metadata_draft(&EN, &mut patches, &app, &draft).unwrap();
    assert!(patches.apps[&42].ops.is_empty());
    toggle_app_patch_enabled(&mut patches, 42);
    draft.note.clear();
    apply_metadata_draft(&EN, &mut patches, &app, &draft).unwrap();
    assert!(!patches.apps[&42].enabled);
    toggle_app_patch_enabled(&mut patches, 42);
    assert!(patches.apps.is_empty());
}

fn entry(id: &str) -> LaunchEntry {
    LaunchEntry {
        id: id.into(),
        executable: "game".into(),
        ..Default::default()
    }
}

#[test]
fn launch_edits_preserve_unknown_fields_and_validate_before_replacing() {
    let mut first = entry("0");
    first
        .extra_fields
        .set_path(&["config", "future"], VdfValue::Uint64(9))
        .unwrap();
    first.arguments = Some(String::new());
    assert_eq!(
        launch_from_values(&first, launch_values(&first).map(String::from)),
        first
    );
    let mut entries = vec![first.clone(), entry("2")];
    assert_eq!(next_launch_id(&entries), "1");
    for (index, invalid) in [
        (None, entry("0")),
        (Some(0), entry("2")),
        (Some(4), entry("4")),
        (None, entry(" ")),
        (
            None,
            LaunchEntry {
                id: "4".into(),
                ..Default::default()
            },
        ),
    ] {
        assert!(upsert_launch_entry(&EN, &mut entries, index, invalid).is_err());
    }
    assert_eq!(entries, [first.clone(), entry("2")]);
    upsert_launch_entry(&EN, &mut entries, Some(0), entry("renamed")).unwrap();
    assert_eq!(entries[0].extra_fields, first.extra_fields);
    upsert_launch_entry(&EN, &mut entries, None, entry("1")).unwrap();
    assert_eq!(move_launch_entry(&mut entries, 0, -1), None);
    assert_eq!(move_launch_entry(&mut entries, 2, 1), None);
    assert_eq!(move_launch_entry(&mut entries, 2, -1), Some(1));
    assert_eq!(entries[1].id, "1");
    assert_eq!(move_launch_entry(&mut entries, 0, 2), Some(2));
    remove_launch_entry(&mut entries, 2);
    assert_eq!(entries, [entry("1"), entry("2")]);
}

#[test]
fn launch_revert_prunes_only_the_replacement() {
    let mut patches = PatchSet::default();
    let app = detail(&patches);
    save_launch_entries(&mut patches, &app, vec![entry("0")]);
    assert_eq!(
        detail(&patches).effective_metadata.launch_entries,
        [entry("0")]
    );
    save_launch_entries(&mut patches, &app, vec![]);
    assert!(patches.apps.is_empty());
    patches.remove_field(42, NAME);
    save_launch_entries(&mut patches, &app, vec![entry("1")]);
    revert_launch_entries(&mut patches, 42);
    assert_eq!(patches.apps[&42].ops.len(), 1);
    revert_metadata_field(&mut patches, 42, &NAME);
    assert!(patches.apps.is_empty());
}

#[test]
fn raw_paths_enforce_vdf_limits() {
    assert_eq!(parse_vdf_path(&EN, "appinfo/common/name").unwrap(), NAME);
    for path in ["", "a//b", "a/ /b", "/a", "a/", "a/\0b"] {
        assert!(parse_vdf_path(&EN, path).is_err());
    }
    assert!(parse_vdf_path(&EN, &vec!["x"; MAX_DEPTH + 1].join("/")).is_ok());
    assert!(parse_vdf_path(&EN, &vec!["x"; MAX_DEPTH + 2].join("/")).is_err());
}

#[test]
fn raw_types_round_trip_and_reject_overflow_nonfinite_and_trailing_input() {
    use RawValueType::*;
    for (kind, raw, value) in [
        (String, " 42 ", PatchValue::String(" 42 ".into())),
        (Int32, "-2147483648", PatchValue::Int32(i32::MIN)),
        (Float32, "0.125", PatchValue::Float32(0.125)),
        (Uint64, "18446744073709551615", PatchValue::Uint64(u64::MAX)),
        (Pointer, "4294967295", PatchValue::Pointer(u32::MAX)),
    ] {
        assert_eq!(parse_patch_value(&EN, kind, raw).unwrap(), value);
        assert_eq!(
            RawValueType::for_leaf(&value.to_vdf_value()),
            Some((kind, raw.into()))
        );
    }
    for (kind, invalid) in [
        (Int32, "1 "),
        (Int32, "1.1"),
        (Int32, "2147483648"),
        (Float32, "NaN"),
        (Float32, "-inf"),
        (Float32, "1e100"),
        (Uint64, "-1"),
        (Pointer, "4294967296"),
        (String, "bad\0value"),
    ] {
        assert!(parse_patch_value(&EN, kind, invalid).is_err());
    }
}

#[test]
fn raw_set_and_remove_share_one_slot() {
    let mut patches = PatchSet::default();
    let path = "appinfo/common/name";
    edit_raw_field(
        &EN,
        &mut patches,
        42,
        path,
        Some((RawValueType::String, "A")),
    )
    .unwrap();
    assert_eq!(
        detail(&patches).effective_metadata.name.as_deref(),
        Some("A")
    );
    edit_raw_field(&EN, &mut patches, 42, path, None).unwrap();
    assert_eq!(patches.apps[&42].ops.len(), 1);
    let app = detail(&patches);
    assert_eq!(app.effective_metadata.name, None);
    let mut draft = MetadataDraft::from_detail(&app);
    draft.publisher = "New".into();
    apply_metadata_draft(&EN, &mut patches, &app, &draft).unwrap();
    assert_eq!(detail(&patches).effective_metadata.name, None);
}
