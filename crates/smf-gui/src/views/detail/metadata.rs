use gpui_kit::{
    component::{
        Disableable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::AppDetail;

use crate::{
    editor::{
        MetadataDraft, apply_metadata_draft, drop_app_patch, matches_path, revert_metadata_field,
        toggle_app_patch_enabled,
    },
    format::{display, metadata_fields},
    views::{LibraryBrowser, forms::button},
};

impl LibraryBrowser {
    pub(super) fn reset_button(&self, detail: &AppDetail, cx: &Context<Self>) -> Button {
        button("reset-app", self.strings.reset_app)
            .disabled(detail.patch.is_none())
            .tooltip(self.strings.reset_app_hint)
            .on_click(cx.listener(|view, _, _, cx| {
                if view.persist(cx, |patches, detail| {
                    drop_app_patch(patches, detail.appid);
                    Ok(())
                }) {
                    view.editors.metadata = None;
                    view.editors.launch = None;
                    view.editors.raw = None;
                }
            }))
    }

    pub(in crate::views) fn save_metadata(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.editors.metadata else {
            return;
        };
        let s = self.strings;
        let draft = form.draft(s, cx);
        if self.persist(cx, |patches, detail| {
            apply_metadata_draft(s, patches, detail, &draft).map(|_| ())
        }) {
            self.editors.metadata = None;
        }
    }

    fn metadata_toolbar(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        h_flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                button("save", self.strings.save_profile)
                    .primary()
                    .on_click(cx.listener(|view, _, _, cx| view.save_metadata(cx))),
            )
            .child(
                button("discard", self.strings.discard).on_click(cx.listener(|view, _, _, cx| {
                    view.editors.metadata = None;
                    view.editors.feedback = None;
                    cx.notify();
                })),
            )
            .when_some(detail.patch.as_ref(), |bar, patch| {
                bar.child(div().flex_1())
                    .child(
                        button(
                            "enabled",
                            if patch.enabled {
                                self.strings.enabled
                            } else {
                                self.strings.disabled
                            },
                        )
                        .tooltip(self.strings.toggle_patch)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.persist(cx, |patches, detail| {
                                toggle_app_patch_enabled(patches, detail.appid);
                                Ok(())
                            });
                        })),
                    )
                    .child(self.reset_button(detail, cx))
            })
    }

    pub(super) fn metadata(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let Some(form) = &self.editors.metadata else {
            return div();
        };
        let mut original = MetadataDraft::original(&detail.metadata);
        let references =
            metadata_fields(&detail.metadata, &detail.effective_metadata, self.strings);
        let row = || {
            h_flex()
                .gap(px(12.))
                .px(px(14.))
                .py(px(9.))
                .text_size(px(13.))
        };
        let label = || div().w(px(130.)).flex_shrink_0();
        let reference = || div().w(relative(0.27)).min_w_0().text_color(p.secondary);
        let table = v_flex()
            .rounded(px(6.))
            .overflow_hidden()
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(
                row()
                    .bg(p.panel)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label().child(self.strings.field))
                    .child(reference().child(self.strings.steam_value))
                    .child(self.strings.profile_value),
            )
            .children(original.fields(self.strings).into_iter().enumerate().map(
                |(index, field)| {
                    let input = &form.fields[index];
                    let modified = input.value(cx) != *field.value;
                    let path = field.path;
                    let has_op = detail
                        .patch
                        .as_ref()
                        .is_some_and(|app| app.ops.iter().any(|op| matches_path(op, &path)));
                    let comparison = references.iter().find(|item| item.label == field.label);
                    let steam = comparison.and_then(|item| item.original.as_deref());
                    let differs = comparison.is_some_and(|item| item.original != item.effective);
                    row()
                        .border_t_1()
                        .border_color(p.border)
                        .when(modified || differs, |s| s.bg(p.accent.opacity(0.08)))
                        .child(
                            label()
                                .text_color(if modified || differs { p.blue } else { p.text })
                                .child(field.label),
                        )
                        .child(reference().child(display(steam)))
                        .child(input.input(field.label, p))
                        .child(
                            button(("revert", index), self.strings.revert)
                                .ghost()
                                .disabled(!modified && !has_op)
                                .tooltip(self.strings.revert_hint)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if view.persist(cx, |patches, app| {
                                        revert_metadata_field(patches, app.appid, &path);
                                        Ok(())
                                    }) && let (Some(form), Some(app)) =
                                        (&mut view.editors.metadata, &view.state.selected_detail)
                                    {
                                        form.refresh(app, Some(index), view.strings, window, cx);
                                    }
                                })),
                        )
                },
            ))
            .child(
                row()
                    .border_t_1()
                    .border_color(p.border)
                    .child(label().child(self.strings.patch_note))
                    .child(form.note.input(self.strings.patch_note, p)),
            );
        v_flex()
            .gap(px(12.))
            .child(self.metadata_toolbar(detail, cx))
            .children(self.feedback())
            .when(detail.patch.as_ref().is_some_and(|app| !app.enabled), |s| {
                s.child(
                    div()
                        .text_color(p.warning)
                        .text_size(px(13.))
                        .child(self.strings.disabled_hint),
                )
            })
            .child(table)
    }
}
