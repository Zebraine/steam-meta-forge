use super::{AppConfigState, UiLanguage, general::split_languages, tr, validation_error};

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
