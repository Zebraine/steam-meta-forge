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
fn oslist_parsing_keeps_first_spelling_and_order() {
    let tokens = parse_oslist_tokens(" , LiNuX ,osx , WINDOWS,linux, OSX , ,macos, ");
    assert_eq!(tokens, ["LiNuX", "osx", "WINDOWS", "macos"]);
    assert!(oslist_contains(&tokens, "Linux"));
    assert!(!oslist_contains(&tokens, "win"));
    assert!(parse_oslist_tokens(" , , ").is_empty());
}

#[test]
fn oslist_toggle_and_remove_preserve_other_tokens() {
    let mut tokens = parse_oslist_tokens("osx,Windows,linux");
    toggle_oslist_token(&mut tokens, "windows");
    assert_eq!(tokens, ["osx", "linux"]);
    toggle_oslist_token(&mut tokens, "windows");
    assert_eq!(tokens, ["osx", "linux", "windows"]);
    remove_oslist_token(&mut tokens, 1);
    remove_oslist_token(&mut tokens, 2);
    assert_eq!(tokens, ["osx", "windows"]);
    remove_oslist_token(&mut tokens, 0);
    toggle_oslist_token(&mut tokens, "WINDOWS");
    assert!(tokens.is_empty());
}

#[test]
fn oslist_commits_and_serializes_custom_drafts_without_duplicates() {
    let mut tokens = parse_oslist_tokens("linux");
    commit_oslist_input(&mut tokens, " LINUX, osx, ,OSX,CustomOS,");
    assert_eq!(tokens, ["linux", "osx", "CustomOS"]);
    let saved = serialize_oslist(&tokens, " osx, windows, WINDOWS ");
    assert_eq!(saved, "linux,osx,CustomOS,windows");
    assert_eq!(serialize_oslist(&tokens, ""), "linux,osx,CustomOS");
    assert_eq!(serialize_oslist(&parse_oslist_tokens(&saved), ""), saved);
    assert_eq!(serialize_oslist(&[], " , "), "");
}

#[test]
fn oslist_labels_only_format_known_platforms() {
    assert_eq!(oslist_display_label("WINDOWS"), "Windows");
    assert_eq!(oslist_display_label("LiNuX"), "Linux");
    assert_eq!(oslist_display_label("macos"), "macOS");
    assert_eq!(oslist_display_label("osx"), "osx");
    assert_eq!(oslist_display_label("CustomOS"), "CustomOS");
}

#[test]
fn untouched_oslist_saves_verbatim_without_a_patch() {
    for raw in [
        None,
        Some(""),
        Some("macos,windows,linux"),
        Some(" osx ,LiNuX, linux,, "),
    ] {
        let original = LaunchEntry {
            oslist: raw.map(String::from),
            ..entry("0")
        };
        let tokens = parse_oslist_tokens(raw.unwrap_or_default());
        let mut values = launch_values(&original).map(String::from);
        values[OS_LIST].clear();
        let saved = launch_from_values(&original, values, &tokens, false, &[], false);
        assert_eq!(saved, original);

        let mut patches = PatchSet::default();
        let mut app = detail(&patches);
        app.metadata.launch_entries.push(original);
        save_launch_entries(&mut patches, &app, vec![saved]);
        assert!(patches.apps.is_empty());
    }
}

#[test]
fn oslist_save_includes_uncommitted_input_and_respects_clear() {
    let original = LaunchEntry {
        oslist: Some(" Linux, LINUX ".into()),
        ..entry("0")
    };
    let save = |tokens: &[String], draft: &str, dirty| {
        let mut values = launch_values(&original).map(String::from);
        values[OS_LIST] = draft.into();
        values[1] = "other-game".into();
        launch_from_values(&original, values, tokens, dirty, &[], false).oslist
    };
    let tokens = parse_oslist_tokens(original.oslist.as_deref().unwrap());
    assert_eq!(save(&tokens, "  ", false), original.oslist);
    assert_eq!(save(&tokens, " osx ", false).as_deref(), Some("Linux,osx"));
    assert_eq!(save(&tokens, "", true).as_deref(), Some("Linux"));
    assert_eq!(save(&[], "", true), None);
}

#[test]
fn dlc_tokens_preserve_first_seen_order_and_allow_custom_values() {
    let mut tokens = parse_dlc_tokens(", 87,  204 , ,87, custom, ,");
    assert_eq!(tokens, ["87", "204", "custom"]);
    assert!(dlc_contains(&tokens, "204"));
    assert!(!dlc_contains(&tokens, "20"));
    assert!(parse_dlc_tokens(" , , ").is_empty());

    toggle_dlc_token(&mut tokens, "87");
    assert_eq!(tokens, ["204", "custom"]);
    toggle_dlc_token(&mut tokens, "87");
    remove_dlc_token(&mut tokens, 1);
    remove_dlc_token(&mut tokens, 2);
    assert_eq!(tokens, ["204", "87"]);
    commit_dlc_input(&mut tokens, " 87, , 33, 33, 9 ,");
    assert_eq!(tokens, ["204", "87", "33", "9"]);
    assert_eq!(
        serialize_dlc_tokens(&tokens, " 33, 8, 8, "),
        "204,87,33,9,8"
    );
    assert_eq!(serialize_dlc_tokens(&tokens, ""), "204,87,33,9");
    assert_eq!(serialize_dlc_tokens(&[], " , "), "");
}

#[test]
fn dlc_capsules_include_only_available_names() {
    assert_eq!(dlc_capsule_label("42", Some("扩展包")), "42 · 扩展包");
    assert_eq!(dlc_capsule_label("42", Some("")), "42");
    assert_eq!(dlc_capsule_label("custom", None), "custom");
}

#[test]
fn untouched_ownsdlc_saves_verbatim_without_a_patch() {
    for raw in [
        None,
        Some(""),
        Some("  "),
        Some("87"),
        Some(" 12,  34, ,12,\tcustom, "),
    ] {
        let original = LaunchEntry {
            ownsdlc: raw.map(String::from),
            ..entry("0")
        };
        let mut values = launch_values(&original).map(String::from);
        let tokens = parse_dlc_tokens(&values[OWNS_DLC]);
        values[OWNS_DLC].clear();
        let saved = launch_from_values(&original, values.clone(), &[], false, &tokens, false);
        assert_eq!(saved, original);

        let mut patches = PatchSet::default();
        let mut app = detail(&patches);
        app.metadata.launch_entries.push(original.clone());
        save_launch_entries(&mut patches, &app, vec![saved]);
        assert!(patches.apps.is_empty());

        values[OWNS_DLC] = "  ".into();
        let edited = launch_from_values(&original, values, &["linux".into()], true, &tokens, false);
        assert_eq!(edited.oslist.as_deref(), Some("linux"));
        assert_eq!(edited.ownsdlc, original.ownsdlc);
    }
}

#[test]
fn ownsdlc_save_includes_toggles_and_pending_drafts_and_respects_clear() {
    let original = LaunchEntry {
        ownsdlc: Some(" 87, 87, 2 ".into()),
        oslist: Some(" Linux, LINUX ".into()),
        ..entry("0")
    };
    let save = |tokens: &[String], draft: &str, dirty| {
        let mut values = launch_values(&original).map(String::from);
        values[OS_LIST].clear();
        values[OWNS_DLC] = draft.into();
        let saved = launch_from_values(&original, values, &[], false, tokens, dirty);
        assert_eq!(saved.oslist, original.oslist);
        saved.ownsdlc
    };
    let mut tokens = parse_dlc_tokens(original.ownsdlc.as_deref().unwrap());
    assert_eq!(save(&tokens, " 3, 2 ", false).as_deref(), Some("87,2,3"));
    toggle_dlc_token(&mut tokens, "87");
    toggle_dlc_token(&mut tokens, "99");
    assert_eq!(save(&tokens, "", true).as_deref(), Some("2,99"));
    assert_eq!(save(&tokens, "7", true).as_deref(), Some("2,99,7"));
    assert_eq!(save(&[], "", true), None);
}

#[test]
fn platform_filter_accepts_unrestricted_entries_and_exact_steam_tokens() {
    for target in ["linux", "macos", "windows"] {
        for list in [None, Some(""), Some("  \t")] {
            assert!(matches_platform(list, target));
        }
        assert!(matches_platform(Some(target), target));
        assert!(matches_platform(Some(" Windows, OSX , liNUx "), target));
    }
    assert!(matches_platform(Some("osx"), "macos"));
    assert!(matches_platform(Some("MACOS"), "macos"));
    assert!(matches_platform(Some("windows"), ""));
    assert!(!matches_platform(Some("windows,macos"), "linux"));
    assert!(!matches_platform(Some("linux64,win"), "linux"));
    assert!(!matches_platform(Some("osx"), "windows"));
}

#[test]
fn launch_rows_keep_original_indices_and_swap_only_adjacent_visible_entries() {
    let mut entries = ["windows", "linux", "macos", "windows", "linux", "macos"]
        .into_iter()
        .enumerate()
        .map(|(i, os)| LaunchEntry {
            oslist: Some(os.into()),
            ..entry(&i.to_string())
        })
        .collect::<Vec<_>>();
    let indices = |os, editing| {
        launch_rows(&entries, os, editing)
            .into_iter()
            .map(|row| row.index)
            .collect::<Vec<_>>()
    };
    assert_eq!(indices("", None), [0, 1, 2, 3, 4, 5]);
    assert_eq!(indices("linux", None), [1, 4]);
    assert_eq!(indices("linux", Some(2)), [1, 2, 4]);
    assert!(indices("unknown", None).is_empty());

    let original = entries.clone();
    let rows = launch_rows(&entries, "linux", None);
    let first = &rows[0];
    let last = &rows[1];
    assert_eq!(first.up, None);
    assert_eq!(last.down, None);
    assert_eq!(first.down, Some(4));
    assert_eq!(last.up, Some(1));
    move_launch_entry(&mut entries, first.index, first.down).unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        ["0", "4", "2", "3", "1", "5"]
    );
    move_launch_entry(&mut entries, last.index, last.up).unwrap();
    assert_eq!(entries, original);
}

#[test]
fn launch_game_directory_requires_an_installation_and_a_relative_name() {
    let mut app = detail(&PatchSet::default());
    app.effective_metadata.installdir = Some("Some Game".into());
    assert_eq!(launch_game_dir(&app), None);
    app.installed = true;
    app.install_folder = Some("Library".into());
    assert_eq!(
        launch_game_dir(&app),
        Some(
            Path::new("Library")
                .join("steamapps")
                .join("common")
                .join("Some Game")
        )
    );
    for name in [
        "", " ", ".", "..", "../Game", "/root", r"C:\Game", r"..\Game", "bad\0dir",
    ] {
        app.effective_metadata.installdir = Some(name.into());
        assert_eq!(launch_game_dir(&app), None, "{name:?}");
    }
    app.effective_metadata.installdir = None;
    assert_eq!(launch_game_dir(&app), None);
}

#[test]
fn launch_paths_are_relative_only_inside_the_game_directory() {
    let temp = tempfile::tempdir().unwrap();
    let game = temp.path().join("Game");
    let bin = game.join("bin");
    let exe = bin.join("Launch Game");
    let outside = temp.path().join("Game Tools");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(&exe, []).unwrap();
    std::fs::create_dir(&outside).unwrap();
    assert_eq!(
        format_launch_picked_path(&exe, Some(&game), false),
        Path::new("bin").join("Launch Game").display().to_string()
    );
    assert_eq!(format_launch_picked_path(&bin, Some(&game), true), "bin");
    assert_eq!(format_launch_picked_path(&game, Some(&game), true), ".");
    assert_eq!(
        format_launch_picked_path(&outside, Some(&game), true),
        outside.display().to_string()
    );
    assert_eq!(
        format_launch_picked_path(&exe, None, false),
        exe.display().to_string()
    );
    let escaped = game.join("..").join("Game Tools");
    assert_eq!(
        format_launch_picked_path(&escaped, Some(&game), true),
        escaped.display().to_string()
    );
}

#[cfg(unix)]
#[test]
fn launch_paths_resolve_symlinked_steam_libraries() {
    let temp = tempfile::tempdir().unwrap();
    let game = temp.path().join("Game");
    let alias = temp.path().join("Link");
    std::fs::create_dir(&game).unwrap();
    std::fs::write(game.join("game"), []).unwrap();
    std::os::unix::fs::symlink(&game, &alias).unwrap();
    assert_eq!(format_launch_picked_path(&game, Some(&alias), true), ".");
    assert_eq!(
        format_launch_picked_path(&alias.join("game"), Some(&game), false),
        "game"
    );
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
        launch_from_values(
            &first,
            launch_values(&first).map(String::from),
            &[],
            false,
            &[],
            false
        ),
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
    let rows = launch_rows(&entries, "", None);
    assert_eq!(move_launch_entry(&mut entries, 0, rows[0].up), None);
    assert_eq!(move_launch_entry(&mut entries, 2, rows[2].down), None);
    move_launch_entry(&mut entries, 2, rows[2].up).unwrap();
    assert_eq!(entries[1].id, "1");
    move_launch_entry(&mut entries, 0, rows[0].down).unwrap();
    move_launch_entry(&mut entries, 1, rows[1].down).unwrap();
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
