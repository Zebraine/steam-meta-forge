use gpui_kit::{
    component::{ActiveTheme, IconName, button::ButtonVariants, h_flex, tooltip::Tooltip, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppArtwork, AppDetail, FieldChange};

use super::Notice;
use crate::{
    format::{date, diff_value, display},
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

    pub(super) fn overview(&self, detail: &AppDetail) -> Div {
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
            .child(
                self.assets(&detail.artwork)
                    .w(relative(0.36))
                    .min_w(px(218.)),
            )
    }

    fn assets(&self, art: &AppArtwork) -> Div {
        let p = self.palette;
        let assets = [
            (self.strings.icon, &art.icon),
            (self.strings.header, &art.header),
            (self.strings.hero, &art.hero),
            (self.strings.logo, &art.logo),
            (self.strings.capsule, &art.capsule),
        ];
        let ready = assets.iter().filter(|(_, path)| path.is_some()).count();
        self.card(
            IconName::GalleryVerticalEnd,
            format!("{}  ·  {ready}/5", self.strings.artwork),
        )
        .child(
            v_flex()
                .px(px(12.))
                .py(px(5.))
                .children(
                    assets
                        .into_iter()
                        .enumerate()
                        .map(|(index, (label, path))| {
                            let color = if path.is_some() { p.installed } else { p.muted };
                            let thumb = h_flex()
                                .w(px(65.))
                                .h(px(36.))
                                .flex_shrink_0()
                                .justify_center()
                                .rounded(px(3.))
                                .overflow_hidden()
                                .bg(p.input)
                                .when_some(path.as_deref(), |thumb, path| {
                                    thumb.child(
                                        img(path)
                                            .image_cache(&self.artwork_cache)
                                            .size_full()
                                            .object_fit(ObjectFit::Contain)
                                            .with_fallback(move || {
                                                icon(IconName::CircleAlert, p.warning, 16.)
                                                    .into_any_element()
                                            }),
                                    )
                                })
                                .when(path.is_none(), |thumb| {
                                    thumb.child(icon(IconName::Frame, p.muted, 16.))
                                });
                            h_flex()
                                .id(("asset", index))
                                .h(px(54.))
                                .gap(px(9.))
                                .text_size(px(13.))
                                .when_some(path.as_deref(), |row, path| {
                                    let full_path = path.display().to_string();
                                    row.tooltip(move |window, cx| {
                                        Tooltip::new(full_path.clone()).build(window, cx)
                                    })
                                })
                                .child(thumb)
                                .child(div().flex_1().child(label))
                                .child(
                                    h_flex()
                                        .gap(px(5.))
                                        .text_color(p.secondary)
                                        .text_size(px(11.))
                                        .child(dot(color))
                                        .child(if path.is_some() {
                                            self.strings.ready
                                        } else {
                                            self.strings.missing
                                        }),
                                )
                        }),
                ),
        )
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
        if detail.pending_changes.is_empty() {
            return body.child(self.notice(
                self.strings.no_changes,
                self.strings.same_cache,
                Notice::Empty,
            ));
        }
        body.children(
            detail
                .pending_changes
                .iter()
                .map(|item| self.change_card(item, cx)),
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
