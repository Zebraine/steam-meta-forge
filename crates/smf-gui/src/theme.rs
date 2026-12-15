use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeColor, ThemeMode},
    px, rgb,
};

use crate::i18n::Strings;
use smf_core::{CustomThemeColors, ThemeAppearance, ThemePreset, ThemeSettings, parse_hex_rgb};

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

            pub fn hex(self, palette: &ThemePalette) -> String {
                let rgb = self.color(palette).to_rgb();
                let byte = |v: f32| (v * 255.).round() as u8;
                format!("#{:02x}{:02x}{:02x}", byte(rgb.r), byte(rgb.g), byte(rgb.b))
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
    pub appearance: ThemeAppearance,
    pub top: Hsla,
    pub sidebar: Hsla,
    pub search: Hsla,
    pub content: Hsla,
    pub card: Hsla,
    pub panel: Hsla,
    pub input: Hsla,
    pub input_border: Hsla,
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

// Keep the original shade if possible. Custom themes can have nearly identical
// colors, so try neutral tints if the palette alone cannot separate the surfaces.
fn distinct_color(base: Hsla, tint: Hsla, fallback: Hsla, against: &[(Hsla, f32)]) -> Hsla {
    let distinct = |color| {
        against
            .iter()
            .all(|&(surface, minimum)| contrast(color, surface) >= minimum)
    };
    if distinct(base) {
        return base;
    }
    for target in [tint, fallback, Hsla::black(), Hsla::white()] {
        for step in 1..=20 {
            let candidate = mix(base, target, step as f32 / 20.);
            if distinct(candidate) {
                return candidate;
            }
        }
    }
    // Conflicting custom surfaces may have no common solution.
    fallback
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

// RGB values in ThemeColorSlot::ALL order. Custom starts with the matching Steam row.
#[rustfmt::skip]
fn base_colors(preset: ThemePreset, appearance: ThemeAppearance) -> [u32; 11] {
    use ThemeAppearance::*;
    use ThemePreset::*;
    match (preset, appearance) {
        //                          Top       Sidebar   Content   Card      Accent    Text      Secondary Border    Success   Warning   Error
        (Steam | Custom, Dark)  => [0x171a21, 0x1b2838, 0x1e2329, 0x232931, 0x1a9fff, 0xdfe3e6, 0x8f98a0, 0x2e3742, 0x5ba32b, 0xe5c07b, 0xd94126],
        (Steam | Custom, Light) => [0xd6e3f0, 0xe5eef7, 0xf1f6fb, 0xffffff, 0x0074bc, 0x17283c, 0x40566e, 0xbdcddd, 0x347121, 0x865600, 0xb53625],
        (Ayu, Dark)             => [0x0b0e14, 0x0d1017, 0x131721, 0x1b202b, 0xffb454, 0xbfbdb6, 0x8a9199, 0x2d3640, 0xaad94c, 0xe6b450, 0xf26d78],
        (Ayu, Light)            => [0xf8f9fa, 0xfcfcfc, 0xf3f4f5, 0xffffff, 0xff9940, 0x5c6166, 0x626970, 0xd9dadd, 0x5c7e00, 0x955600, 0xc43b44],
        (Gruvbox, Dark)         => [0x1d2021, 0x282828, 0x32302f, 0x3c3836, 0xfabd2f, 0xebdbb2, 0xbdae93, 0x504945, 0xb8bb26, 0xfe8019, 0xfb4934],
        (Gruvbox, Light)        => [0xebdbb2, 0xf2e5bc, 0xfbf1c7, 0xf9f5d7, 0xb57614, 0x3c3836, 0x5c5147, 0xd5c4a1, 0x636900, 0xaf3a03, 0x9d0006],
        (Nord, Dark)            => [0x242933, 0x2e3440, 0x3b4252, 0x434c5e, 0x88c0d0, 0xeceff4, 0xd8dee9, 0x4c566a, 0xa3be8c, 0xebcb8b, 0xbf616a],
        (Nord, Light)           => [0xd8dee9, 0xe5e9f0, 0xeceff4, 0xf8f9fc, 0x5e81ac, 0x2e3440, 0x434c5e, 0xb8c3d4, 0x426433, 0x84490e, 0x993c4a],
        (Solarized, Dark)       => [0x00212b, 0x002b36, 0x073642, 0x083844, 0x268bd2, 0x93a1a1, 0x839496, 0x586e75, 0x859900, 0xb58900, 0xdc322f],
        (Solarized, Light)      => [0xeee8d5, 0xfdf6e3, 0xe6dfcb, 0xfffbee, 0x268bd2, 0x073642, 0x425e67, 0xbbb7a7, 0x536600, 0x885b00, 0xb52a28],
        (TokyoNight, Dark)      => [0x16161e, 0x1a1b26, 0x24283b, 0x292e42, 0x7aa2f7, 0xc0caf5, 0xa9b1d6, 0x414868, 0x9ece6a, 0xe0af68, 0xf7768e],
        (TokyoNight, Light)     => [0xd5d6db, 0xe1e2e7, 0xe9e9ec, 0xf1f2f6, 0x2e7de9, 0x343b58, 0x48516f, 0xc1c4ce, 0x385a10, 0x854a06, 0xb02345],
        (Dracula, Dark)         => [0x21222c, 0x282a36, 0x343746, 0x44475a, 0xbd93f9, 0xf8f8f2, 0xbfbfca, 0x6272a4, 0x50fa7b, 0xffb86c, 0xff5555],
        (Dracula, Light)        => [0xecebe2, 0xf5f4ec, 0xfffbeb, 0xfffff5, 0x644ac9, 0x1f1f1f, 0x545454, 0xcccbc2, 0x14710a, 0x965100, 0xcb3a2a],
        (Catppuccin, Dark)      => [0x11111b, 0x181825, 0x1e1e2e, 0x313244, 0x89b4fa, 0xcdd6f4, 0xa6adc8, 0x45475a, 0xa6e3a1, 0xf9e2af, 0xf38ba8],
        (Catppuccin, Light)     => [0xdce0e8, 0xe6e9ef, 0xeff1f5, 0xffffff, 0x1e66f5, 0x4c4f69, 0x53576d, 0xbcc0cc, 0x287221, 0x905800, 0xd20f39],
        (One, Dark)             => [0x21252b, 0x282c34, 0x2c313c, 0x333842, 0x61afef, 0xabb2bf, 0x939baa, 0x3e4451, 0x98c379, 0xe5c07b, 0xe06c75],
        (One, Light)            => [0xeaeaeb, 0xf0f0f1, 0xfafafa, 0xffffff, 0x4078f2, 0x383a42, 0x565961, 0xd0d0d0, 0x427624, 0x925a00, 0xca1243],
        (Everforest, Dark)      => [0x232a2e, 0x2d353b, 0x343f44, 0x3d484d, 0xa7c080, 0xd3c6aa, 0x9da9a0, 0x475258, 0xa7c080, 0xdbbc7f, 0xe67e80],
        (Everforest, Light)     => [0xefebd4, 0xf4f0d9, 0xfdf6e3, 0xfffbef, 0x8da101, 0x424d52, 0x525f63, 0xe0dcc7, 0x526900, 0x8a5600, 0xb82b3a],
        (RosePine, Dark)        => [0x191724, 0x1f1d2e, 0x26233a, 0x2a283e, 0xc4a7e7, 0xe0def4, 0x908caa, 0x403d52, 0x9ccfd8, 0xf6c177, 0xeb6f92],
        (RosePine, Light)       => [0xf2e9e1, 0xfaf4ed, 0xfffaf3, 0xffffff, 0x907aa9, 0x575279, 0x625c7c, 0xdfdbdd, 0x286983, 0x955600, 0xb03757],
        (Kanagawa, Dark)        => [0x16161d, 0x1f1f28, 0x2a2a37, 0x363646, 0x7e9cd8, 0xdcd7ba, 0xc8c093, 0x54546d, 0x98bb6c, 0xe6c384, 0xe82424],
        (Kanagawa, Light)       => [0xe7dba0, 0xf2ecbc, 0xf5f0c9, 0xf9f6dc, 0x4d699b, 0x545464, 0x555563, 0xc9cbd1, 0x486425, 0x784f15, 0xa12a39],
    }
}

impl ThemePalette {
    pub fn from_settings(settings: &ThemeSettings) -> Self {
        Self::for_preset(settings.preset, settings)
    }

    pub fn for_preset(preset: ThemePreset, settings: &ThemeSettings) -> Self {
        let appearance = settings.appearance;
        let mut colors = base_colors(preset, appearance);
        if preset == ThemePreset::Custom {
            for slot in ThemeColorSlot::ALL {
                if let Some(hex) = slot
                    .get(&settings.custom)
                    .and_then(|s| parse_hex_rgb(s).ok())
                {
                    colors[slot as usize] = hex;
                }
            }
        }
        let [
            top,
            sidebar,
            content,
            card,
            accent,
            text,
            secondary,
            border,
            installed,
            warning,
            error,
        ] = colors.map(|hex| Hsla::from(rgb(hex)));

        // Keep the original Steam client surfaces exact, including when copied to Custom.
        let steam = appearance == ThemeAppearance::Dark
            && colors == base_colors(ThemePreset::Steam, ThemeAppearance::Dark);
        let light = appearance == ThemeAppearance::Light;
        let control_surface = |base, tint, minimum| {
            distinct_color(
                base,
                tint,
                readable(text, card),
                &[(card, minimum), (text, 4.5)],
            )
        };
        let (panel, input) = if steam {
            (rgb(0x2a3038).into(), rgb(0x161a20).into())
        } else if light {
            // Near-white cards have too little headroom for a lighter input.
            let input = if luminance(card) > 0.92 {
                mix(card, content, 0.45)
            } else {
                mix(card, Hsla::white(), 0.78)
            };
            (
                control_surface(mix(card, sidebar, 0.42), border, 1.07),
                control_surface(input, border, 1.05),
            )
        } else {
            // A lighter panel can leave too little contrast for text (Solarized).
            (
                control_surface(mix(card, text, 0.055), Hsla::black(), 1.07),
                control_surface(mix(content, Hsla::black(), 0.30), Hsla::black(), 1.05),
            )
        };
        let search = if steam {
            rgb(0x21262e).into()
        } else {
            mix(sidebar, card, 0.55)
        };
        let border_surfaces: &[_] = if light {
            &[(input, 2.1), (card, 2.1), (panel, 2.1), (search, 2.1)]
        } else {
            &[(input, 2.2), (card, 1.75), (panel, 1.55)]
        };
        let input_border = distinct_color(border, secondary, readable(card, text), border_surfaces);
        let hover = legible_tint(panel, accent, text, if light { 0.08 } else { 0.10 });
        let selected = legible_tint(sidebar, accent, text, if light { 0.17 } else { 0.26 });

        // Use the companion hue for two-tone accents, also after a copy to Custom.
        let link = match colors[ThemeColorSlot::Accent as usize] {
            0xffb454 => rgb(0x39bae6).into(),
            0xff9940 => rgb(0x399ee6).into(),
            0xfabd2f => rgb(0xfe8019).into(),
            0xb57614 => rgb(0xaf3a03).into(),
            _ => accent,
        };
        // Links and status labels appear on several surfaces. Check against the
        // least luminous light surface so they remain readable off the card too.
        let surface = if light {
            [top, sidebar, content, card, selected, hover]
                .into_iter()
                .min_by(|a, b| luminance(*a).total_cmp(&luminance(*b)))
                .unwrap()
        } else {
            card
        };
        // Custom overrides can mix light and dark backgrounds. In that case
        // prioritize the actual surface where each label is used.
        let label = |base, tint, amount, background| {
            let color = legible_tint(base, tint, surface, amount);
            if contrast(color, background) >= 4.5 {
                color
            } else {
                legible_tint(base, tint, background, amount)
            }
        };
        let blue = label(text, link, 1., card);
        let enabled = label(installed, text, 0.20, top);
        let stopped = label(secondary, installed, 0.24, top);

        let mut palette = Self {
            appearance,
            top,
            sidebar,
            content,
            card,
            accent,
            text,
            secondary,
            border,
            installed,
            warning,
            error,
            panel,
            input,
            input_border,
            hover,
            selected,
            blue,
            enabled,
            stopped,
            search,
            muted: mix(content, secondary, 0.72),
            hero: mix(sidebar, accent, 0.36),
        };
        if steam {
            palette.hover = rgb(0x2b3544).into();
            palette.selected = rgb(0x2f4b6e).into();
            palette.blue = rgb(0x66c0f4).into();
            palette.muted = rgb(0x636d78).into();
            palette.enabled = rgb(0xa4d007).into();
            palette.stopped = rgb(0x89ab9b).into();
            palette.hero = rgb(0x285579).into();
        }
        palette
    }

    #[expect(
        clippy::wrong_self_convention,
        reason = "Borrow the full palette to export just its editable slots"
    )]
    pub fn to_custom_colors(&self) -> CustomThemeColors {
        let mut custom = CustomThemeColors::default();
        for slot in ThemeColorSlot::ALL {
            slot.set(&mut custom, Some(slot.hex(self)));
        }
        custom
    }

    pub fn overlay(self) -> Hsla {
        match self.appearance {
            ThemeAppearance::Dark => self.input.opacity(0.82),
            ThemeAppearance::Light => Hsla::black().opacity(0.30),
        }
    }

    pub fn install(self, cx: &mut App) {
        let mode = match self.appearance {
            ThemeAppearance::Dark => ThemeMode::Dark,
            ThemeAppearance::Light => ThemeMode::Light,
        };
        Theme::change(mode, None, cx);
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
        let tint = if colors.primary_foreground.l > 0.5 {
            Hsla::black()
        } else {
            Hsla::white()
        };
        colors.primary_hover = legible_tint(self.accent, tint, colors.primary_foreground, 0.12);
        colors.primary_active = legible_tint(self.accent, tint, colors.primary_foreground, 0.22);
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
        colors.button_primary_active = colors.primary_active;
        colors.button_primary_foreground = colors.primary_foreground;
        // GPUI uses this token for control borders. Views set the fill separately.
        colors.input = self.input_border;
        colors.selection = self.accent.opacity(0.35);
        colors.caret = self.blue;
        colors.link = self.blue;
        colors.ring = self.accent;
        colors.accent = self.hover;
        colors.accent_foreground = self.text;
        colors.popover = self.card;
        colors.popover_foreground = self.text;
        colors.overlay = self.overlay();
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
        assert_eq!(
            [p.top, p.sidebar, p.content, p.card, p.accent],
            [0x171a21, 0x1b2838, 0x1e2329, 0x232931, 0x1a9fff].map(|hex| rgb(hex).into())
        );
        assert_eq!(p.selected, rgb(0x2f4b6e).into());
        assert_eq!(
            [
                p.panel, p.input, p.search, p.hover, p.blue, p.muted, p.enabled, p.stopped, p.hero
            ],
            [
                0x2a3038, 0x161a20, 0x21262e, 0x2b3544, 0x66c0f4, 0x636d78, 0xa4d007, 0x89ab9b,
                0x285579,
            ]
            .map(|hex| rgb(hex).into())
        );
        assert!(p.top.l < p.content.l && p.content.l < p.panel.l);
        assert!(p.text.l > p.secondary.l && p.secondary.l > p.muted.l);
        assert_ne!(p.enabled, p.installed);
        assert_ne!(p.warning, p.error);
    }

    const MODES: [ThemeAppearance; 2] = [ThemeAppearance::Dark, ThemeAppearance::Light];

    fn assert_control_contrast(preset: ThemePreset, p: ThemePalette) {
        let check = |label: &str, fg, bg, minimum| {
            let ratio = contrast(fg, bg);
            assert!(
                ratio >= minimum,
                "{preset:?} {:?} {label}: {ratio} < {minimum}",
                p.appearance
            );
        };
        check("input/card", p.input, p.card, 1.05);
        check("panel/card", p.panel, p.card, 1.07);
        check("text/input", p.text, p.input, 4.5);
        check("text/panel", p.text, p.panel, 4.5);
        match p.appearance {
            ThemeAppearance::Light => {
                check("border/input", p.input_border, p.input, 2.0);
                check("border/card", p.input_border, p.card, 2.0);
                check("border/panel", p.input_border, p.panel, 2.0);
                check("border/search", p.input_border, p.search, 2.0);
            }
            ThemeAppearance::Dark => {
                check("border/input", p.input_border, p.input, 2.2);
                check("border/card", p.input_border, p.card, 1.75);
                check("border/panel", p.input_border, p.panel, 1.55);
            }
        }
    }

    #[test]
    fn built_in_palettes_meet_wcag_aa_for_text_and_primary_controls() {
        for appearance in MODES {
            for preset in ThemePreset::BUILT_IN {
                let p = ThemePalette::from_settings(&ThemeSettings {
                    preset,
                    appearance,
                    ..Default::default()
                });
                let mut colors = ThemeColor::default();
                p.apply_colors(&mut colors);
                assert_control_contrast(preset, p);
                let primary_fg = colors.button_primary_foreground;
                for (label, fg, bg) in [
                    ("text/top", p.text, p.top),
                    ("text/sidebar", p.text, p.sidebar),
                    ("text/content", p.text, p.content),
                    ("text/card", p.text, p.card),
                    ("text/hover", p.text, p.hover),
                    ("text/selected", p.text, p.selected),
                    ("blue/card", p.blue, p.card),
                    ("enabled/top", p.enabled, p.top),
                    ("stopped/top", p.stopped, p.top),
                    ("primary", primary_fg, colors.button_primary),
                    ("primary hover", primary_fg, colors.button_primary_hover),
                    ("primary active", primary_fg, colors.button_primary_active),
                ] {
                    let ratio = contrast(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{preset:?} {appearance:?} {label}: {ratio} ({fg:?} on {bg:?})"
                    );
                }
                match appearance {
                    ThemeAppearance::Dark => {
                        assert!(luminance(p.input) < luminance(p.content));
                        let can_lighten_panel = contrast(p.text, p.card) >= 4.5 * 1.07;
                        assert_eq!(luminance(p.panel) > luminance(p.card), can_lighten_panel);
                    }
                    ThemeAppearance::Light => {
                        if luminance(p.card) > 0.92 {
                            assert!(luminance(p.input) < luminance(p.card));
                        } else {
                            assert!(luminance(p.input) > luminance(p.card));
                            assert!(contrast(p.input, p.card) >= 1.06);
                        }
                        for label in [p.blue, p.enabled, p.stopped] {
                            for surface in
                                [p.top, p.sidebar, p.content, p.card, p.hover, p.selected]
                            {
                                assert!(
                                    contrast(label, surface) >= 4.5,
                                    "{preset:?} {label:?} on {surface:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn custom_controls_stay_distinct_with_faint_borders_and_secondary_colors() {
        for (appearance, card, border) in [
            (ThemeAppearance::Light, "#ffffff", "#fafafa"),
            (ThemeAppearance::Dark, "#101010", "#141414"),
        ] {
            let p = ThemePalette::from_settings(&ThemeSettings {
                preset: ThemePreset::Custom,
                appearance,
                custom: CustomThemeColors {
                    card: Some(card.into()),
                    border: Some(border.into()),
                    secondary: Some(border.into()),
                    ..Default::default()
                },
            });
            assert_control_contrast(ThemePreset::Custom, p);
        }
    }

    #[test]
    fn copy_to_custom_round_trips_all_eleven_slots_in_both_modes() {
        for appearance in MODES {
            for preset in ThemePreset::BUILT_IN {
                let mut settings = ThemeSettings {
                    preset,
                    appearance,
                    ..Default::default()
                };
                let palette = ThemePalette::from_settings(&settings);
                settings.custom.top = Some("#ff00ff".into());
                assert_eq!(ThemePalette::from_settings(&settings), palette);
                settings.custom = palette.to_custom_colors();
                for slot in ThemeColorSlot::ALL {
                    let hex = slot.get(&settings.custom).unwrap();
                    assert_eq!(smf_core::normalize_hex_rgb(hex).unwrap(), hex);
                    assert_eq!(
                        slot.color(&palette),
                        rgb(parse_hex_rgb(hex).unwrap()).into()
                    );
                }
                settings.preset = ThemePreset::Custom;
                assert_eq!(ThemePalette::from_settings(&settings), palette);
            }
        }
    }

    #[test]
    fn custom_overrides_only_valid_slots_on_the_matching_steam_base() {
        for appearance in MODES {
            let mut settings = ThemeSettings {
                appearance,
                preset: ThemePreset::Custom,
                ..Default::default()
            };
            let steam = ThemePalette::for_preset(ThemePreset::Steam, &settings);
            settings.custom.border = Some("invalid".into());
            assert_eq!(ThemePalette::from_settings(&settings), steam);
            settings.custom.accent = Some("#180D29".into());
            settings.custom.card = Some("#211433".into());
            let p = ThemePalette::from_settings(&settings);
            assert_eq!(p.border, steam.border);
            assert_eq!(p.top, steam.top);
            assert_eq!(p.accent, rgb(0x180d29).into());
            assert_eq!(p.to_custom_colors().accent.as_deref(), Some("#180d29"));
            assert_ne!(p.selected, steam.selected);
            assert_ne!(p.panel, steam.panel);
            assert!(contrast(p.blue, p.card) >= 4.5);
            for (index, slot) in ThemeColorSlot::ALL.into_iter().enumerate() {
                slot.set(&mut settings.custom, Some(format!("#1234{index:02x}")));
            }
            let p = ThemePalette::from_settings(&settings);
            for (index, slot) in ThemeColorSlot::ALL.into_iter().enumerate() {
                assert_eq!(slot.color(&p), rgb(0x123400 + index as u32).into());
            }
        }
    }

    #[test]
    fn dark_and_bright_accents_leave_controls_readable() {
        for appearance in MODES {
            for hex in ["#171a21", "#ffffff", "#ffff00", "#2222aa", "#008080"] {
                let mut settings = ThemeSettings {
                    preset: ThemePreset::Custom,
                    appearance,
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
                    (p.enabled, p.top),
                    (p.stopped, p.top),
                    (colors.button_primary_foreground, colors.button_primary),
                    (
                        colors.button_primary_foreground,
                        colors.button_primary_hover,
                    ),
                ] {
                    assert!(
                        contrast(fg, bg) >= 4.5,
                        "{appearance:?} {hex} {fg:?} on {bg:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn controls_inherit_the_same_palette() {
        let p = ThemePalette::from_settings(&ThemeSettings::default());
        let mut colors = ThemeColor::default();
        p.apply_colors(&mut colors);
        assert_eq!(colors.input, p.input_border);
        assert_ne!(colors.input, p.input);
        assert_eq!(colors.list_active, p.selected);
        assert_eq!(colors.button_hover, p.hover);
        assert_eq!(colors.popover, p.card);
        assert_eq!(colors.scrollbar_thumb_hover, p.secondary);
        assert_eq!(colors.ring, p.accent);
    }
}
