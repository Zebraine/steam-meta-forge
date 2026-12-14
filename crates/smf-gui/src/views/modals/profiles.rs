use gpui_kit::{
    component::{button::ButtonVariants, checkbox::Checkbox, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};

use super::{LibraryBrowser, Modal, Panel};
use crate::{
    views::forms::{TextField, button},
    workflow::ProfileAction,
};

#[derive(Default)]
pub(super) struct Manager {
    form: Option<Box<ProfileForm>>,
    success: Option<String>,
}

struct ProfileForm {
    action: ProfileAction,
    id: TextField,
    name: TextField,
    file: TextField,
    overwrite: bool,
}

impl LibraryBrowser {
    pub(in crate::views) fn open_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.loading || self.modal.is_some() || self.state.library.is_none() {
            return;
        }
        self.show_modal(Panel::Profiles(Manager::default()), window, cx);
    }

    fn profile_action(
        &mut self,
        action: Option<ProfileAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal {
            panel: Panel::Profiles(manager),
            error,
            ..
        }) = &mut self.modal
        else {
            return;
        };
        *error = None;
        manager.success = None;
        manager.form = action.map(|action| {
            let (id, name) = match &action {
                ProfileAction::Rename(source) => {
                    let profile = self.state.library.as_ref().and_then(|library| {
                        library
                            .profiles
                            .summaries
                            .iter()
                            .find(|item| &item.id == source)
                    });
                    (source.as_str(), profile.map_or("", |s| s.name.as_str()))
                }
                _ => ("", ""),
            };
            Box::new(ProfileForm {
                id: TextField::new(id, "Profile ID", window, cx),
                name: TextField::new(name, "Optional display name", window, cx),
                file: TextField::new("", "/path/to/profile.json", window, cx),
                action,
                overwrite: false,
            })
        });
        if manager
            .form
            .as_ref()
            .is_some_and(|f| matches!(f.action, ProfileAction::Switch(_)))
        {
            self.submit_profile(cx);
        }
        cx.notify();
    }

    fn submit_profile(&mut self, cx: &mut Context<Self>) {
        let Some(library) = &self.state.library else {
            return;
        };
        let Some(Modal {
            panel: Panel::Profiles(manager),
            ..
        }) = &self.modal
        else {
            return;
        };
        let Some(form) = &manager.form else { return };
        let store = library.workspace.profiles.clone();
        let action = form.action.clone();
        let id = form.id.value(cx);
        let name = form.name.value(cx);
        let file = form.file.value(cx);
        let overwrite = form.overwrite;
        let success = match action {
            ProfileAction::Switch(_) => "Active profile changed.",
            ProfileAction::Create => "Profile created.",
            ProfileAction::Clone(_) => "Profile cloned.",
            ProfileAction::Rename(_) => "Profile renamed.",
            ProfileAction::Delete(_) => "Profile deleted.",
            ProfileAction::Import => "Profile imported.",
            ProfileAction::Export(_) => "Profile exported.",
        };
        self.modal_job(
            "Updating profiles…",
            true,
            move || action.execute(&store, &id, &name, &file, overwrite),
            move |view, profiles, cx| {
                if let Some(Panel::Profiles(manager)) = view.modal.as_mut().map(|m| &mut m.panel) {
                    manager.form = None;
                    manager.success = Some(success.into());
                }
                if let Some(library) = &mut view.state.library
                    && library.profiles.active_profile_id == profiles.active_profile_id
                    && library.profiles.patches == profiles.patches
                {
                    library.profiles.summaries = profiles.summaries;
                } else {
                    view.state.set_profiles(profiles);
                    view.reveal_selection();
                    view.load_detail(cx);
                }
            },
            cx,
        );
    }

    fn profile_form(&self, form: &ProfileForm, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let action = &form.action;
        let title = match action {
            ProfileAction::Delete(id) => {
                format!("Delete profile “{id}” and all its saved patches?")
            }
            ProfileAction::Clone(id) => format!("Clone profile “{id}”"),
            ProfileAction::Rename(id) => format!("Rename profile “{id}”"),
            ProfileAction::Export(id) => format!("Export profile “{id}”"),
            ProfileAction::Switch(id) => format!("Switch to profile “{id}”"),
            ProfileAction::Create => "Create profile".into(),
            ProfileAction::Import => "Import profile".into(),
        };
        v_flex()
            .gap(px(14.))
            .bg(p.card)
            .rounded(px(6.))
            .p(px(16.))
            .child(
                div()
                    .text_color(if matches!(action, ProfileAction::Delete(_)) {
                        p.warning
                    } else {
                        p.blue
                    })
                    .child(title),
            )
            .when(
                matches!(
                    action,
                    ProfileAction::Create
                        | ProfileAction::Clone(_)
                        | ProfileAction::Rename(_)
                        | ProfileAction::Import
                ),
                |s| {
                    s.child(
                        h_flex()
                            .gap(px(12.))
                            .child(form.id.labeled("Profile ID", p))
                            .when(*action != ProfileAction::Import, |s| {
                                s.child(form.name.labeled("Display Name", p))
                            }),
                    )
                },
            )
            .when(
                matches!(action, ProfileAction::Import | ProfileAction::Export(_)),
                |s| s.child(form.file.labeled("JSON file path", p).flex_none().w_full()),
            )
            .when(*action == ProfileAction::Import, |s| {
                s.child(
                    Checkbox::new("overwrite")
                        .checked(form.overwrite)
                        .label("Overwrite existing")
                        .on_click(cx.listener(|view, value: &bool, _, cx| {
                            if let Some(Panel::Profiles(manager)) =
                                view.modal.as_mut().map(|m| &mut m.panel)
                                && let Some(form) = &mut manager.form
                            {
                                form.overwrite = *value;
                                cx.notify();
                            }
                        })),
                )
            })
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        button("submit-profile", action.title())
                            .primary()
                            .on_click(cx.listener(|view, _, _, cx| view.submit_profile(cx))),
                    )
                    .child(button("cancel-profile", "Cancel").on_click(cx.listener(
                        |view, _, window, cx| {
                            view.profile_action(None, window, cx);
                        },
                    ))),
            )
    }

    pub(super) fn profile_panel(&self, modal: &Modal, panel: &Manager, cx: &Context<Self>) -> Div {
        let Some(library) = &self.state.library else {
            return div();
        };
        let p = self.palette;
        if let Some(form) = &panel.form {
            return self.profile_form(form, cx);
        }
        let action =
            |key: &'static str, index: usize, label: &'static str, action: ProfileAction| {
                button((key, index), label).on_click(cx.listener(move |view, _, window, cx| {
                    view.profile_action(Some(action.clone()), window, cx);
                }))
            };
        let list =
            v_flex()
                .gap(px(10.))
                .children(
                    library
                        .profiles
                        .summaries
                        .iter()
                        .enumerate()
                        .map(|(i, summary)| {
                            let id = &summary.id;
                            v_flex()
                                .gap(px(8.))
                                .flex_shrink_0()
                                .bg(p.card)
                                .rounded(px(6.))
                                .p(px(14.))
                                .child(
                                    h_flex()
                                        .gap(px(10.))
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(summary.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_color(p.secondary)
                                                .child(format!("ID  ·  {id}")),
                                        )
                                        .when(summary.active, |s| {
                                            s.child(div().text_color(p.enabled).child("Active"))
                                        })
                                        .child(div().flex_1())
                                        .child(format!(
                                            "{}  ·  {} enabled",
                                            crate::format::count(summary.app_count, "app"),
                                            summary.enabled_app_count
                                        )),
                                )
                                .child(
                                    h_flex()
                                        .gap(px(8.))
                                        .flex_wrap()
                                        .when(!summary.active, |s| {
                                            s.child(
                                                action(
                                                    "switch",
                                                    i,
                                                    "Switch",
                                                    ProfileAction::Switch(id.clone()),
                                                )
                                                .primary(),
                                            )
                                        })
                                        .child(action(
                                            "clone",
                                            i,
                                            "Clone",
                                            ProfileAction::Clone(id.clone()),
                                        ))
                                        .child(action(
                                            "rename",
                                            i,
                                            "Rename",
                                            ProfileAction::Rename(id.clone()),
                                        ))
                                        .child(action(
                                            "export",
                                            i,
                                            "Export",
                                            ProfileAction::Export(id.clone()),
                                        ))
                                        .child(
                                            action(
                                                "delete-profile",
                                                i,
                                                "Delete",
                                                ProfileAction::Delete(id.clone()),
                                            )
                                            .ghost(),
                                        ),
                                )
                        }),
                );
        v_flex()
            .gap(px(12.))
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(action("create", 0, "Create", ProfileAction::Create).primary())
                    .child(action("import", 0, "Import", ProfileAction::Import))
                    .when_some(panel.success.as_ref(), |s, message| {
                        s.child(div().text_color(p.enabled).child(message.clone()))
                    }),
            )
            .child(self.modal_scroll(modal, list))
    }
}
