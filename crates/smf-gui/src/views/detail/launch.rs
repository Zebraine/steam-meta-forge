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
        LAUNCH_LABELS, editable_metadata, launch_from_values, launch_values, move_launch_entry,
        next_launch_id, remove_launch_entry, revert_launch_entries, save_launch_entries,
        upsert_launch_entry,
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

    fn launch_form(&self, form: &LaunchForm, cx: &Context<Self>) -> Div {
        let p = self.palette;
        v_flex()
            .gap(px(12.))
            .p(px(14.))
            .children((0..LAUNCH_LABELS.len()).step_by(2).map(|index| {
                h_flex().gap(px(12.)).children((index..index + 2).map(|i| {
                    let label = match i {
                        0 => "ID *",
                        1 => "Executable *",
                        _ => LAUNCH_LABELS[i],
                    };
                    form.fields[i].labeled(label, p)
                }))
            }))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        button("save-launch", "Save Entry")
                            .primary()
                            .on_click(cx.listener(|view, _, _, cx| {
                                let Some(form) = &view.editors.launch else {
                                    return;
                                };
                                let index = form.index;
                                let entry = launch_from_values(
                                    &form.original,
                                    form.fields.each_ref().map(|f| f.value(cx)),
                                );
                                view.update_launch(cx, |entries| {
                                    upsert_launch_entry(entries, index, entry)
                                });
                            })),
                    )
                    .child(button("cancel-launch", "Cancel").on_click(cx.listener(
                        |view, _, _, cx| {
                            view.editors.launch = None;
                            view.editors.feedback = None;
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.secondary)
                            .child(format!(
                                "{} extra fields preserved",
                                form.original.extra_fields.len()
                            )),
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
                button("add-launch", "+ Add Launch Entry")
                    .primary()
                    .disabled(form.is_some())
                    .on_click(
                        cx.listener(|view, _, window, cx| view.edit_launch(None, window, cx)),
                    ),
            )
            .child(
                button("revert-launch", "Revert Launch Menu")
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
                        .child(header().child("New launch entry"))
                        .child(self.launch_form(f, cx)),
                )
            })
            .when(entries.is_empty() && form.is_none(), |s| {
                s.child(
                    div()
                        .text_color(p.secondary)
                        .child("This app has no launch entries."),
                )
            })
            .children(entries.iter().enumerate().map(|(index, entry)| {
                let editing = form.filter(|f| f.index == Some(index));
                let arrow = |id: &'static str, name, delta, boundary| {
                    Button::new((id, index))
                        .small()
                        .ghost()
                        .icon(name)
                        .tooltip(if delta < 0 { "Move up" } else { "Move down" })
                        .disabled(boundary || form.is_some())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.update_launch(cx, |entries| {
                                move_launch_entry(entries, index, delta)
                                    .ok_or("Cannot move this entry.")?;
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
                            .child(format!("Launch ID  ·  {}", entry.id)),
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
                                "Collapse"
                            } else {
                                "Edit"
                            },
                        )
                        .disabled(form.is_some() && editing.is_none())
                        .on_click(cx.listener(
                            move |view, _, window, cx| view.edit_launch(Some(index), window, cx),
                        )),
                    )
                    .child(
                        button(("delete", index), "Delete")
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
                    let fields = LAUNCH_LABELS.into_iter().zip(launch_values(entry)).skip(1);
                    v_flex()
                        .px(px(16.))
                        .py(px(8.))
                        .children(
                            fields
                                .filter(|(label, value)| {
                                    *label == "Executable" || !value.is_empty()
                                })
                                .map(|(label, value)| self.field(label, Some(value))),
                        )
                        .child(self.field(
                            "Extra fields",
                            Some(&format!("{} preserved", entry.extra_fields.len())),
                        ))
                };
                card().child(head).child(body)
            }))
    }
}
