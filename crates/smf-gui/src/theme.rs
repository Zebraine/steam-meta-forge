use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeColor, ThemeMode},
    px, rgb,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeId {
    Steam,
}

#[derive(Clone, Copy)]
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

impl ThemeId {
    pub fn palette(self) -> ThemePalette {
        match self {
            Self::Steam => ThemePalette::steam_default(),
        }
    }
}

impl ThemePalette {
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
        colors.primary_foreground = self.top;
        colors.primary_hover = self.blue;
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
        colors.button_primary_hover = self.blue;
        colors.button_primary_active = self.selected;
        colors.button_primary_foreground = self.top;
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
        let p = ThemeId::Steam.palette();
        assert_eq!(p.sidebar, rgb(0x1b2838).into());
        assert_eq!(p.selected, rgb(0x2f4b6e).into());
        assert!(p.top.l < p.content.l && p.content.l < p.panel.l);
        assert!(p.text.l > p.secondary.l && p.secondary.l > p.muted.l);
        assert_ne!(p.enabled, p.installed);
        assert_ne!(p.warning, p.error);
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
