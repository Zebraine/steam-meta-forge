mod editor;
mod format;
mod i18n;
mod loader;
mod shortcuts;
mod state;
mod theme;
mod views;
mod workflow;

use clap::Parser;
use gpui_kit::{
    AppContext, Bounds, TaskExt, WindowBounds, WindowOptions, assets::Assets, px, size,
};

use crate::{loader::Options, theme::ThemePalette, views::LibraryBrowser};

const TITLE: &str = "Steam Meta Forge";

fn main() {
    let options = Options::parse();
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        gpui_kit::init(cx);
        // A corrupt or inaccessible file is reported by the library loader.
        // Keep Settings accessible without ever overwriting invalid state.
        let config = options.load_settings().unwrap_or_default();
        gpui_kit::component::set_locale(config.ui_language.code());
        let palette = ThemePalette::from_settings(&config.theme);
        palette.install(cx);
        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(960.), px(600.))),
            ..Default::default()
        };
        gpui_kit::open_window(window, cx, move |window, cx| {
            window.set_window_title(TITLE);
            cx.new(|cx| LibraryBrowser::new(options, config, palette, window, cx))
        })
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
