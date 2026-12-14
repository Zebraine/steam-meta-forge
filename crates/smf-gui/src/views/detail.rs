mod launch;
mod metadata;
mod raw;
mod tabs;

use gpui_kit::{
    component::{IconName, Sizable, h_flex, scroll::ScrollableElement, spinner::Spinner, v_flex},
    prelude::FluentBuilder,
    *,
};
use smf_core::AppDetail;

use super::{LibraryBrowser, dot, icon};
use crate::{
    format::{appinfo_filename, install_status},
    state::{DetailTab, Loading},
};

enum Notice {
    Loading,
    Empty,
    Error,
}

impl LibraryBrowser {
    pub(super) fn detail(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let state = &self.state;
        let pane = v_flex().flex_1().min_w_0().bg(p.content).overflow_hidden();
        if let Some(loading) = state.loading {
            let message = match loading {
                Loading::Scan => self.strings.scanning,
                Loading::SwitchProfile => self.strings.switching,
            };
            return pane.child(self.notice(message, self.strings.reading, Notice::Loading));
        }

        let pane = if state.library.is_some()
            && let Some(error) = &state.error_message
        {
            pane.child(
                h_flex()
                    .bg(p.error.opacity(0.14))
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(7.))
                    .child(icon(IconName::CircleAlert, p.error, 16.))
                    .child(format!(
                        "{} {}",
                        self.strings.previous_library,
                        self.strings.error(error)
                    )),
            )
        } else {
            pane
        };

        let Some(detail) = &state.selected_detail else {
            let message = if let Some(error) = &state.detail_error {
                self.notice(self.strings.cannot_open, error, Notice::Error)
            } else if let Some(id) = state.selected_appid {
                self.notice(
                    self.strings.loading_app,
                    &format!("{} {id}", self.strings.app_id),
                    Notice::Loading,
                )
            } else if state.library.is_none() {
                let cause = state
                    .error_message
                    .as_ref()
                    .map(|error| self.strings.error(error))
                    .unwrap_or_else(|| self.strings.no_steam.into());
                let guidance = format!("{cause}\n{}", self.strings.no_library_hint);
                self.notice(self.strings.no_library, &guidance, Notice::Error)
            } else if state
                .library
                .as_ref()
                .is_some_and(|l| l.catalog.entries().is_empty())
            {
                self.notice(
                    self.strings.empty_library,
                    self.strings.empty_hint,
                    Notice::Empty,
                )
            } else if state.filtered_entries().len() == 0 {
                self.notice(
                    self.strings.no_match,
                    self.strings.filter_hint,
                    Notice::Empty,
                )
            } else {
                self.notice(
                    self.strings.choose_app,
                    self.strings.choose_hint,
                    Notice::Empty,
                )
            };
            return pane.child(message);
        };

        let scroll = |body: Div| {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("detail-content")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.detail_scroll)
                        .child(div().p(px(20.)).child(body)),
                )
                .vertical_scrollbar(&self.detail_scroll)
        };
        let content = match state.active_tab {
            DetailTab::Overview => scroll(self.overview(detail)),
            DetailTab::Metadata => scroll(self.metadata(detail, cx)),
            DetailTab::LaunchMenu => scroll(self.launch_menu(detail, cx)),
            DetailTab::RawVdf => self.raw_vdf(cx),
            DetailTab::PendingDiff => scroll(self.pending_diff(detail, cx)),
        };
        pane.child(self.hero(detail))
            .child(self.status(detail))
            .child(self.tabs(detail, cx))
            .child(content)
    }

    fn notice(&self, title: &str, message: &str, kind: Notice) -> Div {
        let p = self.palette;
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .p(px(32.))
            .child(match kind {
                Notice::Loading => Spinner::new().with_size(px(30.)).into_any_element(),
                Notice::Empty => icon(IconName::Inbox, p.blue, 36.).into_any_element(),
                Notice::Error => icon(IconName::CircleAlert, p.warning, 36.).into_any_element(),
            })
            .child(
                div()
                    .text_size(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .child(
                div()
                    .text_center()
                    .max_w(px(480.))
                    .text_color(p.secondary)
                    .child(message.to_owned()),
            )
    }

    fn hero(&self, detail: &AppDetail) -> Div {
        let p = self.palette;
        let art = &detail.artwork;
        let compact = self.state.active_tab != DetailTab::Overview;
        let title = detail
            .effective_metadata
            .name
            .clone()
            .unwrap_or_else(|| format!("{} {}", self.strings.app, detail.appid));
        let heading = move || {
            div()
                .text_color(Hsla::white())
                .font_weight(FontWeight::BOLD)
                .text_size(px(if compact { 24. } else { 34. }))
                .line_height(px(if compact { 30. } else { 42. }))
                .line_clamp(if compact { 1 } else { 2 })
                .child(title.clone())
                .into_any_element()
        };

        let brand = if let Some(logo) = &art.logo {
            img(logo.as_path())
                .image_cache(&self.artwork_cache)
                .h(px(if compact { 48. } else { 84. }))
                .max_w(relative(0.6))
                .object_fit(ObjectFit::Contain)
                .with_fallback(heading)
                .into_any_element()
        } else {
            heading()
        };

        let backdrop = art.hero.as_deref().or(art.header.as_deref());
        div()
            .relative()
            .flex_shrink_0()
            .h(px(if compact { 84. } else { 204. }))
            .overflow_hidden()
            .bg(linear_gradient(
                115.,
                linear_color_stop(p.hero, 0.),
                linear_color_stop(p.sidebar, 1.),
            ))
            .when_some(backdrop, |panel, path| {
                panel.child(
                    img(path)
                        .image_cache(&self.artwork_cache)
                        .absolute()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
            })
            // Artwork and title logos need a dark backdrop even in a light interface.
            .child(div().absolute().size_full().bg(linear_gradient(
                180.,
                linear_color_stop(Hsla::black().opacity(0.15), 0.),
                linear_color_stop(Hsla::black().opacity(0.90), 0.86),
            )))
            .child(
                v_flex()
                    .absolute()
                    .size_full()
                    .items_start()
                    .justify_end()
                    .px(px(26.))
                    .pb(px(18.))
                    .child(brand),
            )
    }

    fn status(&self, detail: &AppDetail) -> Div {
        let p = self.palette;
        let (patch, color) = match &detail.patch {
            Some(patch) if patch.enabled => (self.strings.enabled, p.enabled),
            Some(_) => (self.strings.disabled, p.warning),
            None => (self.strings.none, p.secondary),
        };
        let install = if detail.installed {
            p.installed
        } else {
            p.muted
        };
        let kind = detail
            .effective_metadata
            .app_type
            .as_deref()
            .unwrap_or(self.strings.unknown);
        h_flex()
            .h(px(43.))
            .flex_shrink_0()
            .bg(p.top)
            .gap(px(15.))
            .px(px(22.))
            .text_size(px(12.))
            .text_color(p.secondary)
            .whitespace_nowrap()
            .child(
                div()
                    .text_color(p.text)
                    .child(format!("{} {}", self.strings.app_id, detail.appid)),
            )
            .child(
                div()
                    .rounded(px(3.))
                    .px(px(7.))
                    .py(px(2.))
                    .bg(p.blue.opacity(0.11))
                    .text_color(p.blue)
                    .max_w(px(96.))
                    .truncate()
                    .child(kind.to_owned()),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(dot(install))
                    .child(install_status(detail, self.strings)),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .text_color(color)
                    .child(dot(color))
                    .child(format!("{} · {patch}", self.strings.patch)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(appinfo_filename(detail.shard)),
            )
    }

    fn tabs(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let p = self.palette;
        h_flex()
            .flex_shrink_0()
            .h(px(45.))
            .px(px(20.))
            .gap(px(18.))
            .border_b_1()
            .border_color(p.border)
            .bg(p.card)
            .children(DetailTab::ALL.into_iter().enumerate().map(|(index, tab)| {
                let label = match tab {
                    DetailTab::Overview => self.strings.overview.into(),
                    DetailTab::Metadata => self.strings.metadata.into(),
                    DetailTab::LaunchMenu => format!(
                        "{} ({})",
                        self.strings.launch_menu,
                        crate::editor::editable_metadata(detail)
                            .launch_entries
                            .len()
                    ),
                    DetailTab::RawVdf => self.strings.raw_vdf.into(),
                    DetailTab::PendingDiff => {
                        format!(
                            "{} ({})",
                            self.strings.pending_diff,
                            detail.pending_changes.len()
                        )
                    }
                };
                let selected = self.state.active_tab == tab;
                h_flex()
                    .id(("tab", index))
                    .h_full()
                    .px(px(3.))
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .border_b_2()
                    .border_color(if selected { p.accent } else { p.card })
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if selected { p.blue } else { p.secondary })
                    .hover(move |s| s.text_color(p.text))
                    .child(label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.show_tab(tab, cx);
                    }))
            }))
    }
}
