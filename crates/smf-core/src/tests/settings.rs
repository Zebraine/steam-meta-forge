use std::{fs, sync::Barrier, thread};

use serde_json::json;
use tempfile::tempdir;

use crate::{
    AppConfigState, CoreError, CustomThemeColors, ProfileStore, ShortcutSettings, ThemeAppearance,
    ThemePreset, ThemeSettings, UiLanguage, normalize_hex_rgb, normalize_shortcut, parse_hex_rgb,
};

#[test]
fn legacy_state_gets_valid_settings_without_changing_the_profile() {
    let state: AppConfigState =
        serde_json::from_str(r#"{"schema_version":1,"active_profile":"old"}"#).unwrap();
    assert_eq!(state.active_profile, "old");
    assert_eq!(state.ui_language, UiLanguage::En);
    assert_eq!(state.preferred_languages, ["english"]);
    assert_eq!(state.theme, ThemeSettings::default());
    assert_eq!(state.theme.preset, ThemePreset::Steam);
    assert_eq!(state.shortcuts, ShortcutSettings::default());
    state.validate().unwrap();
}

#[test]
fn language_codes_names_and_steam_fallbacks_are_stable() {
    for (language, code, name, steam) in [
        (UiLanguage::En, "en", "English", vec!["english"]),
        (
            UiLanguage::ZhCn,
            "zh-CN",
            "简体中文",
            vec!["schinese", "english"],
        ),
    ] {
        assert_eq!(language.code(), code);
        assert_eq!(language.display_name(), name);
        assert_eq!(language.default_steam_languages(), steam);
        assert_eq!(serde_json::to_value(language).unwrap(), code);
        assert_eq!(
            serde_json::from_value::<UiLanguage>(json!(code)).unwrap(),
            language
        );
    }
    assert!(serde_json::from_value::<UiLanguage>(json!("zh")).is_err());
}

#[test]
fn theme_appearance_defaults_to_dark_and_round_trips() {
    assert_eq!(ThemeAppearance::default(), ThemeAppearance::Dark);
    assert_eq!(ThemeSettings::default().appearance, ThemeAppearance::Dark);
    for (appearance, code) in [
        (ThemeAppearance::Dark, "dark"),
        (ThemeAppearance::Light, "light"),
    ] {
        assert_eq!(serde_json::to_value(appearance).unwrap(), code);
        assert_eq!(
            serde_json::from_value::<ThemeAppearance>(json!(code)).unwrap(),
            appearance
        );
    }
}

#[test]
fn legacy_steam_presets_load_as_steam_dark_without_losing_overrides() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    for preset in ["steam", "steam-midnight", "steam-slate"] {
        let legacy = json!({
            "active_profile": "old",
            "theme": {"preset": preset, "custom": {"card": "#234567"}}
        });
        fs::write(temp.path().join("state.json"), legacy.to_string()).unwrap();
        let state = store.load_state().unwrap();
        assert_eq!(state.active_profile, "old");
        assert_eq!(state.theme.preset, ThemePreset::Steam);
        assert_eq!(state.theme.appearance, ThemeAppearance::Dark);
        assert_eq!(state.theme.custom.card.as_deref(), Some("#234567"));
        assert_eq!(
            serde_json::to_value(state).unwrap()["theme"]["preset"],
            "steam"
        );
    }
}

#[test]
fn theme_presets_and_sparse_custom_colors_round_trip() {
    assert!(!ThemePreset::BUILT_IN.contains(&ThemePreset::Custom));
    assert_eq!(ThemePreset::ALL.last(), Some(&ThemePreset::Custom));
    let codes = [
        "steam",
        "ayu",
        "gruvbox",
        "nord",
        "solarized",
        "tokyo-night",
        "dracula",
        "catppuccin",
        "one",
        "everforest",
        "rose-pine",
        "kanagawa",
        "custom",
    ];
    for (preset, code) in ThemePreset::ALL.into_iter().zip(codes) {
        let theme: ThemeSettings = serde_json::from_value(json!({"preset": code})).unwrap();
        assert_eq!(theme.preset, preset);
        assert_eq!(theme.custom, CustomThemeColors::default());
        assert_eq!(
            serde_json::to_value(theme).unwrap(),
            json!({"preset": code, "appearance": "dark", "custom": {}})
        );
    }
    let theme: ThemeSettings =
        serde_json::from_value(json!({"custom": {"accent": "#abcDEF", "card": null}})).unwrap();
    assert_eq!(theme.preset, ThemePreset::Steam);
    theme.validate().unwrap();
    assert_eq!(
        serde_json::to_value(theme.custom).unwrap(),
        json!({"accent": "#abcDEF"})
    );
    assert!(serde_json::from_value::<ThemePreset>(json!("unknown")).is_err());
}

#[test]
fn rgb_parsing_requires_exactly_six_ascii_hex_digits_after_hash() {
    for (input, rgb, normalized) in [
        ("#000000", 0, "#000000"),
        (" \t#00aBf9\n", 0x00abf9, "#00abf9"),
        ("#FFFFFF", 0xffffff, "#ffffff"),
    ] {
        assert_eq!(parse_hex_rgb(input).unwrap(), rgb);
        assert_eq!(normalize_hex_rgb(input).unwrap(), normalized);
    }
    for input in [
        "",
        "ff0022",
        "#abc",
        "#12345678",
        "#z0056a",
        "#+12345",
        "#12 345",
        "#é1234",
    ] {
        assert!(
            matches!(parse_hex_rgb(input), Err(CoreError::InvalidSetting(_))),
            "{input:?}"
        );
        assert!(normalize_hex_rgb(input).is_err(), "{input:?}");
    }
}

#[test]
fn every_color_is_validated_even_with_a_builtin_preset() {
    for field in [
        "top",
        "sidebar",
        "content",
        "card",
        "accent",
        "text",
        "secondary",
        "border",
        "success",
        "warning",
        "error",
    ] {
        let theme: ThemeSettings =
            serde_json::from_value(json!({"custom": {(field): "#xyz"}})).unwrap();
        assert!(matches!(theme.validate(), Err(CoreError::InvalidSetting(s)) if s.contains(field)));
    }
}

#[test]
fn shortcuts_normalize_modifiers_separators_and_literal_keys() {
    for (input, normalized) in [
        ("Ctrl+Shift+A", "ctrl-shift-a"),
        ("  Meta + SHIFT - ctrl + Alt + Q ", "ctrl-alt-shift-cmd-q"),
        ("Super + Enter", "cmd-enter"),
        ("ctrl-,", "ctrl-,"),
        ("Alt-Up", "alt-up"),
        ("F5", "f5"),
        ("ctrl--", "ctrl--"),
        ("ctrl-+", "ctrl-+"),
        ("Ctrl + -", "ctrl--"),
        ("Ctrl++", "ctrl-+"),
    ] {
        assert_eq!(normalize_shortcut(input).unwrap(), normalized);
        assert_eq!(normalize_shortcut(normalized).unwrap(), normalized);
    }
}

#[test]
fn shortcuts_accept_all_supported_main_keys() {
    for key in [
        "up",
        "down",
        "left",
        "right",
        "enter",
        "tab",
        "escape",
        "backspace",
        "delete",
        "space",
        "home",
        "end",
        "pageup",
        "pagedown",
    ] {
        assert_eq!(normalize_shortcut(key).unwrap(), key);
    }
    for number in 1..=12 {
        let key = format!("f{number}");
        assert_eq!(normalize_shortcut(&key).unwrap(), key);
    }
    for key in "az09,./-+=[];'`\\".chars() {
        let binding = format!("ctrl-{key}");
        assert_eq!(normalize_shortcut(&binding).unwrap(), binding);
    }
}

#[test]
fn shortcuts_reject_missing_keys_duplicates_and_malformed_sequences() {
    for input in [
        "",
        "   ",
        "ctrl",
        "alt+Shift",
        "cmd-",
        "ctrl+",
        "ctrl+CTRL+b",
        "cmd-super-r",
        "meta+super+x",
        "ctrl--x",
        "ctrl++a",
        "alt-+-",
        "+a",
        "x-y",
        "a+b+ctrl",
        "control-x",
        "f0",
        "f01",
        "f13",
        "ctrl-中文",
        "s pace",
        "ctrl-?",
        "a\0",
    ] {
        assert!(
            matches!(normalize_shortcut(input), Err(CoreError::InvalidSetting(_))),
            "{input:?}"
        );
    }
}

#[test]
fn all_fourteen_bindings_have_defaults_and_are_normalized_and_validated() {
    let defaults = ShortcutSettings::default();
    let mut bindings = json!({
        "focus_search": "ctrl-f", "reload": "ctrl-r", "save_draft": "ctrl-s",
        "open_apply": "ctrl-shift-a", "open_backups": "ctrl-b", "open_profiles": "ctrl-p",
        "open_settings": "ctrl-,", "prev_app": "alt-up", "next_app": "alt-down",
        "tab_overview": "ctrl-1", "tab_metadata": "ctrl-2", "tab_launch_menu": "ctrl-3",
        "tab_raw_vdf": "ctrl-4", "tab_pending_diff": "ctrl-5",
    });
    assert_eq!(serde_json::to_value(&defaults).unwrap(), bindings);
    for (action, key) in bindings.as_object_mut().unwrap() {
        let invalid: ShortcutSettings = serde_json::from_value(json!({(action): "ctrl-"})).unwrap();
        assert!(
            matches!(invalid.validate(), Err(CoreError::InvalidSetting(s)) if s.contains(action))
        );
        *key = json!(key.as_str().unwrap().to_ascii_uppercase().replace('-', "+"));
    }
    let shortcuts: ShortcutSettings = serde_json::from_value(bindings).unwrap();
    assert_eq!(shortcuts.normalized().unwrap(), defaults);
    assert_eq!(shortcuts.focus_search, "CTRL+F");
}

#[test]
fn conflicts_name_both_actions_after_normalization() {
    let shortcuts: ShortcutSettings = serde_json::from_value(json!({
        "focus_search": "META + Ctrl + F",
        "tab_pending_diff": "ctrl-cmd-f"
    }))
    .unwrap();
    assert_eq!(shortcuts.reload, "ctrl-r");
    assert!(matches!(
        shortcuts.validate(),
        Err(CoreError::InvalidSetting(s))
            if s.contains("focus_search") && s.contains("tab_pending_diff") && s.contains("ctrl-cmd-f")
    ));
    assert!(shortcuts.normalized().is_err());
}

#[test]
fn updating_legacy_state_preserves_preferences_and_writes_top_level_settings() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    let path = temp.path().join("state.json");
    let legacy = json!({
        "schema_version": 1,
        "active_profile": "default",
        "steam_root_override": "Steam",
        "preferred_languages": ["french", "english"]
    });
    fs::write(&path, legacy.to_string()).unwrap();
    store.ensure_initialized().unwrap();
    let updated = store
        .update_state(|state| {
            state.ui_language = UiLanguage::ZhCn;
            state.theme.preset = ThemePreset::Custom;
            state.theme.appearance = ThemeAppearance::Light;
            state.theme.custom.accent = Some(normalize_hex_rgb(" #0AbCdF ")?);
            state.shortcuts.reload = normalize_shortcut("F5")?;
            Ok(())
        })
        .unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    for (field, value) in legacy.as_object().unwrap() {
        assert_eq!(saved[field], *value);
    }
    assert_eq!(saved["ui_language"], "zh-CN");
    assert_eq!(
        saved["theme"],
        json!({"preset": "custom", "appearance": "light", "custom": {"accent": "#0abcdf"}})
    );
    assert_eq!(saved["shortcuts"]["reload"], "f5");
    assert!(saved.get("interface").is_none());
    let reopened = ProfileStore::open(temp.path()).unwrap();
    assert_eq!(reopened.load_state().unwrap(), updated);
}

#[test]
fn failed_state_updates_leave_the_original_file_untouched() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    let original = store.ensure_initialized().unwrap();
    let path = temp.path().join("state.json");
    let bytes = fs::read(&path).unwrap();
    for language in ["", "  ", "en\0glish"] {
        let result = store.update_state(|state| {
            state.preferred_languages.push(language.into());
            Ok(())
        });
        assert!(matches!(result, Err(CoreError::InvalidSetting(_))));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let result = store.update_state(|state| {
        state.theme.custom.border = Some("#abc".into());
        Ok(())
    });
    assert!(matches!(result, Err(CoreError::InvalidSetting(_))));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let result = store.update_state(|state| {
        state.shortcuts.reload = "CTRL + F".into();
        Ok(())
    });
    assert!(matches!(result, Err(CoreError::InvalidSetting(_))));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let result = store.update_state(|state| {
        state.active_profile = "missing".into();
        Ok(())
    });
    assert!(matches!(result, Err(CoreError::ProfileNotFound(_))));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let result = store.update_state(|state| {
        state.ui_language = UiLanguage::ZhCn;
        Err(CoreError::InvalidSetting("cancelled".into()))
    });
    assert!(matches!(result, Err(CoreError::InvalidSetting(s)) if s == "cancelled"));
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(store.load_state().unwrap(), original);
}

#[test]
fn invalid_settings_on_disk_are_rejected_before_mutation() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    store.ensure_initialized().unwrap();
    let path = temp.path().join("state.json");
    for invalid in [
        json!({"theme": {"custom": {"text": "000000"}}}),
        json!({"shortcuts": {"open_settings": "ctrl+s"}}),
        json!({"preferred_languages": ["english", ""]}),
    ] {
        let bytes = serde_json::to_vec(&invalid).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            store.load_state(),
            Err(CoreError::InvalidSetting(_))
        ));
        let result = store.update_state(|_| panic!("must validate before mutation"));
        assert!(matches!(result, Err(CoreError::InvalidSetting(_))));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn concurrent_updates_see_every_previous_write_across_stores() {
    let temp = tempdir().unwrap();
    let store = ProfileStore::open(temp.path()).unwrap();
    store.ensure_initialized().unwrap();
    let languages = ["french", "german", "italian", "schinese"];
    let start = Barrier::new(languages.len());
    let mut counts = thread::scope(|scope| {
        let handles = languages.map(|language| {
            let writer = ProfileStore::open(temp.path()).unwrap();
            let start = &start;
            scope.spawn(move || {
                start.wait();
                let updated = writer
                    .update_state(|state| {
                        state.preferred_languages.push(language.into());
                        Ok(())
                    })
                    .unwrap();
                updated.preferred_languages.len()
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    counts.sort_unstable();
    assert_eq!(counts, [2, 3, 4, 5]);
    let mut saved = store.load_state().unwrap().preferred_languages;
    assert_eq!(saved.remove(0), "english");
    saved.sort_unstable();
    assert_eq!(saved, languages);
}
