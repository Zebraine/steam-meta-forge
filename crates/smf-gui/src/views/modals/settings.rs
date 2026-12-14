mod appearance;
mod general;
mod shortcuts;

use gpui_kit::{
    component::{Disableable, button::ButtonVariants, h_flex, input, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppConfigState, UiLanguage};

use super::{LibraryBrowser, Modal, Panel};
use crate::{
    i18n::{Strings, tr},
    loader::{save_settings, settings_require_reload},
    shortcuts::ShortcutAction,
    theme::{ThemeColorSlot, ThemePalette},
    views::forms::button,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Section {
    #[default]
    General,
    Appearance,
    Shortcuts,
}

#[derive(Clone, Copy)]
enum Field {
    Languages,
    Root,
    Color(ThemeColorSlot),
}

type SettingInput = Entity<input::InputState>;

// The draft and recording state can be exercised without a window or live inputs.
#[derive(Default)]
pub(super) struct Settings<I = SettingInput> {
    section: Section,
    draft: AppConfigState,
    languages: I,
    root: I,
    colors: [I; 11],
    recording: Option<ShortcutAction>,
    _events: Vec<Subscription>,
    saved: bool,
    error: Option<String>,
}

fn validation_error(draft: &AppConfigState, s: &Strings) -> Option<String> {
    if !general::valid_languages(&draft.preferred_languages) {
        return Some(s.invalid_languages.into());
    }
    if draft.theme.validate().is_err() {
        return Some(s.invalid_color.into());
    }
    shortcuts::validation_error(&draft.shortcuts, s)
}

impl Settings {
    fn new(draft: AppConfigState, window: &mut Window, cx: &mut Context<LibraryBrowser>) -> Self {
        let mut events = Vec::new();
        let mut field = |key: Field, value: String, placeholder: String| {
            let input = cx.new(|cx| {
                input::InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            });
            events.push(cx.subscribe(&input, move |view, input, event, cx| {
                if matches!(event, input::InputEvent::Change) {
                    let value = input.read(cx).value();
                    view.setting_changed(key, &value, cx);
                }
            }));
            input
        };
        let (languages, root) = general::inputs(&draft, &mut field);
        Self {
            section: Section::General,
            languages,
            root,
            colors: appearance::inputs(&draft.theme, &mut field),
            recording: None,
            draft,
            _events: events,
            saved: false,
            error: None,
        }
    }
}

impl<I> Settings<I> {
    fn select_section(&mut self, section: Section) {
        self.cancel_recording();
        self.section = section;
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

    fn preview_language(&mut self, lang: UiLanguage, window: &mut Window, cx: &mut Context<Self>) {
        if self.strings.language != lang {
            self.strings = tr(lang);
            gpui_kit::component::set_locale(lang.code());
            self.search.update(cx, |input, cx| {
                input.set_placeholder(self.strings.search_hint, window, cx)
            });
            self.editors.localize(self.strings, window, cx);
            cx.notify();
        }
    }

    pub(in crate::views) fn preview_theme(
        &mut self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) {
        if self.palette != palette {
            self.palette = palette;
            palette.install(cx);
            cx.notify();
        }
    }

    pub(super) fn restore_interface(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_language(self.config.ui_language, window, cx);
        self.preview_theme(ThemePalette::from_settings(&self.config.theme), cx);
    }

    pub(in crate::views) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.state.loading.is_some() {
            return;
        }
        let s = self.strings;
        let Some(form) = self.settings_mut() else {
            return;
        };
        form.cancel_recording();
        if validation_error(&form.draft, s).is_some() {
            cx.notify();
            return;
        }
        let draft = form.draft.clone();
        let store = match &self.state.library {
            Some(library) => Ok(library.workspace.profiles.clone()),
            None => self.options.profile_store(),
        };
        let result = store.and_then(|store| save_settings(&store, draft));
        if let Some(form) = self.settings_mut() {
            form.saved = result.is_ok();
            form.error = result
                .as_ref()
                .err()
                .map(|e| format!("{} {}", s.save_failed, s.error(e)));
        }
        if let Ok(config) = result {
            let root_changed = self.config.steam_root_override != config.steam_root_override;
            let refresh = settings_require_reload(&self.config, &config);
            self.config = config;
            if refresh {
                let selected = self.state.installation().filter(|_| !root_changed).cloned();
                self.reload(selected, cx);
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
                        if let Some(modal) = &mut view.modal
                            && let Panel::Settings(form) = &mut modal.panel
                        {
                            form.select_section(section);
                            modal.scroll.set_offset(Point::default());
                            window.focus(&modal.focus, cx);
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
        let show_saved = form.saved && form.error.is_none() && invalid.is_none();
        let footer = h_flex()
            .gap(px(10.))
            .flex_shrink_0()
            .pt(px(12.))
            .border_t_1()
            .border_color(p.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .text_color(if show_saved { p.enabled } else { p.warning })
                    .children(invalid)
                    .children(form.error.clone())
                    .when(show_saved, |d| d.child(s.settings_saved)),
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
}

#[cfg(test)]
mod tests;
