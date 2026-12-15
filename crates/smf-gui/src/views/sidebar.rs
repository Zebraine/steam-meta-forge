use std::ops::Range;

use gpui_kit::{
    component::{
        IconName, Sizable, button::Button, h_flex, input::Input, scroll::ScrollableElement,
        tooltip::Tooltip, v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppCatalogEntry, PatchState};

use super::{LibraryBrowser, dot, icon};
use crate::{format::sorts, state::GuiState};

impl LibraryBrowser {
    pub(super) fn sidebar(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let state = &self.state;
        let filter = &state.filter;
        let count = state.filtered_entries().len();
        let total = state.visible_total_count();
        let search = Input::new(&self.search)
            .cleanable(true)
            .aria_label(self.strings.search)
            .prefix(icon(IconName::Search, p.secondary, 16.))
            .h(px(33.))
            .bg(p.input);

        let toggle = |label: &'static str, name, selected, apply: fn(&mut GuiState)| {
            h_flex()
                .id(label)
                .flex_1()
                .justify_center()
                .h(px(28.))
                .gap(px(6.))
                .cursor_pointer()
                .rounded(px(4.))
                .border_1()
                .border_color(if selected {
                    p.accent.opacity(0.5)
                } else {
                    p.input_border.opacity(0.75)
                })
                .text_size(px(13.))
                .bg(if selected { p.selected } else { p.panel })
                .text_color(if selected { p.blue } else { p.secondary })
                .hover(move |style| style.bg(p.hover).text_color(p.text))
                .on_click(cx.listener(move |this, _, _, cx| this.filter(apply, cx)))
                .child(icon(name, if selected { p.blue } else { p.secondary }, 14.))
                .child(label)
        };
        let (label, eye, hint) = if state.show_hidden() {
            (
                self.strings.showing_hidden,
                IconName::Eye,
                self.strings.hide_hidden_hint,
            )
        } else {
            (
                self.strings.show_hidden,
                IconName::EyeOff,
                self.strings.show_hidden_hint,
            )
        };
        let show_hidden = toggle(
            label,
            eye,
            state.show_hidden(),
            GuiState::toggle_show_hidden,
        )
        .child(format!("({})", state.hidden_count()))
        .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx));
        let mut types = vec![(self.strings.all.to_owned(), None, filter.app_type.is_none())];
        types.extend(state.distinct_app_types().iter().map(|t| {
            (
                t.clone(),
                Some(t.clone()),
                filter.app_type.as_ref() == Some(t),
            )
        }));
        let type_button = Button::new("type")
            .small()
            .w(px(137.))
            .icon(IconName::Frame)
            .label(
                filter
                    .app_type
                    .clone()
                    .unwrap_or_else(|| self.strings.all.into()),
            );
        let sorts = sorts(self.strings)
            .map(|(sort, label)| (label.to_owned(), sort, sort == filter.sort_by));
        let sort_label = sorts
            .iter()
            .find(|(_, _, selected)| *selected)
            .unwrap()
            .0
            .clone();
        let sort_button = Button::new("sort")
            .small()
            .w(px(137.))
            .icon(IconName::SortAscending)
            .label(sort_label);

        v_flex()
            .w(px(312.))
            .flex_shrink_0()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            .child(
                v_flex()
                    .flex_shrink_0()
                    .bg(p.search)
                    .p(px(14.))
                    .gap(px(9.))
                    .child(search)
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(toggle(
                                self.strings.installed,
                                IconName::HardDrive,
                                filter.installed_only,
                                GuiState::toggle_installed_only,
                            ))
                            .child(toggle(
                                self.strings.modified,
                                IconName::Replace,
                                filter.modified_only,
                                GuiState::toggle_modified_only,
                            )),
                    )
                    .child(h_flex().child(show_hidden))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(Self::menu(
                                type_button,
                                types,
                                |view, value, cx| {
                                    view.filter(|state| state.set_app_type(value), cx)
                                },
                                cx,
                            ))
                            .child(Self::menu(
                                sort_button,
                                sorts.into(),
                                |view, value, cx| view.filter(|state| state.set_sort(value), cx),
                                cx,
                            )),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_between()
                    .h(px(36.))
                    .px(px(15.))
                    .text_color(p.secondary)
                    .text_size(px(12.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.strings.library),
                    )
                    .child(format!("{count} / {}", self.strings.app_count(total))),
            )
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        uniform_list(
                            self.strings.apps,
                            count,
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                this.state
                                    .filtered_range(range)
                                    .map(|entry| this.app_row(entry, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .size_full()
                        .track_scroll(&self.list_scroll),
                    )
                    .vertical_scrollbar(&self.list_scroll),
            )
    }

    fn app_row(&self, entry: &AppCatalogEntry, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let id = entry.appid;
        let selected = self.state.selected_appid == Some(id);
        let name = entry
            .display_name()
            .filter(|s| !s.trim().is_empty())
            .map_or_else(|| format!("{} {id}", self.strings.app), str::to_owned);
        let initial = name
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string();
        let placeholder = move || {
            h_flex()
                .size(px(22.))
                .rounded(px(4.))
                .justify_center()
                .bg(p.accent.opacity(0.17))
                .text_color(p.blue)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(initial.clone())
                .into_any_element()
        };
        let artwork = if let Some(path) = &entry.icon_path {
            img(path.as_path())
                .image_cache(&self.icon_cache)
                .size(px(22.))
                .flex_shrink_0()
                .rounded(px(4.))
                .object_fit(ObjectFit::Cover)
                .with_fallback(placeholder)
                .into_any_element()
        } else {
            placeholder()
        };
        let marker = match entry.patch_state {
            PatchState::Enabled | PatchState::Pending => Some(dot(p.enabled)),
            PatchState::Disabled => Some(dot(p.warning)),
            PatchState::None => None,
        };
        h_flex()
            .id(("app", id as usize))
            .h(px(36.))
            .w_full()
            .gap(px(10.))
            .pr(px(17.))
            .cursor_pointer()
            .text_size(px(14.))
            .text_color(if selected || entry.installed {
                p.text
            } else {
                p.secondary
            })
            .when_else(
                selected,
                |row| row.bg(p.selected),
                |row| row.hover(move |s| s.bg(p.hover)),
            )
            .child(
                div()
                    .w(px(3.))
                    .h_full()
                    .flex_shrink_0()
                    .when(selected, |s| s.bg(p.accent)),
            )
            .child(artwork)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(marker)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.state.selected_appid != Some(id) || this.state.detail_error.is_some() {
                    this.state.select_app(id);
                    this.load_detail(cx);
                    cx.notify();
                }
            }))
    }
}
