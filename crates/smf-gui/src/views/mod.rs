mod detail;
mod forms;
mod modals;
mod shortcuts;
mod sidebar;
mod top_bar;

use std::{path::PathBuf, sync::Arc, time::Duration};

use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::Button,
        h_flex,
        input::{InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    *,
};
use smf_core::{
    AppConfigState, ArtworkSlot, SteamInstallation, detect_running_steam_pids,
    discover_steam_installations,
};

use crate::{
    format::{VdfTree, vdf_tree},
    i18n::{Strings, tr},
    loader::{Options, load_profiles},
    state::{DetailTab, GuiState, Loading},
    theme::ThemePalette,
    workflow::ArtworkEdit,
};

fn prompt_file(
    prompt: &'static str,
    s: &'static Strings,
    cx: &App,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<> {
    prompt_path(prompt, false, s, cx)
}

fn prompt_path(
    prompt: &'static str,
    directory: bool,
    s: &'static Strings,
    cx: &App,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<> {
    let message = if directory {
        s.browse_directory_error
    } else {
        s.browse_error
    };
    let selection = cx.prompt_for_paths(PathPromptOptions {
        files: !directory,
        directories: directory,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    async move {
        match selection.await {
            Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
            Ok(Err(error)) => Err(format!("{message} {error}")),
            Err(_) => Err(message.into()),
        }
    }
}

pub struct LibraryBrowser {
    options: Options,
    state: GuiState,
    config: AppConfigState,
    strings: &'static Strings,
    _shortcuts: Subscription,
    palette: ThemePalette,
    search: Entity<InputState>,
    _search_events: Subscription,
    _process_watch: Task<()>,
    detail_task: Option<Task<()>>,
    picking_artwork: bool,
    picking_launch_path: bool,
    list_scroll: UniformListScrollHandle,
    detail_scroll: ScrollHandle,
    raw_scroll: UniformListScrollHandle,
    raw_tree: Option<VdfTree>,
    editors: forms::Editors,
    modal: Option<modals::Modal>,
    // GPUI's global cache otherwise keeps every decoded full-size hero until exit.
    artwork_cache: Entity<RetainAllImageCache>,
    icon_cache: Entity<RetainAllImageCache>,
}

impl LibraryBrowser {
    pub fn new(
        options: Options,
        config: AppConfigState,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let strings = tr(config.ui_language);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(strings.search_hint));
        let events = cx.subscribe(&search, |this: &mut Self, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value();
                this.filter(|state| state.set_query(&query), cx);
            }
        });

        let watch = cx.spawn(async |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let pids = cx
                    .background_spawn(async { detect_running_steam_pids() })
                    .await;
                if view
                    .update(cx, |view, cx| {
                        if view.state.steam_pids != pids {
                            if let Some(modal) = &mut view.modal {
                                modal.force = false;
                            }
                            view.state.steam_pids = pids;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        let mut view = Self {
            options,
            config,
            strings,
            _shortcuts: Self::register_shortcuts(window, cx),
            palette,
            search,
            state: GuiState::default(),
            _search_events: events,
            _process_watch: watch,
            detail_task: None,
            picking_artwork: false,
            picking_launch_path: false,
            list_scroll: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            raw_scroll: UniformListScrollHandle::new(),
            raw_tree: None,
            editors: forms::Editors::default(),
            modal: None,
            artwork_cache: RetainAllImageCache::new(cx),
            icon_cache: RetainAllImageCache::new(cx),
        };
        view.reload(None, cx);
        view
    }

    fn reload(&mut self, selected: Option<SteamInstallation>, cx: &mut Context<Self>) {
        if self.state.loading.is_some() {
            return;
        }
        self.state.start_loading(Loading::Scan);
        cx.notify();
        let options = self.options.clone();
        let scan = cx.background_spawn(async move {
            let mut installations = discover_steam_installations();
            let library = options.load(selected, &mut installations);
            (library, installations, detect_running_steam_pids())
        });
        cx.spawn(async move |view, cx| {
            let (result, installations, pids) = scan.await;
            _ = view.update(cx, |view, cx| {
                view.state.discovered_installations = installations;
                view.state.steam_pids = pids;
                match result {
                    Ok(snapshot) => {
                        view.icon_cache = RetainAllImageCache::new(cx);
                        view.state.set_library(snapshot);
                        view.reveal_selection();
                        view.load_detail(cx);
                    }
                    Err(err) => view.state.load_failed(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn switch_profile(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(library) = &self.state.library else {
            return;
        };
        if self.state.loading.is_some() || id == library.profiles.active_profile_id {
            return;
        }
        let workspace = library.workspace.clone();
        self.state.start_loading(Loading::SwitchProfile);
        cx.notify();
        let change = cx.background_spawn(async move {
            load_profiles(&workspace.profiles, Some(id))
                .map(|profiles| profiles.with_pending_apply(&workspace))
        });
        cx.spawn(async move |view, cx| {
            let result = change.await;
            _ = view.update(cx, |view, cx| {
                match result {
                    Ok(profiles) => {
                        view.state.set_profiles(profiles);
                        view.reveal_selection();
                        view.load_detail(cx);
                    }
                    Err(err) => view.state.load_failed(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reveal_selection(&self) {
        if let Some(index) = self
            .state
            .filtered_entries()
            .position(|e| Some(e.appid) == self.state.selected_appid)
        {
            self.list_scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    fn modify_artwork(&mut self, slot: ArtworkSlot, cx: &mut Context<Self>) {
        let (Some(library), Some(appid)) = (&self.state.library, self.state.selected_appid) else {
            return;
        };
        if self.picking_artwork || self.state.loading.is_some() || self.modal.is_some() {
            return;
        }
        self.picking_artwork = true;
        let patches = library.profiles.patches.clone();
        let picker = prompt_file(self.strings.choose_image, self.strings, cx);
        cx.spawn(async move |view, cx| {
            let selection = picker.await;
            _ = view.update(cx, |view, cx| {
                view.picking_artwork = false;
                // Never apply a delayed picker result to another app or profile.
                if view.state.selected_appid != Some(appid)
                    || view
                        .state
                        .library
                        .as_ref()
                        .is_none_or(|library| !Arc::ptr_eq(&patches, &library.profiles.patches))
                {
                    return;
                }
                match selection {
                    Ok(Some(path)) => view.edit_artwork(slot, ArtworkEdit::Set(path), cx),
                    Ok(None) => {}
                    Err(error) => {
                        view.editors.artwork_timer = None;
                        view.editors.artwork_feedback = Some(Err(error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn edit_artwork(&mut self, slot: ArtworkSlot, edit: ArtworkEdit, cx: &mut Context<Self>) {
        let (Some(library), Some(appid)) = (&self.state.library, self.state.selected_appid) else {
            return;
        };
        if self.picking_artwork || self.state.loading.is_some() || self.modal.is_some() {
            return;
        }
        let workspace = library.workspace.clone();
        let profiles = library.profiles.clone();
        let detail = self.state.selected_detail.clone();
        self.state.start_loading(Loading::Artwork);
        self.editors.artwork_timer = None;
        self.editors.artwork_feedback = None;
        cx.notify();
        let s = self.strings;
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_spawn(async move {
                    profiles.save_artwork(&workspace, appid, slot, edit, detail, s)
                })
                .await;
            _ = view.update(cx, |view, cx| {
                view.state.loading = None;
                cx.notify();
                match result {
                    Err(error) => {
                        if view.state.selected_appid == Some(appid) {
                            view.editors.artwork_feedback = Some(Err(error));
                        }
                    }
                    Ok((profiles, detail)) => {
                        let previous = view.state.selected_appid;
                        view.state.finish_artwork(profiles, detail);
                        view.reveal_selection();
                        if view.state.selected_appid != previous {
                            view.load_detail(cx);
                            return;
                        }
                        if view.state.selected_appid != Some(appid) {
                            return;
                        }
                        // Keep unrelated drafts and the scroll position while replacing the preview.
                        view.detail_task = None;
                        view.editors.artwork_feedback = Some(Ok(()));
                        view.editors.artwork_timer = Some(cx.spawn(async |view, cx| {
                            cx.background_executor().timer(Duration::from_secs(3)).await;
                            _ = view.update(cx, |view, cx| {
                                view.editors.artwork_feedback = None;
                                cx.notify();
                            });
                        }));
                    }
                }
            });
        })
        .detach();
    }

    fn filter(&mut self, update: impl FnOnce(&mut GuiState), cx: &mut Context<Self>) {
        let previous = self.state.selected_appid;
        update(&mut self.state);
        self.list_scroll
            .scroll_to_item_strict(0, ScrollStrategy::Top);
        if previous != self.state.selected_appid {
            self.load_detail(cx);
        }
        cx.notify();
    }

    fn load_detail(&mut self, cx: &mut Context<Self>) {
        self.editors = forms::Editors::default();
        // Dropping the old GPUI task cancels its continuation, including on a
        // profile reload where the AppID stays the same but its data changes.
        self.detail_task = None;
        self.detail_scroll.set_offset(Point::default());
        self.raw_scroll = UniformListScrollHandle::new();
        self.raw_tree = None;
        self.artwork_cache = RetainAllImageCache::new(cx);
        let (Some(library), Some(appid)) = (&self.state.library, self.state.selected_appid) else {
            return;
        };
        let workspace = library.workspace.clone();
        let patches = library.profiles.patches.clone();
        let read = cx.background_spawn(async move { workspace.load_app_detail(appid, &patches) });
        self.detail_task = Some(cx.spawn(async move |view, cx| {
            let result = read.await;
            _ = view.update(cx, |view, cx| {
                match result {
                    Ok(Some(detail)) => {
                        view.state.selected_detail = Some(detail);
                        view.prepare_tab();
                    }
                    Ok(None) => {
                        view.state.detail_error = Some(format!(
                            "{} {appid} · {}",
                            view.strings.app, view.strings.cache_missing
                        ))
                    }
                    Err(err) => view.state.detail_error = Some(view.strings.error(&err)),
                }
                cx.notify();
            });
        }));
    }

    fn prepare_tab(&mut self) {
        self.detail_scroll.set_offset(Point::default());
        if self.state.active_tab == DetailTab::RawVdf
            && self.raw_tree.is_none()
            && let Some(detail) = &self.state.selected_detail
        {
            self.raw_tree = Some(vdf_tree(&detail.effective_vdf));
        }
    }

    fn menu<T: Clone + 'static>(
        button: Button,
        choices: Vec<(String, T, bool)>,
        select: fn(&mut Self, T, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<T> {
        let view = cx.weak_entity();
        button
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true).max_h(px(340.));
                for (label, value, current) in &choices {
                    let view = view.clone();
                    let value = value.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(*current)
                            .on_click(move |_, _, cx| {
                                _ = view.update(cx, |view, cx| select(view, value.clone(), cx));
                            }),
                    );
                }
                menu
            })
    }
}

impl Render for LibraryBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_editors(window, cx);
        v_flex()
            .relative()
            .size_full()
            .bg(self.palette.content)
            .font_family(cx.theme().font_family.clone())
            .text_size(px(14.))
            .text_color(self.palette.text)
            .child(self.top_bar(window.viewport_size().width < px(1260.), cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(self.sidebar(cx))
                    .child(self.detail(cx)),
            )
            .children(self.overlay(cx))
    }
}

fn icon(name: IconName, color: Hsla, size: f32) -> Icon {
    Icon::new(name).with_size(px(size)).text_color(color)
}

fn dot(color: Hsla) -> Div {
    div().flex_shrink_0().size(px(7.)).rounded_full().bg(color)
}
