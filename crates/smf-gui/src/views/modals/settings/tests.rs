use gpui_kit::Keystroke;
use smf_core::ShortcutSettings;

use super::{
    AppConfigState, Section, Settings, ShortcutAction::*, UiLanguage, general::split_languages, tr,
    validation_error,
};

fn shortcut_form() -> Settings<()> {
    let mut form = Settings::default();
    assert_eq!(form.recording, None);
    form.select_section(Section::Shortcuts);
    form
}

#[test]
fn recording_captures_the_next_key_even_if_it_is_already_bound_to_save() {
    let mut form = shortcut_form();
    let s = tr(UiLanguage::En);
    form.saved = true;
    form.error = Some("previous error".into());
    form.toggle_recording(Reload);
    assert_eq!(form.recording, Some(Reload));
    assert!(form.error.is_none());
    assert!(form.record_keystroke(&Keystroke::parse("ctrl-s").unwrap(), s));
    assert_eq!(form.draft.shortcuts.reload, "ctrl-s");
    assert_eq!(form.recording, None);
    assert!(!form.saved);
    assert!(!form.record_keystroke(&Keystroke::parse("f5").unwrap(), s));
    assert_eq!(form.draft.shortcuts.reload, "ctrl-s");
}

#[test]
fn escape_and_a_second_click_cancel_without_changing_the_binding() {
    let mut form = shortcut_form();
    let s = tr(UiLanguage::En);
    form.draft.shortcuts.reload = "f5".into();
    form.toggle_recording(Reload);
    form.record_keystroke(&Keystroke::parse("f13").unwrap(), s);
    assert!(form.record_keystroke(&Keystroke::parse("escape").unwrap(), s));
    assert!(form.error.is_none());
    assert_eq!(form.recording, None);
    assert!(form.section == Section::Shortcuts);
    form.toggle_recording(Reload);
    form.toggle_recording(Reload);
    assert_eq!(form.recording, None);
    assert_eq!(form.draft.shortcuts.reload, "f5");
}

#[test]
fn modifiers_and_unsupported_keys_leave_recording_ready_to_retry() {
    for language in [UiLanguage::En, UiLanguage::ZhCn] {
        let mut form = shortcut_form();
        let s = tr(language);
        form.toggle_recording(Reload);
        assert!(!form.record_keystroke(&Keystroke::parse("control").unwrap(), s));
        assert_eq!(form.recording, Some(Reload));
        assert!(form.error.is_none());
        assert!(form.record_keystroke(&Keystroke::parse("fn-a").unwrap(), s));
        assert_eq!(form.recording, Some(Reload));
        assert_eq!(form.draft.shortcuts, ShortcutSettings::default());
        assert_eq!(form.error.as_deref(), Some(s.unsupported_shortcut));
        assert!(form.record_keystroke(&Keystroke::parse("alt-f5").unwrap(), s));
        assert_eq!(form.draft.shortcuts.reload, "alt-f5");
        assert_eq!(form.recording, None);
        assert!(form.error.is_none());
    }
}

#[test]
fn selecting_a_section_or_resetting_shortcuts_ends_recording() {
    let mut form = shortcut_form();
    for section in [Section::General, Section::Appearance, Section::Shortcuts] {
        form.select_section(Section::Shortcuts);
        form.toggle_recording(FocusSearch);
        form.select_section(section);
        assert_eq!(form.recording, None);
    }
    form.draft.shortcuts.focus_search = "f3".into();
    form.draft.shortcuts.reload = "f5".into();
    form.toggle_recording(FocusSearch);
    form.reset_shortcuts(Some(Reload));
    assert_eq!(form.recording, None);
    assert_eq!(form.draft.shortcuts.reload, "ctrl-r");
    assert_eq!(form.draft.shortcuts.focus_search, "f3");
    form.toggle_recording(Reload);
    form.reset_shortcuts(None);
    assert_eq!(form.recording, None);
    assert_eq!(form.draft.shortcuts, ShortcutSettings::default());
}

#[test]
fn swapping_shortcuts_blocks_save_only_while_the_bindings_conflict() {
    let mut form = shortcut_form();
    let s = tr(UiLanguage::ZhCn);
    form.toggle_recording(Reload);
    form.record_keystroke(&Keystroke::parse("ctrl-f").unwrap(), s);
    let message = validation_error(&form.draft, s).unwrap();
    assert!(
        message.contains(s.conflict) && message.contains(s.search) && message.contains(s.reload)
    );
    form.toggle_recording(Reload);
    form.toggle_recording(FocusSearch);
    form.record_keystroke(&Keystroke::parse("ctrl-r").unwrap(), s);
    assert_eq!(form.draft.shortcuts.focus_search, "ctrl-r");
    assert_eq!(form.draft.shortcuts.reload, "ctrl-f");
    assert!(validation_error(&form.draft, s).is_none());
}

#[test]
fn invalid_fields_block_saving_across_sections() {
    let mut draft = AppConfigState::default();
    let s = tr(UiLanguage::ZhCn);
    draft.preferred_languages = split_languages(" schinese, english ");
    assert_eq!(draft.preferred_languages, ["schinese", "english"]);
    assert!(validation_error(&draft, s).is_none());
    draft.shortcuts.reload = "Ctrl+F".into();
    let conflict = validation_error(&draft, s).unwrap();
    assert!(conflict.contains(s.reload) && conflict.contains(s.search));
    draft.shortcuts.reload = "ctrl+".into();
    assert!(
        validation_error(&draft, s)
            .unwrap()
            .contains(s.invalid_shortcut)
    );
    draft.theme.custom.text = Some("#bad".into());
    assert_eq!(
        validation_error(&draft, s).as_deref(),
        Some(s.invalid_color)
    );
    draft.preferred_languages = split_languages("english, ");
    assert_eq!(
        validation_error(&draft, s).as_deref(),
        Some(s.invalid_languages)
    );
}
