use gpui_kit::{
    component::{button::ButtonVariants, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{ShortcutSettings, normalize_shortcut};

use super::{LibraryBrowser, Panel, Settings};
use crate::{
    i18n::Strings,
    shortcuts::{CapturedShortcut, ShortcutAction, capture_keystroke, format_shortcut_display},
    views::forms::button,
};

impl<I> Settings<I> {
    pub(super) fn toggle_recording(&mut self, action: ShortcutAction) {
        self.recording = (self.recording != Some(action)).then_some(action);
        self.error = None;
    }

    pub(super) fn cancel_recording(&mut self) {
        if self.recording.take().is_some() {
            self.error = None;
        }
    }

    pub(super) fn record_keystroke(&mut self, stroke: &Keystroke, s: &Strings) -> bool {
        let Some(action) = self.recording else {
            return false;
        };
        match capture_keystroke(stroke) {
            CapturedShortcut::Ignore => return false,
            CapturedShortcut::Cancel => self.cancel_recording(),
            CapturedShortcut::Recorded(binding) => {
                action.set(&mut self.draft.shortcuts, binding);
                self.changed();
                self.recording = None;
            }
            CapturedShortcut::Unsupported => self.error = Some(s.unsupported_shortcut.into()),
        }
        true
    }

    pub(super) fn reset_shortcuts(&mut self, action: Option<ShortcutAction>) {
        let defaults = ShortcutSettings::default();
        match action {
            Some(action) => action.set(&mut self.draft.shortcuts, action.binding(&defaults).into()),
            None => self.draft.shortcuts = defaults,
        }
        self.recording = None;
        self.changed();
    }
}

pub(super) fn validation_error(shortcuts: &ShortcutSettings, s: &Strings) -> Option<String> {
    if shortcuts.normalized().is_err() {
        let mut seen = std::collections::HashMap::new();
        for action in ShortcutAction::ALL {
            let Ok(binding) = normalize_shortcut(action.binding(shortcuts)) else {
                return Some(format!("{} · {}", s.invalid_shortcut, action.label(s)));
            };
            if let Some(other) = seen.insert(binding, action.label(s)) {
                return Some(format!("{} · {} / {}", s.conflict, other, action.label(s)));
            }
        }
    }
    None
}

impl LibraryBrowser {
    pub(in crate::views) fn is_recording_shortcut(&self) -> bool {
        matches!(self.modal.as_ref().map(|m| &m.panel),
            Some(Panel::Settings(form)) if form.recording.is_some())
    }

    fn toggle_shortcut_recording(
        &mut self,
        action: ShortcutAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = self.settings_mut() {
            form.toggle_recording(action);
            if form.recording.is_some() {
                window.blur(cx);
            }
            cx.notify();
        }
    }

    pub(in crate::views) fn record_shortcut_keystroke(
        &mut self,
        stroke: &Keystroke,
        cx: &mut Context<Self>,
    ) {
        let s = self.strings;
        if let Some(form) = self.settings_mut()
            && form.record_keystroke(stroke, s)
        {
            cx.notify();
        }
    }

    fn reset_shortcuts(&mut self, action: Option<ShortcutAction>, cx: &mut Context<Self>) {
        if let Some(form) = self.settings_mut() {
            form.reset_shortcuts(action);
            cx.notify();
        }
    }

    pub(super) fn keyboard(&self, form: &Settings, cx: &Context<Self>) -> Div {
        let s = self.strings;
        let p = self.palette;
        let bindings =
            ShortcutAction::ALL.map(|a| normalize_shortcut(a.binding(&form.draft.shortcuts)).ok());
        let has_conflict = |key: &str| {
            bindings
                .iter()
                .flatten()
                .filter(|other| *other == key)
                .count()
                > 1
        };
        let rows = ShortcutAction::ALL
            .into_iter()
            .enumerate()
            .map(|(index, action)| {
                let warning = match &bindings[index] {
                    None => Some(s.invalid_shortcut),
                    Some(key) if has_conflict(key) => Some(s.shortcut_conflict),
                    Some(_) => None,
                };
                let recording = form.recording == Some(action);
                let label = if recording {
                    s.recording_shortcut.into()
                } else {
                    format_shortcut_display(action.binding(&form.draft.shortcuts))
                };
                let accessible_label = format!("{} · {label}", action.label(s));
                let capture = button(("record-key", index), label)
                    .w(px(220.))
                    .accessibility_label(accessible_label)
                    .when(recording, |b| b.primary())
                    .when(!recording, |b| {
                        b.tooltip(s.record_shortcut)
                            .border_color(p.input_border)
                            .when(warning.is_some(), |b| {
                                b.border_color(p.warning).bg(p.warning.opacity(0.1))
                            })
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.toggle_shortcut_recording(action, window, cx);
                    }));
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
                    .when_some(warning, |row, warning| {
                        row.child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.warning)
                                .child(warning),
                        )
                    })
                    .child(capture)
                    .child(
                        button(("reset-key", index), s.reset)
                            .ghost()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.reset_shortcuts(Some(action), cx);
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
                        button("reset-shortcuts", s.reset_shortcuts)
                            .on_click(cx.listener(|view, _, _, cx| view.reset_shortcuts(None, cx))),
                    ),
            )
            .children(rows)
    }
}
