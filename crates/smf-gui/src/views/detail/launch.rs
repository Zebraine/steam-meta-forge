use gpui_kit::{
    component::{
        Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::{AppDetail, LaunchEntry, PatchOp};

use crate::{
    editor::{
        editable_metadata, launch_from_values, launch_values, move_launch_entry, next_launch_id,
        remove_launch_entry, revert_launch_entries, save_launch_entries, upsert_launch_entry,
    },
    views::{
        LibraryBrowser,
        forms::{LaunchForm, button},
        icon,
    },
};

impl LibraryBrowser {
    fn edit_launch(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.editors.feedback = None;
        if self
            .editors
            .launch
            .as_ref()
            .is_some_and(|form| form.index == index)
        {
            self.editors.launch = None;
        } else if let Some(detail) = &self.state.selected_detail {
            let metadata = editable_metadata(detail);
            let entries = &metadata.launch_entries;
            let entry = match index {
                Some(i) => entries[i].clone(),
                None => {
                    self.detail_scroll.set_offset(Point::default());
                    LaunchEntry {
                        id: next_launch_id(entries),
                        ..Default::default()
                    }
                }
            };
            self.editors.launch = Some(LaunchForm::new(index, entry, window, cx));
        }
        cx.notify();
    }

    fn update_launch(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Vec<LaunchEntry>) -> Result<(), String>,
    ) {
        if self.persist(cx, |patches, detail| {
            let mut entries = editable_metadata(detail).launch_entries.clone();
            edit(&mut entries)?;
            save_launch_entries(patches, detail, entries);
            Ok(())
        }) {
            self.editors.launch = None;
        }
    }

    pub(in crate::views) fn save_launch(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.editors.launch else {
            return;
        };
        let index = form.index;
        let entry = launch_from_values(&form.original, form.fields.each_ref().map(|f| f.value(cx)));
        let s = self.strings;
        self.update_launch(cx, |entries| upsert_launch_entry(s, entries, index, entry));
    }

    fn launch_form(&self, form: &LaunchForm, cx: &Context<Self>) -> Div {
        let p = self.palette;
        v_flex()
            .gap(px(12.))
            .p(px(14.))
            .children(
                (0..self.strings.launch_labels().len())
                    .step_by(2)
                    .map(|index| {
                        h_flex().gap(px(12.)).children((index..index + 2).map(|i| {
                            let label = match i {
                                0 => self.strings.id_required,
                                1 => self.strings.executable_required,
                                _ => self.strings.launch_labels()[i],
                            };
                            form.fields[i].labeled(label, p)
                        }))
                    }),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        button("save-launch", self.strings.save_entry)
                            .primary()
                            .on_click(cx.listener(|view, _, _, cx| view.save_launch(cx))),
                    )
                    .child(
                        button("cancel-launch", self.strings.cancel).on_click(cx.listener(
                            |view, _, _, cx| {
                                view.editors.launch = None;
                                view.editors.feedback = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.secondary)
                            .child(self.strings.preserved(form.original.extra_fields.len())),
                    ),
            )
            .children(self.feedback())
    }

    pub(super) fn launch_menu(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let metadata = editable_metadata(detail);
        let entries = &metadata.launch_entries;
        let has_patch = detail.patch.as_ref().is_some_and(|app| {
            app.ops
                .iter()
                .any(|op| matches!(op, PatchOp::ReplaceLaunchEntries { .. }))
        });
        let form = self.editors.launch.as_ref();
        let toolbar = h_flex()
            .gap(px(8.))
            .child(
                button("add-launch", self.strings.add_launch)
                    .primary()
                    .disabled(form.is_some())
                    .on_click(
                        cx.listener(|view, _, window, cx| view.edit_launch(None, window, cx)),
                    ),
            )
            .child(
                button("revert-launch", self.strings.revert_launch)
                    .disabled(!has_patch || form.is_some())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.persist(cx, |patches, detail| {
                            revert_launch_entries(patches, detail.appid);
                            Ok(())
                        });
                    })),
            );
        let card = || {
            v_flex()
                .flex_shrink_0()
                .bg(p.card)
                .rounded(px(6.))
                .border_1()
                .border_color(p.border)
                .overflow_hidden()
        };
        let header = || {
            h_flex()
                .bg(p.panel)
                .gap(px(6.))
                .px(px(14.))
                .h(px(43.))
                .child(icon(IconName::SquareTerminal, p.blue, 16.))
        };
        v_flex()
            .gap(px(14.))
            .child(toolbar)
            .when(form.is_none(), |s| s.children(self.feedback()))
            .when_some(form.filter(|f| f.index.is_none()), |s, f| {
                s.child(
                    card()
                        .child(header().child(self.strings.new_launch))
                        .child(self.launch_form(f, cx)),
                )
            })
            .when(entries.is_empty() && form.is_none(), |s| {
                s.child(div().text_color(p.secondary).child(self.strings.no_launch))
            })
            .children(entries.iter().enumerate().map(|(index, entry)| {
                let editing = form.filter(|f| f.index == Some(index));
                let arrow = |id: &'static str, name, delta, boundary| {
                    Button::new((id, index))
                        .small()
                        .ghost()
                        .icon(name)
                        .tooltip(if delta < 0 {
                            self.strings.move_up
                        } else {
                            self.strings.move_down
                        })
                        .disabled(boundary || form.is_some())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let message = view.strings.cannot_move;
                            view.update_launch(cx, |entries| {
                                move_launch_entry(entries, index, delta).ok_or(message)?;
                                Ok(())
                            });
                        }))
                };
                let head = header()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{}  ·  {}", self.strings.launch_id, entry.id)),
                    )
                    .child(arrow("up", IconName::ArrowUp, -1, index == 0))
                    .child(arrow(
                        "down",
                        IconName::ArrowDown,
                        1,
                        index + 1 == entries.len(),
                    ))
                    .child(
                        button(
                            ("edit", index),
                            if editing.is_some() {
                                self.strings.collapse
                            } else {
                                self.strings.edit
                            },
                        )
                        .disabled(form.is_some() && editing.is_none())
                        .on_click(cx.listener(
                            move |view, _, window, cx| view.edit_launch(Some(index), window, cx),
                        )),
                    )
                    .child(
                        button(("delete", index), self.strings.delete)
                            .ghost()
                            .disabled(form.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.update_launch(cx, |entries| {
                                    remove_launch_entry(entries, index);
                                    Ok(())
                                });
                            })),
                    );
                let body = if let Some(form) = editing {
                    self.launch_form(form, cx)
                } else {
                    let fields = self
                        .strings
                        .launch_labels()
                        .into_iter()
                        .zip(launch_values(entry))
                        .skip(1);
                    v_flex()
                        .px(px(16.))
                        .py(px(8.))
                        .children(
                            fields
                                .filter(|(label, value)| {
                                    *label == self.strings.executable || !value.is_empty()
                                })
                                .map(|(label, value)| self.field(label, Some(value))),
                        )
                        .child(self.field(
                            self.strings.extra_fields,
                            Some(&format!(
                                "{} · {}",
                                entry.extra_fields.len(),
                                self.strings.retained
                            )),
                        ))
                };
                card().child(head).child(body)
            }))
    }
}
