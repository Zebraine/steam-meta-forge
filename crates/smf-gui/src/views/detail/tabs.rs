use std::ops::Range;

use gpui_kit::{
    component::{
        ActiveTheme, IconName, h_flex,
        scroll::{ScrollableElement, ScrollbarAxis},
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppArtwork, AppDetail, LaunchEntry};

use super::Notice;
use crate::{
    format::{date, diff_value, display, metadata_fields},
    views::{LibraryBrowser, dot, icon},
};

impl LibraryBrowser {
    fn card(&self, name: IconName, title: impl Into<SharedString>) -> Div {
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

    fn field(&self, label: &str, text: Option<&str>) -> Div {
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
            ("Name", m.name.as_deref()),
            ("Sort As", m.sort_as.as_deref()),
            ("Developer", m.developer.as_deref()),
            ("Publisher", m.publisher.as_deref()),
            ("OS", m.oslist.as_deref()),
            ("Controller Support", m.controller_support.as_deref()),
            ("Release State", m.release_state.as_deref()),
            ("Release Date", released.as_deref()),
            ("Install Directory", m.installdir.as_deref()),
            ("Library Folder", folder.as_deref()),
        ];
        let metadata = self.card(IconName::Info, "App details").child(
            v_flex().px(px(16.)).py(px(8.)).children(
                fields
                    .into_iter()
                    .map(|(label, value)| self.field(label, value)),
            ),
        );
        let languages = self.card(IconName::Globe, "Localized names").child(
            v_flex()
                .px(px(16.))
                .py(px(8.))
                .when(m.localized_names.is_empty(), |panel| {
                    panel.child(
                        div()
                            .text_size(px(13.))
                            .text_color(self.palette.secondary)
                            .py(px(6.))
                            .child("No localized names in this cache."),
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
            ("Icon", &art.icon),
            ("Header", &art.header),
            ("Hero", &art.hero),
            ("Logo", &art.logo),
            ("Capsule", &art.capsule),
        ];
        let ready = assets.iter().filter(|(_, path)| path.is_some()).count();
        self.card(
            IconName::GalleryVerticalEnd,
            format!("Local artwork  ·  {ready}/5"),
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
                                        .child(if path.is_some() { "Ready" } else { "Missing" }),
                                )
                        }),
                ),
        )
    }

    pub(super) fn metadata(&self, detail: &AppDetail) -> Div {
        let p = self.palette;
        let fields = metadata_fields(&detail.metadata, &detail.effective_metadata);
        let row = || {
            h_flex()
                .items_start()
                .gap(px(14.))
                .px(px(14.))
                .py(px(9.))
                .text_size(px(13.))
        };
        let key = || div().w(px(144.)).flex_shrink_0();
        let cell = || div().flex_1().min_w_0();
        v_flex()
            .rounded(px(5.))
            .bg(p.card)
            .overflow_hidden()
            .border_1()
            .border_color(p.border)
            .child(
                row()
                    .bg(p.panel)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(key().child("Field"))
                    .child(cell().child("Original"))
                    .child(cell().child("Effective")),
            )
            .children(fields.into_iter().map(|field| {
                let changed = field.original != field.effective;
                row()
                    .border_t_1()
                    .border_color(p.border)
                    .when(changed, |row| row.bg(p.accent.opacity(0.09)))
                    .child(
                        key()
                            .text_color(if changed { p.blue } else { p.secondary })
                            .child(field.label),
                    )
                    .child(
                        cell()
                            .text_color(p.secondary)
                            .child(display(field.original.as_deref())),
                    )
                    .child(
                        cell()
                            .when(changed, |s| {
                                s.text_color(p.blue).font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(display(field.effective.as_deref())),
                    )
            }))
    }

    pub(super) fn launch_menu(&self, detail: &AppDetail) -> Div {
        let entries = &detail.effective_metadata.launch_entries;
        if entries.is_empty() {
            return self.notice(
                "No launch entries",
                "This app has no launch configuration.",
                Notice::Empty,
            );
        }
        v_flex()
            .gap(px(14.))
            .children(entries.iter().map(|entry| self.launch_card(entry)))
    }

    fn launch_card(&self, entry: &LaunchEntry) -> Div {
        let extras = match entry.extra_fields.len() {
            0 => "None".to_owned(),
            n => format!("{n} preserved · see Raw VDF"),
        };
        let fields = [
            ("Executable", Some(entry.executable.as_str())),
            ("Arguments", entry.arguments.as_deref()),
            ("Working Directory", entry.workingdir.as_deref()),
            ("Description", entry.description.as_deref()),
            ("Type", entry.launch_type.as_deref()),
            ("OS", entry.oslist.as_deref()),
            ("Arch", entry.osarch.as_deref()),
            ("BetaKey", entry.betakey.as_deref()),
            ("OwnsDLC", entry.ownsdlc.as_deref()),
            ("Extra fields", Some(extras.as_str())),
        ];
        self.card(
            IconName::SquareTerminal,
            format!("Launch ID  ·  {}", entry.id),
        )
        .child(
            v_flex().px(px(16.)).py(px(8.)).children(
                fields
                    .into_iter()
                    .map(|(label, value)| self.field(label, value)),
            ),
        )
    }

    pub(super) fn raw_vdf(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let Some(tree) = &self.raw_tree else {
            return div();
        };
        let rows = uniform_list(
            "raw-vdf",
            tree.lines.len(),
            cx.processor(move |view, range: Range<usize>, _, _| {
                let Some(tree) = &view.raw_tree else {
                    return Vec::new();
                };
                range
                    .map(|index| {
                        let line = &tree.lines[index];
                        h_flex()
                            .h(px(24.))
                            .whitespace_nowrap()
                            .gap(px(12.))
                            .pr(px(32.))
                            .pl(px(18. + line.depth as f32 * 16.))
                            .child(div().flex_shrink_0().child(line.key.clone()))
                            .child(div().flex_shrink_0().text_color(p.blue).child(line.kind))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(if line.kind == "Map" {
                                        p.secondary
                                    } else {
                                        p.warning
                                    })
                                    .child(line.value.clone()),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(tree.widest)
        .track_scroll(&self.raw_scroll);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .bg(p.input)
            .py(px(10.))
            .overflow_hidden()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(13.))
            .child(rows)
            .scrollbar(&self.raw_scroll, ScrollbarAxis::Both)
    }

    pub(super) fn pending_diff(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let p = self.palette;
        if detail.pending_changes.is_empty() {
            return self.notice(
                "No pending changes",
                "The effective values match the local Steam cache.",
                Notice::Empty,
            );
        }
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
        v_flex()
            .gap(px(14.))
            .children(detail.pending_changes.iter().map(|item| {
                let path = if item.path.is_empty() {
                    "Root".into()
                } else {
                    item.path.join(" / ")
                };
                self.card(IconName::Replace, path)
                    .child(change("-", diff_value(item.before.as_ref()), p.error))
                    .child(change("+", diff_value(item.after.as_ref()), p.enabled))
            }))
    }
}
