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
        button("reset-app", "Reset App Changes")
            .disabled(detail.patch.is_none())
            .tooltip("Remove this app’s patch and note from the active profile")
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

    fn metadata_toolbar(&self, detail: &AppDetail, cx: &Context<Self>) -> Div {
        h_flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                button("save", "Save to Profile")
                    .primary()
                    .on_click(cx.listener(|view, _, _, cx| {
                        let Some(form) = &view.editors.metadata else {
                            return;
                        };
                        let draft = form.draft(cx);
                        if view.persist(cx, |patches, detail| {
                            apply_metadata_draft(patches, detail, &draft).map(|_| ())
                        }) {
                            view.editors.metadata = None;
                        }
                    })),
            )
            .child(
                button("discard", "Discard Draft").on_click(cx.listener(|view, _, _, cx| {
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
                            if patch.enabled { "Enabled" } else { "Disabled" },
                        )
                        .tooltip("Toggle this app’s patch in the active profile")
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
        let references = metadata_fields(&detail.metadata, &detail.effective_metadata);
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
                    .child(label().child("Field"))
                    .child(reference().child("Steam value"))
                    .child("Profile value"),
            )
            .children(
                original
                    .fields()
                    .into_iter()
                    .enumerate()
                    .map(|(index, field)| {
                        let input = &form.fields[index];
                        let modified = input.value(cx) != *field.value;
                        let path = field.path;
                        let has_op = detail
                            .patch
                            .as_ref()
                            .is_some_and(|app| app.ops.iter().any(|op| matches_path(op, &path)));
                        let comparison = references.iter().find(|item| item.label == field.label);
                        let steam = comparison.and_then(|item| item.original.as_deref());
                        let differs =
                            comparison.is_some_and(|item| item.original != item.effective);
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
                                button(("revert", index), "Revert")
                                    .ghost()
                                    .disabled(!modified && !has_op)
                                    .tooltip(
                                        "Restore the Steam value and remove this field’s operation",
                                    )
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        if view.persist(cx, |patches, app| {
                                            revert_metadata_field(patches, app.appid, &path);
                                            Ok(())
                                        }) && let (Some(form), Some(app)) = (
                                            &mut view.editors.metadata,
                                            &view.state.selected_detail,
                                        ) {
                                            form.refresh(app, Some(index), window, cx);
                                        }
                                    })),
                            )
                    }),
            )
            .child(
                row()
                    .border_t_1()
                    .border_color(p.border)
                    .child(label().child("Patch Note"))
                    .child(form.note.input("Patch Note", p)),
            );
        v_flex()
            .gap(px(12.))
            .child(self.metadata_toolbar(detail, cx))
            .children(self.feedback())
            .when(detail.patch.as_ref().is_some_and(|app| !app.enabled), |s| {
                s.child(div().text_color(p.warning).text_size(px(13.)).child(
                    "Editing a disabled patch. Enable it to include these values in the diff.",
                ))
            })
            .child(table)
    }
}
