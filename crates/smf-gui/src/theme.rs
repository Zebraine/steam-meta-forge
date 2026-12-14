use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeColor, ThemeMode},
    px, rgb,
};

use crate::i18n::Strings;
use smf_core::{CustomThemeColors, ThemePreset, ThemeSettings, parse_hex_rgb};

// Keep the settings field, palette token and translated label in the same order.
macro_rules! color_slots {
    ($($slot:ident => $field:ident, $token:ident, $label:ident;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ThemeColorSlot { $($slot,)+ }

        impl ThemeColorSlot {
            pub const ALL: [Self; 11] = [$(Self::$slot,)+];

            pub fn label(self, s: &Strings) -> &'static str {
                match self { $(Self::$slot => s.$label,)+ }
            }

            pub fn get(self, colors: &CustomThemeColors) -> Option<&str> {
                match self { $(Self::$slot => colors.$field.as_deref(),)+ }
            }

            pub fn set(self, colors: &mut CustomThemeColors, value: Option<String>) {
                match self { $(Self::$slot => colors.$field = value,)+ }
            }

            pub fn color(self, palette: &ThemePalette) -> Hsla {
                match self { $(Self::$slot => palette.$token,)+ }
            }

            fn apply(self, palette: &mut ThemePalette, color: Hsla) {
                match self { $(Self::$slot => palette.$token = color,)+ }
            }
        }
    }
}

color_slots! {
    Top => top, top, top_bar;
    Sidebar => sidebar, sidebar, sidebar;
    Content => content, content, content;
    Card => card, card, card;
    Accent => accent, accent, accent;
    Text => text, text, primary_text;
    Secondary => secondary, secondary, secondary_text;
    Border => border, border, border;
    Success => success, installed, success;
    Warning => warning, warning, warning;
    Error => error, error, danger;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub top: Hsla,
    pub sidebar: Hsla,
    pub search: Hsla,
    pub content: Hsla,
    pub card: Hsla,
    pub panel: Hsla,
    pub input: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub accent: Hsla,
    pub blue: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub installed: Hsla,
    pub enabled: Hsla,
    pub warning: Hsla,
    pub error: Hsla,
    pub stopped: Hsla,
    pub hero: Hsla,
}

fn mix(base: Hsla, tint: Hsla, amount: f32) -> Hsla {
    base.blend(tint.opacity(amount))
}

fn luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn readable(background: Hsla, preferred: Hsla) -> Hsla {
    if contrast(background, preferred) >= 4.5 {
        preferred
    } else if luminance(background) > 0.179 {
        Hsla::black()
    } else {
        Hsla::white()
    }
}

// Retain as much of the chosen hue as possible while keeping smaller
// foreground text legible on derived surfaces and primary controls.
fn legible_tint(base: Hsla, tint: Hsla, against: Hsla, amount: f32) -> Hsla {
    let preferred = mix(base, tint, amount);
    if contrast(preferred, against) >= 4.5 {
        return preferred;
    }
    let fallback = readable(against, base);
    for weight in [0.25, 0.50, 0.75] {
        let candidate = mix(preferred, fallback, weight);
        if contrast(candidate, against) >= 4.5 {
            return candidate;
        }
    }
    fallback
}

impl ThemePalette {
    pub fn from_settings(settings: &ThemeSettings) -> Self {
        let steam = Self::steam_default();
        let mut p = steam;
        match settings.preset {
            ThemePreset::Steam => return p,
            ThemePreset::SteamMidnight => {
                p.top = rgb(0x0f1217).into();
                p.sidebar = rgb(0x121b26).into();
                p.content = rgb(0x14181e).into();
                p.card = rgb(0x1a2028).into();
                p.border = rgb(0x263341).into();
            }
            ThemePreset::SteamSlate => {
                p.top = rgb(0x1f242d).into();
                p.sidebar = rgb(0x253244).into();
                p.content = rgb(0x282e37).into();
                p.card = rgb(0x303742).into();
                p.accent = rgb(0x47b2ff).into();
                p.border = rgb(0x414d5d).into();
                p.secondary = rgb(0xaebac8).into();
            }
            ThemePreset::Custom => {
                for slot in ThemeColorSlot::ALL {
                    if let Some(hex) = slot
                        .get(&settings.custom)
                        .and_then(|v| parse_hex_rgb(v).ok())
                    {
                        slot.apply(&mut p, rgb(hex).into());
                    }
                }
                if p == steam {
                    return p;
                }
                if p.installed != steam.installed {
                    p.enabled = mix(p.installed, p.text, 0.32);
                }
            }
        }
        p.search = mix(p.sidebar, p.card, 0.55);
        p.panel = mix(p.card, p.text, 0.055);
        p.input = mix(p.content, Hsla::black(), 0.30);
        p.hover = legible_tint(p.panel, p.accent, p.text, 0.10);
        p.selected = legible_tint(p.sidebar, p.accent, p.text, 0.26);
        p.blue = legible_tint(p.accent, p.text, p.card, 0.38);
        p.muted = mix(p.content, p.secondary, 0.72);
        p.stopped = mix(p.secondary, p.installed, 0.24);
        p.hero = mix(p.sidebar, p.accent, 0.36);
        p
    }

    pub fn steam_default() -> Self {
        let color = |hex| Hsla::from(rgb(hex));
        Self {
            top: color(0x171a21),
            sidebar: color(0x1b2838),
            search: color(0x21262e),
            content: color(0x1e2329),
            card: color(0x232931),
            panel: color(0x2a3038),
            input: color(0x161a20),
            hover: color(0x2b3544),
            selected: color(0x2f4b6e),
            accent: color(0x1a9fff),
            blue: color(0x66c0f4),
            text: color(0xdfe3e6),
            secondary: color(0x8f98a0),
            muted: color(0x636d78),
            border: color(0x2e3742),
            installed: color(0x5ba32b),
            enabled: color(0xa4d007),
            warning: color(0xe5c07b),
            error: color(0xd94126),
            stopped: color(0x89ab9b),
            hero: color(0x285579),
        }
    }

    pub fn install(self, cx: &mut App) {
        Theme::change(ThemeMode::Dark, None, cx);
        // update also synchronizes gradient tokens and Base's scrollbar projection.
        Theme::update(cx, |theme| {
            theme.radius = px(4.);
            self.apply_colors(&mut theme.colors);
        });
    }

    fn apply_colors(self, colors: &mut ThemeColor) {
        colors.background = self.content;
        colors.foreground = self.text;
        colors.title_bar = self.top;
        colors.title_bar_border = self.border;
        colors.window_border = self.border;
        colors.border = self.border;
        colors.sidebar = self.sidebar;
        colors.sidebar_border = self.border;
        colors.sidebar_foreground = self.text;
        colors.muted = self.card;
        colors.muted_foreground = self.secondary;
        colors.primary = self.accent;
        colors.primary_foreground = readable(self.accent, self.top);
        colors.primary_hover = legible_tint(self.accent, self.blue, colors.primary_foreground, 1.);
        colors.primary_active = self.selected;
        colors.secondary = self.panel;
        colors.secondary_foreground = self.text;
        colors.secondary_hover = self.hover;
        colors.secondary_active = self.selected;
        colors.button = self.panel;
        colors.button_hover = self.hover;
        colors.button_active = self.selected;
        colors.button_foreground = self.text;
        colors.button_primary = self.accent;
        colors.button_primary_hover = colors.primary_hover;
        colors.button_primary_active = self.selected;
        colors.button_primary_foreground = colors.primary_foreground;
        colors.input = self.input;
        colors.selection = self.accent.opacity(0.35);
        colors.caret = self.blue;
        colors.ring = self.accent;
        colors.accent = self.hover;
        colors.accent_foreground = self.text;
        colors.popover = self.card;
        colors.popover_foreground = self.text;
        colors.overlay = self.input.opacity(0.78);
        colors.list = self.card;
        colors.list_hover = self.hover;
        colors.list_active = self.selected;
        colors.list_active_border = self.accent;
        colors.list_highlight_foreground = self.blue;
        colors.scrollbar = self.top.opacity(0.2);
        colors.scrollbar_thumb = self.muted.opacity(0.85);
        colors.scrollbar_thumb_hover = self.secondary;
        colors.success = self.installed;
        colors.warning = self.warning;
        colors.danger = self.error;
        colors.info = self.blue;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_palette_uses_distinct_surfaces_and_status_colors() {
        let p = ThemePalette::from_settings(&ThemeSettings::default());
        assert_eq!(p.sidebar, rgb(0x1b2838).into());
        assert_eq!(p.selected, rgb(0x2f4b6e).into());
        assert!(p.top.l < p.content.l && p.content.l < p.panel.l);
        assert!(p.text.l > p.secondary.l && p.secondary.l > p.muted.l);
        assert_ne!(p.enabled, p.installed);
        assert_ne!(p.warning, p.error);
    }

    #[test]
    fn presets_keep_distinct_readable_layers_and_ignore_custom_values() {
        for (preset, colors) in [
            (
                ThemePreset::Steam,
                [0x171a21, 0x1b2838, 0x1e2329, 0x232931, 0x1a9fff],
            ),
            (
                ThemePreset::SteamMidnight,
                [0x0f1217, 0x121b26, 0x14181e, 0x1a2028, 0x1a9fff],
            ),
            (
                ThemePreset::SteamSlate,
                [0x1f242d, 0x253244, 0x282e37, 0x303742, 0x47b2ff],
            ),
        ] {
            let p = ThemePalette::from_settings(&ThemeSettings {
                preset,
                custom: CustomThemeColors {
                    top: Some("#ffffff".into()),
                    ..Default::default()
                },
            });
            assert_eq!(
                [p.top, p.sidebar, p.content, p.card, p.accent],
                colors.map(|v| rgb(v).into())
            );
            assert!(p.input.l < p.content.l && p.content.l < p.card.l && p.card.l < p.panel.l);
            assert!(contrast(p.text, p.selected) >= 4.5 && contrast(p.blue, p.card) >= 4.5);
        }
    }

    #[test]
    fn custom_overrides_all_tokens_and_skips_invalid_colors() {
        let mut settings = ThemeSettings {
            preset: ThemePreset::Custom,
            ..Default::default()
        };
        settings.custom.border = Some("invalid".into());
        let steam = ThemePalette::steam_default();
        assert_eq!(ThemePalette::from_settings(&settings), steam);
        settings.custom.accent = Some("#180D29".into());
        settings.custom.card = Some("#211433".into());
        let p = ThemePalette::from_settings(&settings);
        assert_eq!(p.border, steam.border);
        assert_eq!(p.accent, rgb(0x180d29).into());
        assert_ne!(p.selected, steam.selected);
        assert_ne!(p.panel, steam.panel);
        assert!(contrast(p.blue, p.card) >= 4.5);
        let mut colors = ThemeColor::default();
        p.apply_colors(&mut colors);
        assert!(contrast(colors.button_primary, colors.button_primary_foreground) >= 4.5);
        for (index, slot) in ThemeColorSlot::ALL.into_iter().enumerate() {
            slot.set(&mut settings.custom, Some(format!("#1234{index:02x}")));
        }
        let p = ThemePalette::from_settings(&settings);
        for (index, slot) in ThemeColorSlot::ALL.into_iter().enumerate() {
            assert_eq!(slot.color(&p), rgb(0x123400 + index as u32).into());
        }
    }

    #[test]
    fn dark_and_bright_accents_leave_controls_readable() {
        for hex in ["#171a21", "#ffffff", "#ffff00", "#2222aa", "#008080"] {
            let mut settings = ThemeSettings {
                preset: ThemePreset::Custom,
                ..Default::default()
            };
            settings.custom.accent = Some(hex.into());
            settings.custom.sidebar = Some("#333344".into());
            let p = ThemePalette::from_settings(&settings);
            let mut colors = ThemeColor::default();
            p.apply_colors(&mut colors);
            for (fg, bg) in [
                (p.text, p.hover),
                (p.text, p.selected),
                (p.blue, p.card),
                (colors.button_primary_foreground, colors.button_primary),
                (
                    colors.button_primary_foreground,
                    colors.button_primary_hover,
                ),
            ] {
                assert!(contrast(fg, bg) >= 4.5, "{hex} {fg:?} on {bg:?}");
            }
        }
    }

    #[test]
    fn controls_inherit_the_same_palette() {
        let p = ThemePalette::steam_default();
        let mut colors = ThemeColor::default();
        p.apply_colors(&mut colors);
        assert_eq!(colors.input, p.input);
        assert_eq!(colors.list_active, p.selected);
        assert_eq!(colors.button_hover, p.hover);
        assert_eq!(colors.popover, p.card);
        assert_eq!(colors.scrollbar_thumb_hover, p.secondary);
        assert_eq!(colors.ring, p.accent);
    }
}
