use gpui_kit::{
    component::{Disableable, IconName, button::ButtonVariants, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{ThemeAppearance, ThemePreset, ThemeSettings, parse_hex_rgb};

use super::{Field, LibraryBrowser, SettingInput, Settings};
use crate::{
    theme::{ThemeColorSlot, ThemePalette},
    views::{forms::button, icon},
};

pub(super) fn inputs(
    theme: &ThemeSettings,
    field: &mut impl FnMut(Field, String, String) -> SettingInput,
) -> [SettingInput; 11] {
    let steam = ThemePalette::for_preset(ThemePreset::Steam, theme);
    ThemeColorSlot::ALL.map(|slot| {
        let value = slot.get(&theme.custom).unwrap_or_default();
        field(Field::Color(slot), value.into(), slot.hex(&steam))
    })
}

impl Settings {
    pub(super) fn set_color(&mut self, slot: ThemeColorSlot, value: &str) -> Option<ThemePalette> {
        slot.set(
            &mut self.draft.theme.custom,
            (!value.is_empty()).then(|| value.into()),
        );
        if !value.is_empty() {
            parse_hex_rgb(value).ok()?;
            self.draft.theme.preset = ThemePreset::Custom;
        }
        Some(ThemePalette::from_settings(&self.draft.theme))
    }
}

impl LibraryBrowser {
    // Apply a preset, mode or bulk edit in one preview, without emitting 11 input changes.
    fn edit_theme(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut ThemeSettings),
    ) {
        let Some(form) = self.settings_mut() else {
            return;
        };
        let mut next = form.draft.theme.clone();
        edit(&mut next);
        if next.appearance != form.draft.theme.appearance {
            let steam = ThemePalette::for_preset(ThemePreset::Steam, &next);
            for slot in ThemeColorSlot::ALL {
                form.colors[slot as usize].update(cx, |input, cx| {
                    input.set_placeholder(slot.hex(&steam), window, cx)
                });
            }
        }
        if next.custom != form.draft.theme.custom {
            for slot in ThemeColorSlot::ALL {
                let value = slot.get(&next.custom).unwrap_or_default();
                form.colors[slot as usize]
                    .update(cx, |input, cx| input.set_value(value, window, cx));
            }
        }
        form.changed();
        form.draft.theme = next;
        let palette = ThemePalette::from_settings(&form.draft.theme);
        self.preview_theme(palette, cx);
        cx.notify();
    }

    fn preset_card(
        &self,
        preset: ThemePreset,
        theme: &ThemeSettings,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let preview = ThemePalette::for_preset(preset, theme);
        let (name, variant) = self.strings.preset_labels(preset, theme.appearance);
        let selected = theme.preset == preset;
        let swatches = [preview.top, preview.sidebar, preview.card, preview.accent];
        let select = move |view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            view.edit_theme(window, cx, |draft| draft.preset = preset);
        };
        v_flex()
            .id(("preset", preset as usize))
            .role(Role::Button)
            .aria_label(format!("{name} · {variant}"))
            .aria_selected(selected)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .px(px(12.))
            .py(px(8.))
            .gap(px(3.))
            .rounded(px(6.))
            .border_1()
            .border_color(if selected { p.blue } else { p.border })
            .bg(if selected { p.selected } else { p.panel })
            .hover(move |e| e.border_color(p.blue))
            .focus(move |e| e.border_color(p.blue))
            .child(
                h_flex()
                    .justify_between()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name)
                    .when(selected, |row| {
                        row.child(icon(IconName::Check, p.text, 14.))
                    }),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(if selected { p.text } else { p.secondary })
                    .child(variant),
            )
            .child(
                h_flex()
                    .pt(px(2.))
                    .gap(px(5.))
                    .children(swatches.map(|color| {
                        div()
                            .size(px(15.))
                            .rounded_full()
                            .border_1()
                            .border_color(p.secondary.opacity(0.4))
                            .bg(color)
                    })),
            )
            .on_click(cx.listener(move |view, _, window, cx| select(view, window, cx)))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                    cx.stop_propagation();
                    select(view, window, cx);
                }
            }))
    }

    pub(super) fn appearance(&self, form: &Settings, cx: &Context<Self>) -> Div {
        let s = self.strings;
        let p = self.palette;
        let theme = &form.draft.theme;
        let modes = h_flex()
            .bg(p.card)
            .rounded(px(6.))
            .p(px(15.))
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(s.appearance_mode),
            )
            .children(
                [
                    (ThemeAppearance::Dark, IconName::Moon, s.dark),
                    (ThemeAppearance::Light, IconName::Sun, s.light),
                ]
                .map(|(appearance, icon, label)| {
                    button(("appearance", appearance as usize), label)
                        .icon(icon)
                        .w(px(116.))
                        .when(theme.appearance == appearance, |b| b.primary())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.edit_theme(window, cx, |draft| draft.appearance = appearance);
                        }))
                }),
            );
        let presets = div()
            .grid()
            .grid_cols(4)
            .gap(px(8.))
            .children(ThemePreset::ALL.map(|preset| self.preset_card(preset, theme, cx)))
            .child(
                h_flex()
                    .col_span(3)
                    .gap(px(12.))
                    .pl(px(8.))
                    .child(
                        button("copy-preset", s.copy_preset)
                            .icon(IconName::Copy)
                            .disabled(theme.preset == ThemePreset::Custom)
                            .on_click(cx.listener(|view, _, window, cx| {
                                let custom = view.palette.to_custom_colors();
                                view.edit_theme(window, cx, |draft| {
                                    draft.custom = custom;
                                    draft.preset = ThemePreset::Custom;
                                });
                            })),
                    )
                    .child(button("reset-theme", s.reset_theme).on_click(cx.listener(
                        |view, _, window, cx| {
                            view.edit_theme(window, cx, |draft| *draft = ThemeSettings::default());
                        },
                    ))),
            );
        let custom = ThemePalette::for_preset(ThemePreset::Custom, theme);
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
            .child(modes)
            .child(self.settings_group(s.preset, "").child(presets))
            .child(colors)
    }
}
