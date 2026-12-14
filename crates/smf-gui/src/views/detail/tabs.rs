use gpui_kit::{
    component::{ActiveTheme, IconName, button::ButtonVariants, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppDetail, ArtworkPatch, ArtworkPlannedChange, ArtworkSlot, FieldChange};

use super::Notice;
use crate::{
    format::{
        artwork_change, artwork_targets, can_modify_artwork, date, diff_value, display,
        pending_count,
    },
    views::{LibraryBrowser, dot, icon},
};

impl LibraryBrowser {
    pub(super) fn card(&self, name: IconName, title: impl Into<SharedString>) -> Div {
        let p = self.palette;
        v_flex()
            .flex_shrink_0()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .child(
                h_flex()
                    .gap(px(8.))
                    .px(px(15.))
                    .h(px(39.))
                    .bg(p.panel)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(name, p.blue, 16.))
                    .child(title.into()),
            )
    }

    pub(super) fn field(&self, label: &str, text: Option<&str>) -> Div {
        let p = self.palette;
        h_flex()
            .items_start()
            .gap(px(12.))
            .py(px(5.))
            .text_size(px(13.))
            .child(
                div()
                    .w(px(128.))
                    .flex_shrink_0()
                    .text_color(p.secondary)
                    .child(label.to_owned()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(text.is_none(), |s| s.text_color(p.muted))
                    .child(display(text)),
            )
    }

    pub(super) fn overview(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let m = &detail.effective_metadata;
        let released = m.steam_release_date.or(m.original_release_date).map(date);
        let folder = detail
            .install_folder
            .as_ref()
            .map(|p| p.display().to_string());
        let fields = [
            (self.strings.name, m.name.as_deref()),
            (self.strings.sort_as, m.sort_as.as_deref()),
            (self.strings.developer, m.developer.as_deref()),
            (self.strings.publisher, m.publisher.as_deref()),
            (self.strings.os, m.oslist.as_deref()),
            (self.strings.controller, m.controller_support.as_deref()),
            (self.strings.release_state, m.release_state.as_deref()),
            (self.strings.release_date, released.as_deref()),
            (self.strings.install_dir, m.installdir.as_deref()),
            (self.strings.library_folder, folder.as_deref()),
        ];
        let metadata = self.card(IconName::Info, self.strings.details).child(
            v_flex().px(px(16.)).py(px(8.)).children(
                fields
                    .into_iter()
                    .map(|(label, value)| self.field(label, value)),
            ),
        );
        let languages = self
            .card(IconName::Globe, self.strings.localized_names)
            .child(
                v_flex()
                    .px(px(16.))
                    .py(px(8.))
                    .when(m.localized_names.is_empty(), |panel| {
                        panel.child(
                            div()
                                .text_size(px(13.))
                                .text_color(self.palette.secondary)
                                .py(px(6.))
                                .child(self.strings.no_names),
                        )
                    })
                    .children(
                        m.localized_names
                            .iter()
                            .map(|(language, value)| self.field(language, Some(value))),
                    ),
            );
        h_flex()
            .items_start()
            .gap(px(16.))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(16.))
                    .child(metadata)
                    .child(languages),
            )
            .child(self.assets(detail, cx).w(relative(0.40)).min_w(px(316.)))
    }

    pub(super) fn pending_diff(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let toolbar = h_flex()
            .gap(px(8.))
            .child(self.reset_button(detail, cx))
            .child(
                crate::views::forms::button("review", self.strings.review)
                    .primary()
                    .on_click(cx.listener(|view, _, window, cx| view.open_apply(window, cx))),
            );
        let body = v_flex()
            .gap(px(14.))
            .child(toolbar)
            .children(self.feedback());
        let active = detail.patch.as_ref().filter(|patch| patch.enabled);
        let no_account =
            detail.active_account.is_none() && active.is_some_and(|p| p.has_grid_artwork());
        let no_hash = active.is_some_and(|p| p.artwork.contains_key(&ArtworkSlot::Icon))
            && !can_modify_artwork(detail, ArtworkSlot::Icon);
        let warning = |text: &'static str| div().text_color(self.palette.warning).child(text);
        let body = body
            .when(no_account, |body| {
                body.child(warning(self.strings.no_account))
            })
            .when(no_hash, |body| {
                body.child(warning(self.strings.no_icon_hash))
            });
        if pending_count(detail) == 0 {
            if no_account || no_hash {
                return body;
            }
            return body.child(self.notice(
                self.strings.no_changes,
                self.strings.same_cache,
                Notice::Empty,
            ));
        }
        body.children(
            self.artwork_changes(
                &detail.pending_artwork_changes,
                detail
                    .active_account
                    .as_ref()
                    .map(|a| a.account_id.as_str()),
            ),
        )
        .children(
            detail
                .pending_changes
                .iter()
                .map(|item| self.change_card(item, cx)),
        )
    }

    pub(in crate::views) fn artwork_changes(
        &self,
        changes: &[ArtworkPlannedChange],
        account: Option<&str>,
    ) -> Option<Div> {
        if changes.is_empty() {
            return None;
        }
        let p = self.palette;
        let s = self.strings;
        let title = format!("{}  ·  {}", s.artwork, artwork_targets(changes, account, s));
        Some(
            self.card(IconName::GalleryVerticalEnd, title)
                .children(changes.iter().map(|change| {
                    let color = match change.patch {
                        ArtworkPatch::Set { .. } => p.blue,
                        ArtworkPatch::Clear => p.warning,
                    };
                    h_flex()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(9.))
                        .border_t_1()
                        .border_color(p.border)
                        .text_size(px(13.))
                        .child(dot(color))
                        .child(format!(
                            "{} {} · {}",
                            s.app_id,
                            change.appid,
                            s.slot(change.slot)
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(color)
                                .child(artwork_change(change, s)),
                        )
                })),
        )
    }

    pub(in crate::views) fn change_card(&self, item: &FieldChange, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let change = |prefix: &str, text: String, color: Hsla| {
            h_flex()
                .items_start()
                .gap(px(10.))
                .px(px(14.))
                .py(px(8.))
                .bg(color.opacity(0.09))
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(13.))
                .child(div().text_color(color).child(prefix.to_owned()))
                .child(div().flex_1().min_w_0().child(text))
        };
        let path = if item.path.is_empty() {
            self.strings.root.into()
        } else {
            item.path.join(" / ")
        };
        self.card(IconName::Replace, path)
            .child(change(
                "-",
                diff_value(item.before.as_ref(), self.strings),
                p.error,
            ))
            .child(change(
                "+",
                diff_value(item.after.as_ref(), self.strings),
                p.enabled,
            ))
    }
}
