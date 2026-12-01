//! webb shows promoter–promoter contacts as an interactive graph.
//!
//! Run it with the data folder as its argument, or without one to pick the folder.

mod camera;
mod graph_view;
mod physics_panel;
mod promoter_panel;
mod top_bar;
mod viewer;

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::{
    App, AppContext as _, AssetSource, Bounds, KeyBinding, TitlebarOptions, WindowBounds,
    WindowOptions, actions, px, size,
};
use gpui_component::{Root, Theme, ThemeMode};

use graph_view::{ClearSelection, GoBack};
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
    webb,
    [
        /// Quits webb.
        Quit
    ]
);

fn main() {
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_platform::application()
        .with_assets(icons())
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            apply_theme(cx);
            cx.bind_keys([
                quit_binding(cx),
                KeyBinding::new("escape", ClearSelection, Some("GraphView")),
                KeyBinding::new("backspace", GoBack, Some("GraphView")),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let opened = cx.open_window(window_options(cx), |window, cx| {
                let viewer = cx.new(|cx| Viewer::new(folder, window, cx));
                cx.new(|cx| Root::new(viewer, window, cx))
            });
            if let Err(error) = opened {
                eprintln!("webb: could not open a window: {error}");
                cx.quit();
            }
            cx.activate(true);
        });
}

/// Registers the bundled fonts and uses them in a dark theme, so text looks the same on every OS.
fn apply_theme(cx: &mut App) {
    let fonts = FONTS.iter().map(|font| Cow::Borrowed(*font)).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("webb: the bundled fonts did not load: {error}");
    }
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.font_family = UI_FONT.into();
    theme.mono_font_family = MONO_FONT.into();
}

/// The SVG icons gpui-component draws, such as the dropdown chevrons.
fn icons() -> impl AssetSource {
    gpui_kit_assets::Assets
}

fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.0), px(900.0)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("webb".into()),
            ..TitlebarOptions::default()
        }),
        app_id: Some("webb".into()),
        ..WindowOptions::default()
    }
}

/// Binds Quit to Cmd-Q on macOS and Ctrl-Q elsewhere.
///
/// `KeyBinding::new` cannot resolve `secondary-`, which depends on the host OS.
fn quit_binding(cx: &App) -> KeyBinding {
    KeyBinding::load("secondary-q", Box::new(Quit), None, false, None, cx)
        .expect("secondary-q is a valid keystroke")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_include_the_dropdown_chevron() {
        let chevron = icons().load("icons/chevron-down.svg").unwrap_or(None);
        assert!(chevron.is_some());
    }

    #[gpui::test]
    fn the_window_names_its_app(cx: &mut gpui::TestAppContext) {
        let options = cx.update(|cx| window_options(cx));
        assert_eq!(options.app_id.as_deref(), Some("webb"));
    }

    #[gpui::test]
    fn quit_binding_parses_the_secondary_modifier(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            quit_binding(cx);
        });
    }
}
