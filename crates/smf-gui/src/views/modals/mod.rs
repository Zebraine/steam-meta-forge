mod apply;
mod backups;
mod profiles;
mod settings;

use gpui_kit::{
    component::{
        Disableable, FocusTrapElement, IconName, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        input::Escape,
        scroll::ScrollableElement,
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};

use super::{LibraryBrowser, icon};

enum Panel {
    Apply(apply::Apply),
    Backups(backups::Backups),
    Profiles(profiles::Manager),
    Settings(Box<settings::Settings>),
}

pub(super) struct Modal {
    panel: Panel,
    focus: FocusHandle,
    _focus_lost: Subscription,
    previous: Option<FocusHandle>,
    scroll: ScrollHandle,
    progress: Option<&'static str>,
    writing: bool,
    task: Option<Task<()>>,
    error: Option<String>,
    pub(super) force: bool,
}

impl Modal {
    pub(super) fn is_settings(&self) -> bool {
        matches!(self.panel, Panel::Settings(_))
    }
}

impl LibraryBrowser {
    fn show_modal(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        let previous = window.focused(cx);
        window.focus(&focus, cx);
        // Switching from an input form to a spinner removes the focused
        // control. Keep Escape and Tab routed to the still-open dialog.
        let focus_lost = cx.on_focus_lost(window, |view, window, cx| {
            if let Some(modal) = &view.modal
                && modal.focus.is_rendered(window)
            {
                window.focus(&modal.focus, cx);
            }
        });
        self.modal = Some(Modal {
            panel,
            focus,
            _focus_lost: focus_lost,
            previous,
            scroll: ScrollHandle::new(),
            progress: None,
            writing: false,
            task: None,
            error: None,
            force: false,
        });
        cx.notify();
    }

    fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.as_ref().is_some_and(|m| m.writing) {
            return;
        }
        if let Some(modal) = self.modal.take() {
            if modal.is_settings() {
                self.restore_interface(window, cx);
            }
            if let Some(previous) = modal.previous {
                window.focus(&previous, cx);
            }
        }
        cx.notify();
    }

    // A closed read-only dialog drops the continuation. Writes keep their
    // dialog open until the report is available and the refresh is started.
    fn modal_job<T: Send + 'static>(
        &mut self,
        progress: &'static str,
        writing: bool,
        job: impl FnOnce() -> Result<T, String> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = &mut self.modal else { return };
        if modal.progress.is_some() {
            return;
        }
        modal.progress = Some(progress);
        modal.writing = writing;
        modal.error = None;
        let task = cx.background_spawn(async move { job() });
        modal.task = Some(cx.spawn(async move |view, cx| {
            let result = task.await;
            _ = view.update(cx, |view, cx| {
                let Some(modal) = &mut view.modal else { return };
                modal.writing = false;
                modal.progress = None;
                modal.scroll.set_offset(Point::default());
                match result {
                    Ok(value) => finish(view, value, cx),
                    Err(error) => modal.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn steam_warning(
        &self,
        modal: &Modal,
        force_label: &'static str,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let p = self.palette;
        let pids = &self.state.steam_pids;
        if pids.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .gap(px(8.))
                .p(px(12.))
                .bg(p.warning.opacity(0.12))
                .rounded(px(5.))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .text_color(p.warning)
                        .child(icon(IconName::CircleAlert, p.warning, 18.))
                        .child(self.strings.warning_running(pids.len())),
                )
                .child(
                    Checkbox::new("force")
                        .checked(modal.force)
                        .label(force_label)
                        .on_click(cx.listener(|view, checked: &bool, _, cx| {
                            if let Some(modal) = &mut view.modal {
                                modal.force = *checked;
                                cx.notify();
                            }
                        })),
                ),
        )
    }

    fn modal_scroll(&self, modal: &Modal, body: Div) -> Div {
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(
                div()
                    .id("dialog-content")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&modal.scroll)
                    .child(body.pr(px(12.))),
            )
            .vertical_scrollbar(&modal.scroll)
    }

    pub(super) fn overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let modal = self.modal.as_ref()?;
        let p = self.palette;
        let s = self.strings;
        let title = match modal.panel {
            Panel::Settings(_) => s.settings,
            Panel::Apply(_) => s.apply_changes,
            Panel::Backups(_) => s.backups_restore,
            Panel::Profiles(_) => s.manage_profiles,
        };
        let header = h_flex()
            .flex_shrink_0()
            .bg(p.panel)
            .h(px(54.))
            .px(px(18.))
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().flex_1())
            .child(
                Button::new("close-modal")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip(s.close)
                    .disabled(modal.writing)
                    .on_click(cx.listener(|view, _, window, cx| view.close_modal(window, cx))),
            );
        let content = if let Some(message) = modal.progress {
            h_flex()
                .flex_1()
                .justify_center()
                .gap(px(12.))
                .child(Spinner::new())
                .child(message)
        } else {
            match &modal.panel {
                Panel::Apply(panel) => self.apply_panel(modal, panel, cx),
                Panel::Backups(panel) => self.backup_panel(modal, panel, cx),
                Panel::Profiles(panel) => self.profile_panel(modal, panel, cx),
                Panel::Settings(panel) => self.settings_panel(modal, panel, cx),
            }
        };
        let card = v_flex()
            .w(relative(0.86))
            .max_w(px(940.))
            .h(relative(0.86))
            .max_h(px(800.))
            .bg(p.content)
            .border_1()
            .border_color(p.border)
            .rounded(px(9.))
            .shadow_xl()
            .overflow_hidden()
            .child(header)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(12.))
                    .p(px(20.))
                    .when_some(modal.error.as_ref(), |s, message| {
                        s.child(
                            div()
                                .p(px(10.))
                                .rounded(px(4.))
                                .bg(p.error.opacity(0.16))
                                .text_color(p.warning)
                                .child(message.clone()),
                        )
                    })
                    .child(content),
            );
        Some(
            v_flex()
                .absolute()
                .inset_0()
                .size_full()
                .items_center()
                .justify_center()
                .bg(p.overlay())
                .occlude()
                .id("dialog-host")
                .role(Role::Dialog)
                .aria_label(title)
                .a11y_synthetic_children(|builder| builder.parent_node().set_modal())
                .focus_trap("modal-focus", &modal.focus)
                .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                    // Recording may have already consumed Escape in the window interceptor.
                    if event.keystroke.key == "escape" && !window.default_prevented() {
                        cx.stop_propagation();
                        view.close_modal(window, cx);
                    }
                }))
                .capture_action(cx.listener(|view, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    if !window.default_prevented() && !view.is_recording_shortcut() {
                        view.close_modal(window, cx);
                    }
                }))
                .child(card)
                .into_any_element(),
        )
    }
}
