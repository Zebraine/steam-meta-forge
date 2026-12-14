use std::collections::BTreeSet;

use gpui_kit::{
    component::{
        Disableable, IconName,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use smf_core::AppDetail;

use crate::{
    editor::{
        MetadataDraft, apply_metadata_draft, company_role, drop_app_patch, localized_path,
        matches_path, revert_metadata_field, toggle_app_patch_enabled,
    },
    format::{display, metadata_fields},
    views::{
        LibraryBrowser,
        forms::{MetadataForm, Revert, button},
        icon,
    },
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
            apply_metadata_draft(s, patches, detail, &draft?).map(|_| ())
        }) {
            self.editors.metadata = None;
        }
    }

    fn revert_metadata(
        &mut self,
        path: &[&str],
        target: Revert<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.persist(cx, |patches, app| {
            revert_metadata_field(patches, app.appid, path);
            Ok(())
        }) && let (Some(form), Some(app)) =
            (&mut self.editors.metadata, &self.state.selected_detail)
        {
            form.refresh(app, Some(target), self.strings, window, cx);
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
                    let fields = row()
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
                                    view.revert_metadata(&path, Revert::Field(index), window, cx);
                                })),
                        );
                    v_flex()
                        .border_t_1()
                        .border_color(p.border)
                        .when(modified || differs, |s| s.bg(p.accent.opacity(0.08)))
                        .child(fields)
                        .when(company_role(&path).is_some(), |row| {
                            row.child(
                                div()
                                    .px(px(14.))
                                    .pb(px(8.))
                                    .text_size(px(12.))
                                    .text_color(p.secondary)
                                    .child(self.strings.company_scope),
                            )
                        })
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
            .child(
                h_flex()
                    .items_start()
                    .gap(px(9.))
                    .rounded(px(6.))
                    .px(px(14.))
                    .py(px(10.))
                    .bg(p.accent.opacity(0.08))
                    .child(icon(IconName::Info, p.blue, 16.))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .text_size(px(13.))
                            .child(self.strings.metadata_scope)
                            .child(
                                div()
                                    .text_color(p.secondary)
                                    .child(self.strings.company_source),
                            ),
                    ),
            )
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
            .child(self.localized_names(detail, form, cx))
    }

    fn localized_names(&self, detail: &AppDetail, form: &MetadataForm, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let s = self.strings;
        // Keep removed cache entries visible until the user reverts them.
        let languages: BTreeSet<_> = detail
            .metadata
            .localized_names
            .keys()
            .chain(form.localized_names.keys())
            .collect();
        let row = || {
            h_flex()
                .gap(px(10.))
                .px(px(14.))
                .py(px(9.))
                .text_size(px(13.))
                .border_t_1()
                .border_color(p.border)
        };
        let language = || div().w(px(112.)).flex_shrink_0();
        let reference = || div().w(relative(0.25)).min_w_0().text_color(p.secondary);
        self.card(IconName::Globe, s.localized_names)
            .child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .text_size(px(13.))
                    .text_color(p.secondary)
                    .child(s.localized_hint),
            )
            .when(!languages.is_empty(), |card| {
                card.child(
                    row()
                        .bg(p.panel)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(language().child(s.language_code))
                        .child(reference().child(s.steam_value))
                        .child(s.profile_value),
                )
            })
            .children(languages.into_iter().enumerate().map(|(index, lang)| {
                let original = detail.metadata.localized_names.get(lang);
                let input = form.localized_names.get(lang);
                let modified = input.map(|field| field.value(cx)).as_ref() != original;
                let has_op = detail.patch.as_ref().is_some_and(|app| {
                    app.ops
                        .iter()
                        .any(|op| matches_path(op, &localized_path(lang)))
                });
                row()
                    .when(modified, |r| r.bg(p.accent.opacity(0.08)))
                    .child(
                        language()
                            .text_color(if modified { p.blue } else { p.text })
                            .child(lang.clone()),
                    )
                    .child(reference().child(display(original.map(String::as_str))))
                    .child(match input {
                        Some(field) => field.input(s.localized_name, p),
                        None => div().flex_1().text_color(p.warning).child(s.removed),
                    })
                    .when(modified || has_op, |r| {
                        let lang = lang.clone();
                        r.child(
                            button(("revert-name", index), s.revert)
                                .ghost()
                                .tooltip(s.revert_hint)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.revert_metadata(
                                        &localized_path(&lang),
                                        Revert::Localized(&lang),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    })
                    .when(input.is_some(), |r| {
                        let lang = lang.clone();
                        r.child(button(("remove-name", index), s.remove).ghost().on_click(
                            cx.listener(move |view, _, _, cx| {
                                if let Some(form) = &mut view.editors.metadata {
                                    form.localized_names.remove(&lang);
                                    view.editors.feedback = None;
                                    cx.notify();
                                }
                            }),
                        ))
                    })
            }))
            .child(
                row()
                    .items_end()
                    .child(
                        form.new_language
                            .labeled(s.language_code, p)
                            .flex_none()
                            .w(px(132.)),
                    )
                    .child(form.new_name.labeled(s.localized_name, p))
                    .child(button("add-name", s.add).on_click(cx.listener(
                        |view, _, window, cx| {
                            if let Some(form) = &mut view.editors.metadata {
                                view.editors.feedback = form
                                    .add_localized_name(view.strings, window, cx)
                                    .err()
                                    .map(Err);
                                cx.notify();
                            }
                        },
                    ))),
            )
            .child(
                row()
                    .child(
                        button("save-names", s.save_profile)
                            .primary()
                            .on_click(cx.listener(|view, _, _, cx| view.save_metadata(cx))),
                    )
                    .children(self.feedback()),
            )
    }
}
