use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::CoreError;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiLanguage {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
}

impl UiLanguage {
    pub fn code(&self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::En => "English",
            Self::ZhCn => "简体中文",
        }
    }

    pub fn default_steam_languages(&self) -> Vec<String> {
        match self {
            Self::En => vec!["english".into()],
            Self::ZhCn => vec!["schinese".into(), "english".into()],
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeAppearance {
    #[default]
    Dark,
    Light,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    #[default]
    #[serde(alias = "steam-midnight", alias = "steam-slate")]
    Steam,
    Ayu,
    Gruvbox,
    Nord,
    Solarized,
    TokyoNight,
    Dracula,
    Catppuccin,
    One,
    Everforest,
    RosePine,
    Kanagawa,
    Custom,
}

impl ThemePreset {
    pub const ALL: [Self; 13] = [
        Self::Steam,
        Self::Ayu,
        Self::Gruvbox,
        Self::Nord,
        Self::Solarized,
        Self::TokyoNight,
        Self::Dracula,
        Self::Catppuccin,
        Self::One,
        Self::Everforest,
        Self::RosePine,
        Self::Kanagawa,
        Self::Custom,
    ];
    pub const BUILT_IN: [Self; 12] = *Self::ALL.first_chunk().unwrap();
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomThemeColors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn parse_hex_rgb(input: &str) -> Result<u32, CoreError> {
    input
        .trim()
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .ok_or_else(|| CoreError::InvalidSetting(format!("expected #RRGGBB, got {input:?}")))
}

pub fn normalize_hex_rgb(input: &str) -> Result<String, CoreError> {
    Ok(format!("#{:06x}", parse_hex_rgb(input)?))
}

impl CustomThemeColors {
    pub fn validate(&self) -> Result<(), CoreError> {
        for (field, color) in [
            ("top", &self.top),
            ("sidebar", &self.sidebar),
            ("content", &self.content),
            ("card", &self.card),
            ("accent", &self.accent),
            ("text", &self.text),
            ("secondary", &self.secondary),
            ("border", &self.border),
            ("success", &self.success),
            ("warning", &self.warning),
            ("error", &self.error),
        ] {
            if let Some(input) = color {
                parse_hex_rgb(input).map_err(|_| {
                    CoreError::InvalidSetting(format!(
                        "theme.custom.{field} must be #RRGGBB, got {input:?}"
                    ))
                })?;
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ThemeSettings {
    pub preset: ThemePreset,
    pub appearance: ThemeAppearance,
    pub custom: CustomThemeColors,
}

impl ThemeSettings {
    pub fn validate(&self) -> Result<(), CoreError> {
        self.custom.validate()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ShortcutSettings {
    pub focus_search: String,
    pub reload: String,
    pub save_draft: String,
    pub open_apply: String,
    pub open_backups: String,
    pub open_profiles: String,
    pub open_settings: String,
    pub prev_app: String,
    pub next_app: String,
    pub tab_overview: String,
    pub tab_metadata: String,
    pub tab_launch_menu: String,
    pub tab_raw_vdf: String,
    pub tab_pending_diff: String,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            focus_search: "ctrl-f".into(),
            reload: "ctrl-r".into(),
            save_draft: "ctrl-s".into(),
            open_apply: "ctrl-shift-a".into(),
            open_backups: "ctrl-b".into(),
            open_profiles: "ctrl-p".into(),
            open_settings: "ctrl-,".into(),
            prev_app: "alt-up".into(),
            next_app: "alt-down".into(),
            tab_overview: "ctrl-1".into(),
            tab_metadata: "ctrl-2".into(),
            tab_launch_menu: "ctrl-3".into(),
            tab_raw_vdf: "ctrl-4".into(),
            tab_pending_diff: "ctrl-5".into(),
        }
    }
}

fn valid_shortcut_key(key: &str) -> bool {
    match key.as_bytes() {
        [byte] => byte.is_ascii_alphanumeric() || b",./-+=[];'`\\".contains(byte),
        [b'f', b'1'..=b'9'] | [b'f', b'1', b'0'..=b'2'] => true,
        _ => matches!(
            key,
            "up" | "down"
                | "left"
                | "right"
                | "enter"
                | "tab"
                | "escape"
                | "backspace"
                | "delete"
                | "space"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
        ),
    }
}

pub fn normalize_shortcut(input: &str) -> Result<String, CoreError> {
    normalize_binding("shortcut", input)
}

fn normalize_binding(action: &str, input: &str) -> Result<String, CoreError> {
    let invalid = |reason: &str| CoreError::InvalidSetting(format!("{action} {input:?}: {reason}"));
    let mut modifiers = [
        ("ctrl", false),
        ("alt", false),
        ("shift", false),
        ("cmd", false),
    ];
    let lowercase = input.trim().to_ascii_lowercase();
    let mut key = lowercase.as_str();
    // Consume modifiers from the left so a final '-' or '+' remains a literal key.
    while key.len() > 1
        && let Some((part, rest)) = key.split_once(['-', '+'])
    {
        let modifier = match part.trim() {
            "super" | "meta" => "cmd",
            name => name,
        };
        let Some((_, present)) = modifiers.iter_mut().find(|(name, _)| *name == modifier) else {
            return Err(invalid("unknown or empty modifier"));
        };
        if *present {
            return Err(invalid("duplicate modifier"));
        }
        *present = true;
        key = rest.trim_start();
    }
    if !valid_shortcut_key(key) {
        return Err(invalid("missing or invalid key"));
    }

    let mut normalized = String::new();
    for (name, present) in modifiers {
        if present {
            normalized.push_str(name);
            normalized.push('-');
        }
    }
    normalized.push_str(key);
    Ok(normalized)
}

impl ShortcutSettings {
    pub fn validate(&self) -> Result<(), CoreError> {
        self.normalized().map(|_| ())
    }

    pub fn normalized(&self) -> Result<Self, CoreError> {
        let mut bindings = HashMap::new();
        let mut bind = |action: &'static str, input: &str| {
            let key = normalize_binding(action, input)?;
            if let Some(other) = bindings.insert(key.clone(), action) {
                return Err(CoreError::InvalidSetting(format!(
                    "shortcut conflict: {other} and {action} both use {key}"
                )));
            }
            Ok(key)
        };
        Ok(Self {
            focus_search: bind("focus_search", &self.focus_search)?,
            reload: bind("reload", &self.reload)?,
            save_draft: bind("save_draft", &self.save_draft)?,
            open_apply: bind("open_apply", &self.open_apply)?,
            open_backups: bind("open_backups", &self.open_backups)?,
            open_profiles: bind("open_profiles", &self.open_profiles)?,
            open_settings: bind("open_settings", &self.open_settings)?,
            prev_app: bind("prev_app", &self.prev_app)?,
            next_app: bind("next_app", &self.next_app)?,
            tab_overview: bind("tab_overview", &self.tab_overview)?,
            tab_metadata: bind("tab_metadata", &self.tab_metadata)?,
            tab_launch_menu: bind("tab_launch_menu", &self.tab_launch_menu)?,
            tab_raw_vdf: bind("tab_raw_vdf", &self.tab_raw_vdf)?,
            tab_pending_diff: bind("tab_pending_diff", &self.tab_pending_diff)?,
        })
    }
}
