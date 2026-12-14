use std::path::Path;

use gpui_kit::{
    component::{button::ButtonVariants, checkbox::Checkbox, h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};

use super::{LibraryBrowser, Modal, Panel};
use crate::{
    views::{
        forms::{TextField, button},
        prompt_file,
    },
    workflow::{ProfileAction, export_filename},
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
    suggested_name: String,
    picker: Option<Task<()>>,
    overwrite: bool,
}

impl LibraryBrowser {
    pub(in crate::views) fn open_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.loading.is_some() || self.modal.is_some() || self.state.library.is_none() {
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
        let suggested_name = match &action {
            Some(ProfileAction::Export(source)) => {
                let Some(library) = &self.state.library else {
                    return;
                };
                match library.workspace.profiles.load_profile(source) {
                    Ok(patches) => export_filename(source, &patches),
                    Err(err) => {
                        *error = Some(self.strings.error(&err));
                        cx.notify();
                        return;
                    }
                }
            }
            _ => self.strings.profile_file_hint.into(),
        };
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
                id: TextField::new(id, self.strings.profile_id, window, cx),
                name: TextField::new(name, self.strings.optional_name, window, cx),
                file: TextField::new("", suggested_name.clone(), window, cx),
                suggested_name,
                picker: None,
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

    fn browse_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal {
            panel: Panel::Profiles(manager),
            error,
            ..
        }) = &mut self.modal
        else {
            return;
        };
        let Some(form) = &mut manager.form else {
            return;
        };
        let s = self.strings;
        *error = None;
        let selection = match form.action {
            ProfileAction::Import => {
                cx.foreground_executor()
                    .spawn(prompt_file(s.import_profile, s, cx))
            }
            ProfileAction::Export(_) => {
                let value = form.file.value(cx);
                let path = Path::new(&value);
                let directory = path
                    .parent()
                    .filter(|path| path.is_absolute())
                    .map(Path::to_owned)
                    .or_else(std::env::home_dir)
                    .unwrap_or_default();
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&form.suggested_name);
                let picker = cx.prompt_for_new_path(&directory, Some(name));
                cx.foreground_executor().spawn(async move {
                    match picker.await {
                        Ok(Ok(path)) => Ok(path),
                        Ok(Err(error)) => Err(format!("{} {error}", s.browse_error)),
                        Err(_) => Err(s.browse_error.into()),
                    }
                })
            }
            _ => return,
        };
        // Closing or replacing this form drops its pending picker continuation.
        form.picker = Some(cx.spawn_in(window, async move |view, cx| {
            let result = selection.await;
            _ = view.update_in(cx, |view, window, cx| {
                let Some(Modal {
                    panel: Panel::Profiles(manager),
                    error,
                    ..
                }) = &mut view.modal
                else {
                    return;
                };
                let Some(form) = &mut manager.form else {
                    return;
                };
                match result {
                    Ok(Some(path)) => match path.into_os_string().into_string() {
                        Ok(value) => {
                            form.file =
                                TextField::new(value, form.suggested_name.clone(), window, cx)
                        }
                        Err(_) => *error = Some(s.path_encoding.into()),
                    },
                    Ok(None) => {}
                    Err(message) => *error = Some(message),
                }
                cx.notify();
            });
        }));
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
            ProfileAction::Switch(_) => self.strings.active_changed,
            ProfileAction::Create => self.strings.created,
            ProfileAction::Clone(_) => self.strings.cloned,
            ProfileAction::Rename(_) => self.strings.renamed,
            ProfileAction::Delete(_) => self.strings.deleted,
            ProfileAction::Import => self.strings.imported,
            ProfileAction::Export(_) => self.strings.exported,
        };
        let s = self.strings;
        self.modal_job(
            self.strings.updating,
            true,
            move || action.execute(s, &store, &id, &name, &file, overwrite),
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
        let title = self.strings.profile_prompt(action);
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
                            .child(form.id.labeled(self.strings.profile_id, p))
                            .when(*action != ProfileAction::Import, |s| {
                                s.child(form.name.labeled(self.strings.display_name, p))
                            }),
                    )
                },
            )
            .when(
                matches!(action, ProfileAction::Import | ProfileAction::Export(_)),
                |s| {
                    s.child(
                        div()
                            .text_color(p.secondary)
                            .text_size(px(13.))
                            .child(self.strings.bundle_hint),
                    )
                    .child(
                        h_flex()
                            .items_end()
                            .gap(px(10.))
                            .child(form.file.labeled(self.strings.profile_path, p))
                            .child(button("browse-profile", self.strings.browse).on_click(
                                cx.listener(|view, _, window, cx| view.browse_profile(window, cx)),
                            )),
                    )
                },
            )
            .when(*action == ProfileAction::Import, |s| {
                s.child(
                    Checkbox::new("overwrite")
                        .checked(form.overwrite)
                        .label(self.strings.overwrite)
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
                        button("submit-profile", action.title(self.strings))
                            .primary()
                            .on_click(cx.listener(|view, _, _, cx| view.submit_profile(cx))),
                    )
                    .child(
                        button("cancel-profile", self.strings.cancel).on_click(cx.listener(
                            |view, _, window, cx| {
                                view.profile_action(None, window, cx);
                            },
                        )),
                    ),
            )
    }

    pub(super) fn profile_panel(&self, modal: &Modal, panel: &Manager, cx: &Context<Self>) -> Div {
        let Some(library) = &self.state.library else {
            return div();
        };
        let p = self.palette;
        if let Some(form) = &panel.form {
            return self.modal_scroll(modal, self.profile_form(form, cx));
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
                                            s.child(
                                                div()
                                                    .text_color(p.enabled)
                                                    .child(self.strings.active),
                                            )
                                        })
                                        .child(div().flex_1())
                                        .child(format!(
                                            "{}  ·  {} {}",
                                            self.strings.app_count(summary.app_count),
                                            summary.enabled_app_count,
                                            self.strings.enabled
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
                                                    self.strings.switch,
                                                    ProfileAction::Switch(id.clone()),
                                                )
                                                .primary(),
                                            )
                                        })
                                        .child(action(
                                            "clone",
                                            i,
                                            self.strings.clone_profile,
                                            ProfileAction::Clone(id.clone()),
                                        ))
                                        .child(action(
                                            "rename",
                                            i,
                                            self.strings.rename,
                                            ProfileAction::Rename(id.clone()),
                                        ))
                                        .child(action(
                                            "export",
                                            i,
                                            self.strings.export,
                                            ProfileAction::Export(id.clone()),
                                        ))
                                        .child(
                                            action(
                                                "delete-profile",
                                                i,
                                                self.strings.delete,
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
                    .child(
                        action("create", 0, self.strings.create, ProfileAction::Create).primary(),
                    )
                    .child(action(
                        "import",
                        0,
                        self.strings.import,
                        ProfileAction::Import,
                    ))
                    .when_some(panel.success.as_ref(), |s, message| {
                        s.child(div().text_color(p.enabled).child(message.clone()))
                    }),
            )
            .child(self.modal_scroll(modal, list))
    }
}
