use gpui_kit::{component::WindowExt, *};

use super::LibraryBrowser;
use crate::{
    shortcuts::{Scope, ShortcutAction, format_shortcut_display},
    state::DetailTab,
};

impl LibraryBrowser {
    // An interceptor runs before the component keymap (which itself binds
    // Ctrl+F). It also works when the last focused editor has been removed.
    pub(super) fn register_shortcuts(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let id = window.window_handle().window_id();
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle().window_id() != id {
                return;
            }
            _ = view.update(cx, |view, cx| {
                if view.is_recording_shortcut() {
                    cx.stop_propagation();
                    window.prevent_default();
                    view.record_shortcut_keystroke(&event.keystroke, cx);
                    return;
                }
                if matches!(event.input_preference, InputPreference::CharacterInput) {
                    return;
                }
                let scope = match &view.modal {
                    None => Scope::Main,
                    Some(modal) if modal.is_settings() => Scope::Settings,
                    Some(_) => Scope::OtherModal,
                };
                // Escape is owned by the overlay, even if it was rebound.
                if scope != Scope::Main && event.keystroke.key == "escape" {
                    return;
                }
                let editing = window.has_focused_input(cx);
                if let Some(action) = ShortcutAction::matching(
                    &view.config.shortcuts,
                    &event.keystroke,
                    scope,
                    editing,
                ) {
                    cx.stop_propagation();
                    window.prevent_default();
                    view.run_shortcut(action, window, cx);
                }
            });
        })
    }

    pub(super) fn shortcut_tip(&self, action: ShortcutAction) -> String {
        format!(
            "{}  ·  {}",
            action.description(self.strings),
            format_shortcut_display(action.binding(&self.config.shortcuts))
        )
    }

    fn run_shortcut(
        &mut self,
        action: ShortcutAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ShortcutAction::*;
        match action {
            FocusSearch => self.search.update(cx, |input, cx| input.focus(window, cx)),
            Reload => self.reload(self.state.installation().cloned(), cx),
            SaveDraft if self.modal.is_some() => self.save_settings(cx),
            SaveDraft => match self.state.active_tab {
                DetailTab::Metadata => self.save_metadata(cx),
                DetailTab::LaunchMenu => self.save_launch(cx),
                _ => {}
            },
            OpenApply => self.open_apply(window, cx),
            OpenBackups => self.open_backups(window, cx),
            OpenProfiles => self.open_profiles(window, cx),
            OpenSettings => self.open_settings(window, cx),
            PrevApp | NextApp => {
                let mut entries = self.state.filtered_entries();
                let len = entries.len();
                let current =
                    entries.position(|item| Some(item.appid) == self.state.selected_appid);
                drop(entries);
                let Some(index) = action.neighbor(current, len) else {
                    return;
                };
                let Some(appid) = self.state.filtered_entries().nth(index).map(|e| e.appid) else {
                    return;
                };
                self.state.select_app(appid);
                self.reveal_selection();
                self.load_detail(cx);
                cx.notify();
            }
            _ => {
                if let Some(tab) = action.tab() {
                    self.show_tab(tab, cx);
                }
            }
        }
    }

    pub(super) fn show_tab(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        self.editors.feedback = None;
        self.state.select_tab(tab);
        self.prepare_tab();
        cx.notify();
    }
}
