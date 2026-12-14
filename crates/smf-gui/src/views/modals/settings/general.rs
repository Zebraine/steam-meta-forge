use gpui_kit::{
    component::{Sizable, button::ButtonVariants, h_flex, input::Input, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppConfigState, UiLanguage};

use super::{Field, LibraryBrowser, SettingInput, Settings};
use crate::{format::account_label, views::forms::button};

pub(super) fn split_languages(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    text.split(',').map(|code| code.trim().to_owned()).collect()
}

pub(super) fn valid_languages(languages: &[String]) -> bool {
    languages.iter().all(|v| !v.is_empty() && !v.contains('\0'))
}

pub(super) fn inputs(
    draft: &AppConfigState,
    field: &mut impl FnMut(Field, String, String) -> SettingInput,
) -> (SettingInput, SettingInput) {
    let languages = field(
        Field::Languages,
        draft.preferred_languages.join(", "),
        "schinese, english".into(),
    );
    let root = field(
        Field::Root,
        draft
            .steam_root_override
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        if cfg!(windows) {
            r"C:\Games\Steam"
        } else {
            "/path/to/Steam"
        }
        .into(),
    );
    (languages, root)
}

impl LibraryBrowser {
    fn account_selector(&self, form: &Settings, cx: &Context<Self>) -> Div {
        let s = self.strings;
        let selected = form.draft.steam_account_id.as_ref();
        let mut choices = vec![(s.account_auto.to_owned(), None, selected.is_none())];
        if let Some(library) = &self.state.library {
            choices.extend(library.accounts.iter().map(|account| {
                let mut label = account_label(account);
                if account.most_recent {
                    label.push_str(&format!(" · {}", s.most_recent));
                }
                (
                    label,
                    Some(account.account_id.clone()),
                    selected == Some(&account.account_id),
                )
            }));
        }
        // A previously pinned account may have disappeared, preventing catalog load.
        let label = choices
            .iter()
            .find(|(_, _, active)| *active)
            .map(|(label, _, _)| label.clone())
            .or_else(|| selected.cloned())
            .unwrap_or_default();
        self.settings_group(s.steam_account, s.account_hint)
            .child(Self::menu(
                button("steam-account", label.clone()).tooltip(label),
                choices,
                |view, account_id, cx| {
                    if let Some(form) = view.settings_mut() {
                        form.draft.steam_account_id = account_id;
                        form.changed();
                        cx.notify();
                    }
                },
                cx,
            ))
    }

    pub(super) fn general(&self, form: &Settings, cx: &Context<Self>) -> Div {
        let s = self.strings;
        let languages = h_flex()
            .gap(px(8.))
            .children([UiLanguage::En, UiLanguage::ZhCn].map(|language| {
                button(language.code(), language.display_name())
                    .w(px(135.))
                    .when(language == s.language, |b| b.primary())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(form) = view.settings_mut() {
                            form.draft.ui_language = language;
                            form.changed();
                            view.preview_language(language, window, cx);
                            cx.notify();
                        }
                    }))
            }));
        v_flex()
            .gap(px(14.))
            .child(
                self.settings_group(s.interface_language, "")
                    .child(languages),
            )
            .when(
                self.state.library.is_some() || self.config.steam_account_id.is_some(),
                |body| body.child(self.account_selector(form, cx)),
            )
            .child(
                self.settings_group(s.languages, s.languages_hint).child(
                    h_flex()
                        .gap(px(12.))
                        .child(self.setting_input(&form.languages, s.languages, false))
                        .child(button("language-default", s.language_default).on_click(
                            cx.listener(|view, _, window, cx| {
                                let value =
                                    view.strings.language.default_steam_languages().join(", ");
                                view.replace_setting(Field::Languages, value, window, cx);
                            }),
                        )),
                ),
            )
            .child(
                self.settings_group(
                    s.steam_root,
                    if self.options.appinfo.is_some() {
                        s.cli_hint
                    } else {
                        s.root_hint
                    },
                )
                .child(
                    h_flex()
                        .gap(px(12.))
                        .child(self.setting_input(&form.root, s.steam_root, false))
                        .child(button("clear-root", s.clear).on_click(cx.listener(
                            |view, _, window, cx| {
                                view.replace_setting(Field::Root, String::new(), window, cx)
                            },
                        ))),
                ),
            )
    }
}

// Shared controls for the settings sections.
impl LibraryBrowser {
    pub(super) fn setting_changed(&mut self, key: Field, value: &str, cx: &mut Context<Self>) {
        let Some(form) = self.settings_mut() else {
            return;
        };
        let value = value.trim();
        form.changed();
        match key {
            Field::Languages => form.draft.preferred_languages = split_languages(value),
            Field::Root => {
                form.draft.steam_root_override = (!value.is_empty()).then(|| value.into())
            }
            Field::Binding(action) => action.set(&mut form.draft.shortcuts, value.into()),
            Field::Color(slot) => {
                if let Some(palette) = form.set_color(slot, value) {
                    self.preview_theme(palette, cx);
                }
            }
        }
        cx.notify();
    }

    // InputState::set_value deliberately emits no Change event.
    pub(super) fn replace_setting(
        &mut self,
        key: Field,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.settings_mut() else {
            return;
        };
        let input = match key {
            Field::Languages => &form.languages,
            Field::Root => &form.root,
            Field::Color(slot) => &form.colors[slot as usize],
            Field::Binding(action) => &form.bindings[action as usize],
        };
        input.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        self.setting_changed(key, &value, cx);
    }

    pub(super) fn settings_group(&self, title: &'static str, hint: &'static str) -> Div {
        v_flex()
            .bg(self.palette.card)
            .rounded(px(6.))
            .p(px(15.))
            .gap(px(10.))
            .flex_shrink_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .when(!hint.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(13.))
                        .text_color(self.palette.secondary)
                        .child(hint),
                )
            })
    }

    pub(super) fn setting_input(
        &self,
        field: &SettingInput,
        label: &'static str,
        invalid: bool,
    ) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .rounded(px(5.))
            .border_1()
            .border_color(if invalid {
                self.palette.error
            } else {
                self.palette.border
            })
            .child(
                Input::new(field)
                    .aria_label(label)
                    .small()
                    .bg(self.palette.input),
            )
    }
}
