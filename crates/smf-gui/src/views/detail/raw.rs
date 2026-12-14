use std::ops::Range;

use gpui_kit::{
    component::{
        ActiveTheme, Disableable,
        button::ButtonVariants,
        h_flex,
        scroll::{ScrollableElement, ScrollbarAxis},
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    editor::{RawValueType, edit_raw_field, editable_metadata},
    views::{
        LibraryBrowser,
        forms::{RawForm, button},
    },
};

impl LibraryBrowser {
    fn select_leaf(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.raw_tree.as_ref().and_then(|t| t.lines.get(index)) else {
            return;
        };
        let mut path = line.path.join("/");
        let (kind, value) = line
            .input
            .clone()
            .unwrap_or_else(|| (RawValueType::String, line.value.clone()));
        self.editors.feedback = if !line.addressable {
            path.clear();
            Some(Err(self.strings.invalid_raw_key.into()))
        } else if line.input.is_none() {
            Some(Err(self.strings.raw_hint_for(line.kind)))
        } else {
            None
        };
        self.editors.raw = Some(RawForm::new(
            path,
            kind,
            value,
            Some(index),
            self.strings,
            window,
            cx,
        ));
        cx.notify();
    }

    fn commit_raw(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.editors.raw else {
            return;
        };
        let path = form.path.value(cx);
        let value = form.value.value(cx);
        let kind = form.kind;
        let s = self.strings;
        if self.persist(cx, |patches, detail| {
            edit_raw_field(
                s,
                patches,
                detail.appid,
                &path,
                (!remove).then_some((kind, value.as_str())),
            )
        }) {
            if let Some(app) = &self.state.selected_detail {
                if let Some(form) = &mut self.editors.metadata {
                    form.refresh(app, None, self.strings, window, cx);
                }
                if let Some(form) = &self.editors.launch
                    && let Some(i) = form.index
                    && editable_metadata(app).launch_entries.get(i) != Some(&form.original)
                {
                    self.editors.launch = None;
                }
            }
            if let Some(form) = &mut self.editors.raw {
                form.selected = self.raw_tree.as_ref().and_then(|tree| {
                    tree.lines
                        .iter()
                        .position(|line| line.addressable && line.path.join("/") == path)
                });
            }
        }
    }

    fn raw_toolbar(&self, form: &RawForm, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let readonly = form
            .selected
            .and_then(|i| self.raw_tree.as_ref()?.lines.get(i))
            .is_some_and(|line| line.input.is_none() && form.value.value(cx) == line.value);
        let choices = RawValueType::ALL.map(|kind| (format!("{kind:?}"), kind, kind == form.kind));
        let kind = Self::menu(
            button("value-type", format!("{:?}", form.kind)).w(px(106.)),
            choices.into(),
            |view, kind, cx| {
                if let Some(form) = &mut view.editors.raw {
                    form.kind = kind;
                    view.editors.feedback = None;
                    cx.notify();
                }
            },
            cx,
        );
        v_flex()
            .flex_shrink_0()
            .p(px(12.))
            .bg(p.card)
            .gap(px(8.))
            .child(
                h_flex()
                    .gap(px(10.))
                    .items_end()
                    .child(form.path.labeled(self.strings.path, p))
                    .child(
                        v_flex()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.secondary)
                                    .child(self.strings.kind),
                            )
                            .child(kind),
                    )
                    .child(form.value.labeled(self.strings.value, p)),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        button("raw-set", self.strings.set_field)
                            .primary()
                            .disabled(readonly)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.commit_raw(false, window, cx)
                            })),
                    )
                    .child(button("raw-remove", self.strings.remove_field).on_click(
                        cx.listener(|view, _, window, cx| view.commit_raw(true, window, cx)),
                    ))
                    .when_some(self.feedback(), |row, message| {
                        row.child(message.flex_1().min_w_0())
                    }),
            )
    }

    pub(super) fn raw_vdf(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let (Some(tree), Some(form)) = (&self.raw_tree, &self.editors.raw) else {
            return div();
        };
        let selected = form.selected;
        let rows = uniform_list(
            "raw-vdf",
            tree.lines.len(),
            cx.processor(move |view, range: Range<usize>, _, cx| {
                let Some(tree) = &view.raw_tree else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| {
                        let line = tree.lines.get(index)?;
                        let leaf = line.kind != "Map";
                        Some(
                            h_flex()
                                .id(("vdf-line", index))
                                .h(px(24.))
                                .whitespace_nowrap()
                                .gap(px(12.))
                                .pr(px(32.))
                                .pl(px(18. + line.depth as f32 * 16.))
                                .when(leaf, |row| {
                                    row.cursor_pointer()
                                        .when_else(
                                            selected == Some(index),
                                            |row| row.bg(p.selected),
                                            |row| row.hover(move |s| s.bg(p.hover)),
                                        )
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.select_leaf(index, window, cx)
                                        }))
                                })
                                .child(div().flex_shrink_0().child(line.key.clone()))
                                .child(div().flex_shrink_0().text_color(p.blue).child(line.kind))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(if leaf { p.warning } else { p.secondary })
                                        .child(line.value.clone()),
                                ),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(tree.widest)
        .track_scroll(&self.raw_scroll);
        v_flex()
            .flex_1()
            .min_h_0()
            .child(self.raw_toolbar(form, cx))
            .child(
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
                    .scrollbar(&self.raw_scroll, ScrollbarAxis::Both),
            )
    }
}
