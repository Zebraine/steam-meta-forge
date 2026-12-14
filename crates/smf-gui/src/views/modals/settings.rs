use gpui_kit::{
    component::{
        Disableable, Sizable,
        button::ButtonVariants,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::{
    AppConfigState, ShortcutSettings, ThemePreset, ThemeSettings, UiLanguage, normalize_shortcut,
    parse_hex_rgb,
};

use super::{LibraryBrowser, Modal, Panel};
use crate::{
    i18n::{Strings, tr},
    loader::save_settings,
    shortcuts::{ShortcutAction, format_shortcut_display},
    theme::{ThemeColorSlot, ThemePalette},
    views::forms::button,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Shortcuts,
}

#[derive(Clone, Copy)]
enum Field {
    Languages,
    Root,
    Color(ThemeColorSlot),
    Binding(ShortcutAction),
}

pub(super) struct Settings {
    section: Section,
    draft: AppConfigState,
    languages: Entity<InputState>,
    root: Entity<InputState>,
    colors: [Entity<InputState>; 11],
    bindings: [Entity<InputState>; 14],
    _events: Vec<Subscription>,
    saved: bool,
    error: Option<String>,
}

fn split_languages(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    text.split(',').map(|code| code.trim().to_owned()).collect()
}

fn validation_error(draft: &AppConfigState, s: &Strings) -> Option<String> {
    if draft
        .preferred_languages
        .iter()
        .any(|v| v.is_empty() || v.contains('\0'))
    {
        return Some(s.invalid_languages.into());
    }
    if draft.theme.validate().is_err() {
        return Some(s.invalid_color.into());
    }
    if draft.shortcuts.normalized().is_err() {
        let mut seen = std::collections::HashMap::new();
        for action in ShortcutAction::ALL {
            let Ok(binding) = normalize_shortcut(action.binding(&draft.shortcuts)) else {
                return Some(format!("{} · {}", s.invalid_shortcut, action.label(s)));
            };
            if let Some(other) = seen.insert(binding, action.label(s)) {
                return Some(format!("{} · {} / {}", s.conflict, other, action.label(s)));
            }
        }
    }
    None
}

impl Settings {
    fn new(draft: AppConfigState, window: &mut Window, cx: &mut Context<LibraryBrowser>) -> Self {
        let mut events = Vec::new();
        let mut field = |key: Field, value: String, placeholder: String| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            });
            events.push(cx.subscribe(&input, move |view, input, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    view.setting_changed(key, &value, cx);
                }
            }));
            input
        };
        let steam = ThemePalette::steam_default();
        Self {
            section: Section::General,
            languages: field(
                Field::Languages,
                draft.preferred_languages.join(", "),
                "schinese, english".into(),
            ),
            root: field(
                Field::Root,
                draft
                    .steam_root_override
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                "/path/to/Steam".into(),
            ),
            colors: ThemeColorSlot::ALL.map(|slot| {
                let rgb = slot.color(&steam).to_rgb();
                let byte = |v: f32| (v * 255.).round() as u8;
                field(
                    Field::Color(slot),
                    slot.get(&draft.theme.custom).unwrap_or_default().into(),
                    format!("#{:02x}{:02x}{:02x}", byte(rgb.r), byte(rgb.g), byte(rgb.b)),
                )
            }),
            bindings: ShortcutAction::ALL.map(|action| {
                field(
                    Field::Binding(action),
                    action.binding(&draft.shortcuts).into(),
                    "Ctrl+Shift+A".into(),
                )
            }),
            draft,
            _events: events,
            saved: false,
            error: None,
        }
    }

    fn changed(&mut self) {
        self.saved = false;
        self.error = None;
    }
}

impl LibraryBrowser {
    pub(in crate::views) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            return;
        }
        let settings = Settings::new(self.config.clone(), window, cx);
        self.show_modal(Panel::Settings(Box::new(settings)), window, cx);
    }

    fn settings_mut(&mut self) -> Option<&mut Settings> {
        match &mut self.modal.as_mut()?.panel {
            Panel::Settings(form) => Some(form),
            _ => None,
        }
    }

    fn preview_language(
        &mut self,
        language: UiLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.strings.language != language {
            self.strings = tr(language);
            gpui_kit::component::set_locale(language.code());
            self.search.update(cx, |input, cx| {
                input.set_placeholder(self.strings.search_hint, window, cx)
            });
            self.editors.localize(self.strings, window, cx);
            cx.notify();
        }
    }

    fn preview_theme(&mut self, theme: &ThemeSettings, cx: &mut Context<Self>) {
        let palette = ThemePalette::from_settings(theme);
        if self.palette != palette {
            self.palette = palette;
            palette.install(cx);
            cx.notify();
        }
    }

    pub(super) fn restore_interface(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_language(self.config.ui_language, window, cx);
        self.preview_theme(&self.config.theme.clone(), cx);
    }

    fn setting_changed(&mut self, key: Field, value: &str, cx: &mut Context<Self>) {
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
                slot.set(
                    &mut form.draft.theme.custom,
                    (!value.is_empty()).then(|| value.into()),
                );
                if value.is_empty() || parse_hex_rgb(value).is_ok() {
                    if !value.is_empty() {
                        form.draft.theme.preset = ThemePreset::Custom;
                    }
                    let theme = form.draft.theme.clone();
                    self.preview_theme(&theme, cx);
                }
            }
        }
        cx.notify();
    }

    // InputState::set_value deliberately emits no Change event.
    fn replace_setting(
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

    pub(in crate::views) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.state.loading.is_some() {
            return;
        }
        let s = self.strings;
        let Some(form) = self.settings_mut() else {
            return;
        };
        if validation_error(&form.draft, s).is_some() {
            return;
        }
        let draft = form.draft.clone();
        let store = match &self.state.library {
            Some(library) => Ok(library.workspace.profiles.clone()),
            None => self.options.profile_store(),
        };
        match store.and_then(|store| save_settings(&store, draft)) {
            Ok(config) => {
                let root_changed = self.config.steam_root_override != config.steam_root_override;
                let refresh =
                    root_changed || self.config.preferred_languages != config.preferred_languages;
                self.config = config;
                if let Some(form) = self.settings_mut() {
                    form.saved = true;
                    form.error = None;
                }
                if refresh {
                    let selected = if root_changed {
                        None
                    } else {
                        self.state.installation().cloned()
                    };
                    self.reload(selected, cx);
                }
            }
            Err(error) => {
                if let Some(form) = self.settings_mut() {
                    form.saved = false;
                    form.error = Some(format!("{} {}", s.save_failed, s.error(&error)));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn settings_panel(&self, modal: &Modal, form: &Settings, cx: &Context<Self>) -> Div {
        let s = self.strings;
        let p = self.palette;
        let tabs = h_flex().gap(px(10.)).flex_shrink_0().children(
            [
                (Section::General, s.general),
                (Section::Appearance, s.appearance),
                (Section::Shortcuts, s.shortcuts),
            ]
            .into_iter()
            .map(|(section, label)| {
                button(("section", section as usize), label)
                    .flex_1()
                    .when(form.section == section, |b| b.primary())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(Modal {
                            panel: Panel::Settings(form),
                            scroll,
                            focus,
                            ..
                        }) = &mut view.modal
                        {
                            form.section = section;
                            scroll.set_offset(Point::default());
                            window.focus(focus, cx);
                            cx.notify();
                        }
                    }))
            }),
        );
        let body = match form.section {
            Section::General => self.general(form, cx),
            Section::Appearance => self.appearance(form, cx),
            Section::Shortcuts => self.keyboard(form, cx),
        };
        let invalid = validation_error(&form.draft, s);
        let disabled = self.state.loading.is_some() || invalid.is_some();
        let error = invalid.or_else(|| form.error.clone());
        let footer = h_flex()
            .gap(px(10.))
            .flex_shrink_0()
            .pt(px(12.))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .when_some(error, |d, error| d.text_color(p.warning).child(error))
                    .when(form.saved, |d| {
                        d.text_color(p.enabled).child(s.settings_saved)
                    }),
            )
            .child(
                button("cancel-settings", s.cancel)
                    .on_click(cx.listener(|view, _, window, cx| view.close_modal(window, cx))),
            )
            .child(
                button("save-settings", s.save_settings)
                    .primary()
                    .tooltip(self.shortcut_tip(ShortcutAction::SaveDraft))
                    .disabled(disabled)
                    .on_click(cx.listener(|view, _, _, cx| view.save_settings(cx))),
            );
        v_flex()
            .flex_1()
            .min_h_0()
            .gap(px(16.))
            .child(tabs)
            .child(self.modal_scroll(modal, body))
            .child(footer)
    }

    fn settings_group(&self, title: &'static str, hint: &'static str) -> Div {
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

    fn setting_input(&self, field: &Entity<InputState>, label: &'static str, invalid: bool) -> Div {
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

    fn general(&self, form: &Settings, cx: &Context<Self>) -> Div {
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

    fn appearance(&self, form: &Settings, cx: &Context<Self>) -> Div {
        let s = self.strings;
        let p = self.palette;
        let theme = &form.draft.theme;
        let presets = h_flex().gap(px(10.)).children(
            [
                (ThemePreset::Steam, s.steam_default),
                (ThemePreset::SteamMidnight, s.midnight),
                (ThemePreset::SteamSlate, s.slate),
                (ThemePreset::Custom, s.custom),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (preset, label))| {
                let preview = ThemePalette::from_settings(&ThemeSettings {
                    preset,
                    custom: theme.custom.clone(),
                });
                let selected = theme.preset == preset;
                v_flex()
                    .id(("preset", index))
                    .cursor_pointer()
                    .flex_1()
                    .items_center()
                    .py(px(10.))
                    .gap(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if selected { p.accent } else { p.border })
                    .bg(if selected { p.selected } else { p.panel })
                    .hover(move |e| e.border_color(p.blue))
                    .child(h_flex().gap(px(6.)).children(
                        [preview.top, preview.sidebar, preview.card, preview.accent].map(|color| {
                            div()
                                .size(px(16.))
                                .rounded_full()
                                .border_1()
                                .border_color(p.secondary.opacity(0.35))
                                .bg(color)
                        }),
                    ))
                    .child(div().text_size(px(13.)).child(label))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(form) = view.settings_mut() {
                            form.changed();
                            form.draft.theme.preset = preset;
                            let theme = form.draft.theme.clone();
                            view.preview_theme(&theme, cx);
                            cx.notify();
                        }
                    }))
            }),
        );
        let custom = ThemePalette::from_settings(&ThemeSettings {
            preset: ThemePreset::Custom,
            custom: theme.custom.clone(),
        });
        let row = |slot: ThemeColorSlot| {
            let index = slot as usize;
            let invalid = slot
                .get(&theme.custom)
                .is_some_and(|v| parse_hex_rgb(v).is_err());
            let label = slot.label(s);
            h_flex()
                .flex_1()
                .gap(px(8.))
                .text_size(px(13.))
                .child(
                    div()
                        .size(px(22.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(p.secondary.opacity(0.45))
                        .bg(slot.color(&custom)),
                )
                .child(
                    div()
                        .w(px(105.))
                        .text_color(if invalid { p.error } else { p.text })
                        .child(label),
                )
                .child(self.setting_input(&form.colors[index], label, invalid))
                .child(
                    button(("reset-color", index), s.reset)
                        .ghost()
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.replace_setting(Field::Color(slot), String::new(), window, cx)
                        })),
                )
        };
        let colors = self.settings_group(s.custom_colors, s.color_hint).children(
            ThemeColorSlot::ALL.chunks(2).map(|pair| {
                h_flex()
                    .gap(px(24.))
                    .children(pair.iter().copied().map(row))
                    .when(pair.len() == 1, |d| d.child(div().flex_1()))
            }),
        );
        v_flex()
            .gap(px(14.))
            .child(self.settings_group(s.preset, "").child(presets))
            .child(colors)
            .child(
                h_flex().child(button("reset-theme", s.reset_theme).on_click(cx.listener(
                    |view, _, window, cx| {
                        if let Some(form) = view.settings_mut() {
                            for input in &form.colors {
                                input.update(cx, |input, cx| input.set_value("", window, cx));
                            }
                            form.changed();
                            form.draft.theme = ThemeSettings::default();
                            view.preview_theme(&ThemeSettings::default(), cx);
                            cx.notify();
                        }
                    },
                ))),
            )
    }

    fn keyboard(&self, form: &Settings, cx: &Context<Self>) -> Div {
        let s = self.strings;
        let p = self.palette;
        let bindings =
            ShortcutAction::ALL.map(|a| normalize_shortcut(a.binding(&form.draft.shortcuts)).ok());
        let rows = ShortcutAction::ALL
            .into_iter()
            .enumerate()
            .map(|(index, action)| {
                let (preview, invalid) = match &bindings[index] {
                    None => (s.invalid_shortcut.into(), true),
                    Some(key)
                        if bindings
                            .iter()
                            .flatten()
                            .filter(|other| *other == key)
                            .count()
                            > 1 =>
                    {
                        (s.conflict.into(), true)
                    }
                    Some(key) => (format_shortcut_display(key), false),
                };
                h_flex()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .bg(p.card)
                    .rounded(px(5.))
                    .flex_shrink_0()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(action.label(s))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.secondary)
                                    .child(action.description(s)),
                            ),
                    )
                    .child(div().w(px(184.)).child(self.setting_input(
                        &form.bindings[index],
                        action.label(s),
                        invalid,
                    )))
                    .child(
                        div()
                            .w(px(144.))
                            .text_size(px(12.))
                            .text_color(if invalid { p.warning } else { p.blue })
                            .child(preview),
                    )
                    .child(
                        button(("reset-key", index), s.reset)
                            .ghost()
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let value = action.binding(&ShortcutSettings::default()).to_owned();
                                view.replace_setting(Field::Binding(action), value, window, cx);
                            })),
                    )
            });
        v_flex()
            .gap(px(6.))
            .child(
                h_flex()
                    .gap(px(10.))
                    .pb(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .text_color(p.secondary)
                            .child(s.shortcut_hint),
                    )
                    .child(
                        button("reset-shortcuts", s.reset_shortcuts).on_click(cx.listener(
                            |view, _, window, cx| {
                                let defaults = ShortcutSettings::default();
                                for action in ShortcutAction::ALL {
                                    view.replace_setting(
                                        Field::Binding(action),
                                        action.binding(&defaults).into(),
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )),
                    ),
            )
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::{AppConfigState, UiLanguage, split_languages, tr, validation_error};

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
}
