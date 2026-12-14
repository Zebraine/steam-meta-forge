use gpui_kit::{Keystroke, Modifiers};
use smf_core::{ShortcutSettings, normalize_shortcut};

use crate::{i18n::Strings, state::DetailTab};

macro_rules! actions {
    ($($action:ident => $field:ident, $name:ident, $description:ident;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ShortcutAction { $($action,)+ }

        impl ShortcutAction {
            pub const ALL: [Self; 14] = [$(Self::$action,)+];

            pub fn binding(self, settings: &ShortcutSettings) -> &str {
                match self { $(Self::$action => &settings.$field,)+ }
            }

            pub fn set(self, settings: &mut ShortcutSettings, binding: String) {
                match self { $(Self::$action => settings.$field = binding,)+ }
            }

            pub fn label(self, s: &Strings) -> &'static str {
                match self { $(Self::$action => s.$name,)+ }
            }

            pub fn description(self, s: &Strings) -> &'static str {
                match self { $(Self::$action => s.$description,)+ }
            }
        }
    }
}

actions! {
    FocusSearch => focus_search, search, focus_hint;
    Reload => reload, reload, reload_hint;
    SaveDraft => save_draft, save_draft, save_hint;
    OpenApply => open_apply, apply_changes, apply_hint;
    OpenBackups => open_backups, backups, backup_hint;
    OpenProfiles => open_profiles, manage_profiles, profile_hint;
    OpenSettings => open_settings, settings, settings_hint;
    PrevApp => prev_app, prev_app, previous_hint;
    NextApp => next_app, next_app, next_hint;
    TabOverview => tab_overview, overview, overview_hint;
    TabMetadata => tab_metadata, metadata, metadata_hint;
    TabLaunchMenu => tab_launch_menu, launch_menu, launch_hint;
    TabRawVdf => tab_raw_vdf, raw_vdf, raw_hint;
    TabPendingDiff => tab_pending_diff, pending_diff, diff_hint;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Main,
    Settings,
    OtherModal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapturedShortcut {
    Ignore,
    Cancel,
    Recorded(String),
    Unsupported,
}

// Capture and dispatch must agree even when a backend uses a key alias.
fn shortcut_key(stroke: &Keystroke) -> String {
    let key = stroke.key.trim().to_ascii_lowercase();
    match key.as_str() {
        "" if stroke.key == " " => "space".into(),
        "return" => "enter".into(),
        "esc" => "escape".into(),
        _ => key,
    }
}

fn shortcut_binding(m: Modifiers, key: &str) -> String {
    let mut binding = String::with_capacity(24);
    for (pressed, prefix) in [
        (m.control, "ctrl-"),
        (m.alt, "alt-"),
        (m.shift, "shift-"),
        (m.platform, "cmd-"),
    ] {
        if pressed {
            binding.push_str(prefix);
        }
    }
    binding.push_str(key);
    binding
}

pub fn capture_keystroke(stroke: &Keystroke) -> CapturedShortcut {
    let key = shortcut_key(stroke);
    let m = stroke.modifiers;
    match key.as_str() {
        "escape" if !m.modified() => CapturedShortcut::Cancel,
        // XKB can report lock keys with underscores.
        "" | "control" | "ctrl" | "shift" | "alt" | "option" | "platform" | "cmd" | "command"
        | "super" | "meta" | "fn" | "function" | "capslock" | "numlock" | "scrolllock"
        | "caps_lock" | "num_lock" | "scroll_lock" => CapturedShortcut::Ignore,
        _ if m.function => CapturedShortcut::Unsupported,
        _ => match normalize_shortcut(&shortcut_binding(m, &key)) {
            Ok(binding) => CapturedShortcut::Recorded(binding),
            Err(_) => CapturedShortcut::Unsupported,
        },
    }
}

impl ShortcutAction {
    pub fn tab(self) -> Option<DetailTab> {
        Some(match self {
            Self::TabOverview => DetailTab::Overview,
            Self::TabMetadata => DetailTab::Metadata,
            Self::TabLaunchMenu => DetailTab::LaunchMenu,
            Self::TabRawVdf => DetailTab::RawVdf,
            Self::TabPendingDiff => DetailTab::PendingDiff,
            _ => return None,
        })
    }

    pub fn neighbor(self, current: Option<usize>, len: usize) -> Option<usize> {
        let index = match (self, current) {
            (Self::PrevApp | Self::NextApp, None) => 0,
            (Self::PrevApp, Some(i)) => i.checked_sub(1)?,
            (Self::NextApp, Some(i)) => i.checked_add(1)?,
            _ => return None,
        };
        (index < len).then_some(index)
    }

    // Bindings are normalized once at load/save. GPUI's key_char may contain
    // composed text, so match the physical shortcut key and every modifier.
    pub fn matching(
        settings: &ShortcutSettings,
        stroke: &Keystroke,
        scope: Scope,
        editing: bool,
    ) -> Option<Self> {
        let m = stroke.modifiers;
        if scope == Scope::OtherModal || m.function {
            return None;
        }
        let key = shortcut_key(stroke);
        let plain = !m.control && !m.alt && !m.platform;
        // Ctrl+Shift+A opens Apply, while Ctrl+A belongs to the text editor.
        let editor_key = !m.alt
            && (m.control || m.platform)
            && match key.as_str() {
                "a" => !m.shift,
                "c" | "x" | "v" | "z" | "y" | "left" | "right" | "home" | "end" | "backspace"
                | "delete" => true,
                _ => false,
            };
        if editing && (plain || editor_key) {
            return None;
        }
        let binding = shortcut_binding(m, &key);
        Self::ALL.into_iter().find(|action| {
            (scope == Scope::Main || *action == Self::SaveDraft)
                && action.binding(settings) == binding
        })
    }
}

pub fn format_shortcut_display(input: &str) -> String {
    let Ok(normalized) = normalize_shortcut(input) else {
        return input.to_owned();
    };
    let mut key = normalized.as_str();
    let mut result = String::new();
    for (prefix, label) in [
        ("ctrl-", "Ctrl+"),
        ("alt-", "Alt+"),
        ("shift-", "Shift+"),
        ("cmd-", "Cmd+"),
    ] {
        if let Some(rest) = key.strip_prefix(prefix) {
            result.push_str(label);
            key = rest;
        }
    }
    match key {
        "pageup" => result.push_str("PageUp"),
        "pagedown" => result.push_str("PageDown"),
        _ => {
            // The core grammar only accepts nonempty ASCII keys.
            result.push_str(&key[..1].to_ascii_uppercase());
            result.push_str(&key[1..]);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{ShortcutAction::*, *};

    #[test]
    fn capture_cancels_only_on_plain_escape_and_ignores_modifier_and_lock_keys() {
        for key in ["escape", " Esc "] {
            let stroke = Keystroke {
                key: key.into(),
                ..Default::default()
            };
            assert_eq!(capture_keystroke(&stroke), CapturedShortcut::Cancel);
        }
        for key in [
            "",
            "control",
            "ctrl",
            "shift",
            "alt",
            "option",
            "platform",
            "cmd",
            "command",
            "super",
            "meta",
            "capslock",
            "numlock",
            "scrolllock",
            "Caps_Lock",
            "Num_Lock",
            "Scroll_Lock",
            "fn",
            "function",
        ] {
            let stroke = Keystroke {
                key: key.into(),
                ..Default::default()
            };
            assert_eq!(
                capture_keystroke(&stroke),
                CapturedShortcut::Ignore,
                "{key}"
            );
        }
    }

    #[test]
    fn captured_keys_and_aliases_match_the_saved_binding() {
        for (input, expected) in [
            ("ctrl-shift-a", "ctrl-shift-a"),
            ("F5", "f5"),
            ("alt-up", "alt-up"),
            ("cmd-k", "cmd-k"),
            ("ctrl-,", "ctrl-,"),
            ("ctrl--", "ctrl--"),
            ("space", "space"),
            (" ", "space"),
            ("enter", "enter"),
            (" Return ", "enter"),
            ("shift-esc", "shift-escape"),
            ("cmd-alt-ctrl-shift-escape", "ctrl-alt-shift-cmd-escape"),
        ] {
            let stroke = Keystroke::parse(input).unwrap();
            assert_eq!(
                capture_keystroke(&stroke),
                CapturedShortcut::Recorded(expected.into()),
                "{input}"
            );
            let mut settings = ShortcutSettings::default();
            Reload.set(&mut settings, expected.into());
            let matched = ShortcutAction::matching(&settings, &stroke, Scope::Main, false);
            assert_eq!(matched, Some(Reload), "{input}");
        }
    }

    #[test]
    fn capture_rejects_function_modified_and_unsupported_keys() {
        for input in ["fn-a", "fn-escape", "é", "f13"] {
            let stroke = Keystroke::parse(input).unwrap();
            assert_eq!(
                capture_keystroke(&stroke),
                CapturedShortcut::Unsupported,
                "{input}"
            );
        }
    }

    #[test]
    fn all_default_bindings_match_exactly() {
        let settings = ShortcutSettings::default();
        for (action, input) in ShortcutAction::ALL.into_iter().zip([
            "ctrl-f",
            "ctrl-r",
            "ctrl-s",
            "ctrl-shift-a",
            "ctrl-b",
            "ctrl-p",
            "ctrl-,",
            "alt-up",
            "alt-down",
            "ctrl-1",
            "ctrl-2",
            "ctrl-3",
            "ctrl-4",
            "ctrl-5",
        ]) {
            let mut stroke = Keystroke::parse(input).unwrap();
            let matched =
                |stroke: &Keystroke| ShortcutAction::matching(&settings, stroke, Scope::Main, true);
            assert_eq!(matched(&stroke), Some(action));
            stroke.modifiers.platform = true;
            assert_eq!(matched(&stroke), None);
        }
    }

    #[test]
    fn hot_reload_and_focus_guards() {
        let mut settings = ShortcutSettings::default();
        let check = |settings: &ShortcutSettings, key, scope, editing| {
            ShortcutAction::matching(settings, &Keystroke::parse(key).unwrap(), scope, editing)
        };
        assert_eq!(
            check(&settings, "ctrl-s", Scope::Settings, true),
            Some(SaveDraft)
        );
        assert_eq!(check(&settings, "ctrl-s", Scope::OtherModal, true), None);
        assert_eq!(check(&settings, "ctrl-p", Scope::Settings, false), None);
        for key in [
            "a", "shift-a", "ctrl-c", "ctrl-v", "ctrl-x", "ctrl-a", "ctrl-z", "cmd-z",
        ] {
            Reload.set(&mut settings, key.into());
            assert_eq!(check(&settings, key, Scope::Main, true), None);
            assert_eq!(check(&settings, key, Scope::Main, false), Some(Reload));
        }
        Reload.set(&mut settings, "Meta+Alt+R".into());
        let saved = settings.normalized().unwrap();
        assert_eq!(check(&saved, "ctrl-r", Scope::Main, false), None);
        assert_eq!(check(&saved, "alt-cmd-r", Scope::Main, true), Some(Reload));
    }

    #[test]
    fn display_preserves_literal_punctuation() {
        for (key, label) in [
            ("ctrl-shift-a", "Ctrl+Shift+A"),
            ("ctrl-,", "Ctrl+,"),
            ("ctrl--", "Ctrl+-"),
            ("Ctrl++", "Ctrl++"),
            ("alt-up", "Alt+Up"),
        ] {
            assert_eq!(format_shortcut_display(key), label);
        }
    }

    #[test]
    fn navigation_never_wraps_or_drops_the_current_draft_at_an_edge() {
        assert_eq!(PrevApp.neighbor(Some(0), 3), None);
        assert_eq!(NextApp.neighbor(Some(2), 3), None);
        assert_eq!(NextApp.neighbor(None, 0), None);
        assert_eq!(PrevApp.neighbor(None, 1), Some(0));
        assert_eq!(NextApp.neighbor(Some(0), 3), Some(1));
        assert_eq!(PrevApp.neighbor(Some(2), 3), Some(1));
    }
}
