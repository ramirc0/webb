//! hubble shows promoter–promoter contacts as an interactive graph.
//!
//! Run it with the data folder as its argument, or without one to pick the folder.

mod camera;
mod graph_view;
mod viewer;

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    actions, px, size,
};
use gpui_component::{Root, Theme, ThemeMode};

use viewer::Viewer;

/// The family of the bundled UI and label font.
pub(crate) const UI_FONT: &str = "Hanken Grotesk";
const MONO_FONT: &str = "CommitMono";

const FONTS: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/HankenGrotesk-Regular.otf"),
    include_bytes!("../assets/fonts/HankenGrotesk-SemiBold.otf"),
    include_bytes!("../assets/fonts/CommitMono-400-Regular.otf"),
];

actions!(
    hubble,
    [
        /// Quits hubble.
        Quit
    ]
);

fn main() {
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_platform::application().run(move |cx: &mut App| {
        gpui_component::init(cx);
        apply_theme(cx);
        cx.bind_keys([KeyBinding::new("secondary-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1400.0), px(900.0)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("hubble".into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let viewer = cx.new(|cx| Viewer::new(folder, window, cx));
            cx.new(|cx| Root::new(viewer, window, cx))
        });
        if let Err(error) = opened {
            eprintln!("hubble: could not open a window: {error}");
            cx.quit();
        }
        cx.activate(true);
    });
}

/// Registers the bundled fonts and uses them in a dark theme, so text looks the same on every OS.
fn apply_theme(cx: &mut App) {
    let fonts = FONTS.iter().map(|font| Cow::Borrowed(*font)).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("hubble: the bundled fonts did not load: {error}");
    }
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.font_family = UI_FONT.into();
    theme.mono_font_family = MONO_FONT.into();
}
