use gpui_kit::{
    component::{
        Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    prelude::FluentBuilder,
    *,
};

use super::{LibraryBrowser, dot, icon};
use crate::{TITLE, format::version_label};

impl LibraryBrowser {
    pub(super) fn top_bar(&self, compact: bool, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let state = &self.state;
        let profiles = state.library.as_ref().map(|l| &l.profiles);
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
            .icon(IconName::CircleUser)
            .w(px(if compact { 146. } else { 182. }))
            .label(format!("Profile: {profile_name}"))
            .tooltip(profiles.map_or_else(
                || "No profile loaded".into(),
                |s| format!("{}  ·  {}", profile_name, s.active_profile_id),
            ))
            .disabled(state.loading || profile_items.is_empty());

        let install = state.installation();
        let installations = state
            .discovered_installations
            .iter()
            .map(|item| {
                (
                    format!("{:?}  ·  {}", item.kind, item.root.display()),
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
            .label(install.map_or_else(|| "Steam".into(), |item| format!("{:?}", item.kind)))
            .tooltip(install.map_or_else(
                || "Select a Steam installation".into(),
                |item| item.root.display().to_string(),
            ))
            .disabled(state.loading || installations.is_empty());
        let reload = Button::new("reload")
            .ghost()
            .small()
            .icon(IconName::RefreshCw)
            .label("Reload")
            .loading(state.loading)
            .disabled(state.loading)
            .tooltip("Rescan appinfo, libraries and Steam processes")
            .on_click(
                cx.listener(|this, _, _, cx| this.reload(this.state.installation().cloned(), cx)),
            );

        let (status, color) = if state.steam_pids.is_empty() {
            ("Steam Stopped".into(), p.stopped)
        } else {
            (
                format!("Steam Running ({})", state.steam_pids.len()),
                p.warning,
            )
        };
        let enabled = profiles
            .and_then(|s| s.summaries.iter().find(|p| p.active))
            .map_or(0, |s| s.enabled_app_count);
        let patch_color = if enabled > 0 { p.enabled } else { p.secondary };
        let unavailable = state.loading || profiles.is_none();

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
                    .icon(IconName::Settings)
                    .tooltip("Manage Profiles…")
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
                    .label("Backups")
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
                    .child(format!(
                        "Apply  ·  {enabled} {}",
                        if enabled == 1 { "patch" } else { "patches" }
                    )),
            )
    }
}
