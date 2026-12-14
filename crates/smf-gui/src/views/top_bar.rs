use gpui_kit::{
    component::{
        Disableable, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        notification::Notification,
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::{CoreError, ProfileStore, ThemeAppearance, ThemeSettings};

use super::{LibraryBrowser, dot, icon};
use crate::{TITLE, format::version_label, shortcuts::ShortcutAction, theme::ThemePalette};

fn toggle_appearance(store: &ProfileStore, theme: &mut ThemeSettings) -> Result<(), CoreError> {
    let next = match theme.appearance {
        ThemeAppearance::Dark => ThemeAppearance::Light,
        ThemeAppearance::Light => ThemeAppearance::Dark,
    };
    // The profile or other preferences may have changed on disk since startup.
    store.update_state(|state| {
        state.theme.appearance = next;
        Ok(())
    })?;
    theme.appearance = next;
    Ok(())
}

impl LibraryBrowser {
    fn switch_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            return;
        }
        match self
            .options
            .profile_store()
            .and_then(|store| toggle_appearance(&store, &mut self.config.theme))
        {
            Ok(()) => self.preview_theme(ThemePalette::from_settings(&self.config.theme), cx),
            Err(error) => window.push_notification(
                Notification::error(format!(
                    "{} {}",
                    self.strings.save_failed,
                    self.strings.error(&error)
                )),
                cx,
            ),
        }
    }

    pub(super) fn top_bar(&self, compact: bool, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let state = &self.state;
        let library = state.library.as_ref();
        let profiles = library.map(|l| &l.profiles);
        let profile_name = profiles.map_or("—", |s| s.patches.name.as_str());
        let profile_items = profiles
            .into_iter()
            .flat_map(|s| &s.summaries)
            .map(|s| {
                let label = if s.name == s.id {
                    s.name.clone()
                } else {
                    format!("{}  ·  {}", s.name, s.id)
                };
                (label, s.id.clone(), s.active)
            })
            .collect::<Vec<_>>();
        let profile = Button::new("profiles")
            .ghost()
            .small()
            .icon(IconName::Frame)
            .w(px(if compact { 146. } else { 182. }))
            .label(format!("{} · {profile_name}", self.strings.profile))
            .tooltip(profiles.map_or_else(
                || self.strings.no_profile.into(),
                |s| format!("{}  ·  {}", profile_name, s.active_profile_id),
            ))
            .disabled(state.loading.is_some() || profile_items.is_empty());

        let install = state.installation();
        let installations = state
            .discovered_installations
            .iter()
            .map(|item| {
                (
                    format!(
                        "{}  ·  {}",
                        self.strings.installation(item.kind),
                        item.root.display()
                    ),
                    item.clone(),
                    Some(item) == install,
                )
            })
            .collect::<Vec<_>>();
        let client = Button::new("installations")
            .ghost()
            .small()
            .icon(IconName::HardDrive)
            .w(px(if compact { 114. } else { 135. }))
            .label(install.map_or_else(
                || "Steam".into(),
                |item| self.strings.installation(item.kind).to_owned(),
            ))
            .tooltip(install.map_or_else(
                || self.strings.select_install.into(),
                |item| item.root.display().to_string(),
            ))
            .disabled(state.loading.is_some() || installations.is_empty());
        let reload = Button::new("reload")
            .ghost()
            .small()
            .icon(IconName::RefreshCw)
            .label(self.strings.reload)
            .loading(state.loading.is_some())
            .disabled(state.loading.is_some())
            .tooltip(self.shortcut_tip(ShortcutAction::Reload))
            .on_click(
                cx.listener(|this, _, _, cx| this.reload(this.state.installation().cloned(), cx)),
            );

        let (status, color) = if state.steam_pids.is_empty() {
            (self.strings.stopped.into(), p.stopped)
        } else {
            (
                format!("{} ({})", self.strings.running, state.steam_pids.len()),
                p.warning,
            )
        };
        let pending = library.map_or(0, |l| l.pending_apply.pending_count());
        let patch_color = if pending > 0 { p.enabled } else { p.secondary };
        let tip = self.strings.apply_tooltip(
            self.shortcut_tip(ShortcutAction::OpenApply),
            library.map_or(0, |l| l.pending_apply.unchanged_count()),
            library.map_or(0, |l| l.pending_apply.skipped_count()),
        );
        let unavailable = state.loading.is_some() || profiles.is_none();
        let (mode_icon, mode_tip) = match p.appearance {
            ThemeAppearance::Dark => (IconName::Sun, self.strings.switch_to_light),
            ThemeAppearance::Light => (IconName::Moon, self.strings.switch_to_dark),
        };

        h_flex()
            .h(px(44.))
            .flex_shrink_0()
            .px(px(16.))
            .gap(px(8.))
            .bg(p.top)
            .border_b_1()
            .border_color(p.border)
            .whitespace_nowrap()
            .child(icon(IconName::GalleryVerticalEnd, p.blue, 20.))
            .when(!compact, |bar| {
                bar.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(16.))
                        .child(TITLE),
                )
                .child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(3.))
                        .text_size(px(11.))
                        .bg(p.accent.opacity(0.16))
                        .text_color(p.blue)
                        .child(state.appinfo_version().map_or("v40–v42", version_label)),
                )
            })
            .child(div().flex_1())
            .child(Self::menu(profile, profile_items, Self::switch_profile, cx))
            .child(
                Button::new("manage-profiles")
                    .small()
                    .ghost()
                    .icon(IconName::CircleUser)
                    .tooltip(self.shortcut_tip(ShortcutAction::OpenProfiles))
                    .disabled(unavailable)
                    .on_click(cx.listener(|view, _, window, cx| view.open_profiles(window, cx))),
            )
            .child(Self::menu(
                client,
                installations,
                |view, item, cx| view.reload(Some(item), cx),
                cx,
            ))
            .child(reload)
            .child(
                Button::new("backups")
                    .small()
                    .ghost()
                    .icon(IconName::Folder)
                    .label(self.strings.backups)
                    .tooltip(self.shortcut_tip(ShortcutAction::OpenBackups))
                    .disabled(unavailable)
                    .on_click(cx.listener(|view, _, window, cx| view.open_backups(window, cx))),
            )
            .child(div().w(px(1.)).h(px(20.)).bg(p.border))
            .child(
                h_flex()
                    .px(px(7.))
                    .gap(px(7.))
                    .text_size(px(12.))
                    .text_color(color)
                    .child(dot(color))
                    .child(status),
            )
            .child(
                h_flex()
                    .id("apply-changes")
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .when(!unavailable, |s| {
                        s.cursor_pointer().hover(move |s| s.bg(p.selected))
                    })
                    .on_click(cx.listener(|view, _, window, cx| view.open_apply(window, cx)))
                    .gap(px(6.))
                    .rounded(px(4.))
                    .px(px(9.))
                    .h(px(25.))
                    .text_size(px(12.))
                    .bg(patch_color.opacity(0.1))
                    .text_color(patch_color)
                    .child(icon(IconName::Replace, patch_color, 14.))
                    .child(self.strings.apply_label(pending)),
            )
            .child(
                Button::new("toggle-appearance")
                    .small()
                    .ghost()
                    .icon(mode_icon)
                    .tooltip(mode_tip)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.switch_appearance(window, cx)),
                    ),
            )
            .child(
                Button::new("settings")
                    .small()
                    .icon(IconName::Settings)
                    .label(self.strings.settings)
                    .tooltip(self.shortcut_tip(ShortcutAction::OpenSettings))
                    .on_click(cx.listener(|view, _, window, cx| view.open_settings(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::toggle_appearance;
    use smf_core::{ProfileStore, ThemeAppearance, ThemePreset, ThemeSettings};

    #[test]
    fn quick_toggle_persists_only_appearance_and_preserves_the_active_profile() {
        let temp = tempfile::tempdir().unwrap();
        let store = ProfileStore::open(temp.path()).unwrap();
        let mut config = store.ensure_initialized().unwrap();
        config.theme.preset = ThemePreset::Catppuccin;
        config.theme.custom.card = Some("#abcdef".into());
        store.save_state(&config).unwrap();
        store.create_profile("other", None).unwrap();
        store.set_active_profile("other").unwrap();
        let mut expected = store.load_state().unwrap();
        for appearance in [ThemeAppearance::Light, ThemeAppearance::Dark] {
            toggle_appearance(&store, &mut config.theme).unwrap();
            expected.theme.appearance = appearance;
            assert_eq!(config.theme, expected.theme);
            assert_eq!(
                ProfileStore::open(temp.path())
                    .unwrap()
                    .load_state()
                    .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn failed_quick_toggle_preserves_the_visible_mode_and_invalid_file() {
        let temp = tempfile::tempdir().unwrap();
        let store = ProfileStore::open(temp.path()).unwrap();
        let path = temp.path().join("state.json");
        std::fs::write(&path, "invalid").unwrap();
        let mut theme = ThemeSettings::default();
        assert!(toggle_appearance(&store, &mut theme).is_err());
        assert_eq!(theme.appearance, ThemeAppearance::Dark);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "invalid");
    }
}
