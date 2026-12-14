use gpui_kit::{
    component::{button::ButtonVariants, h_flex, v_flex},
    *,
};
use smf_core::{ShortcutSettings, normalize_shortcut};

use super::{Field, LibraryBrowser, SettingInput, Settings};
use crate::{
    i18n::Strings,
    shortcuts::{ShortcutAction, format_shortcut_display},
    views::forms::button,
};

pub(super) fn inputs(
    shortcuts: &ShortcutSettings,
    field: &mut impl FnMut(Field, String, String) -> SettingInput,
) -> [SettingInput; 14] {
    ShortcutAction::ALL.map(|action| {
        field(
            Field::Binding(action),
            action.binding(shortcuts).into(),
            "Ctrl+Shift+A".into(),
        )
    })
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
    pub(super) fn keyboard(&self, form: &Settings, cx: &Context<Self>) -> Div {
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
