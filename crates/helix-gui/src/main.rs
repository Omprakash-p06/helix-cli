//! Helix desktop shell (`v2.2.0`).
//!
//! A GPUI workspace over `helix-core`: the same agent, model, and review
//! capabilities as the CLI, in a dockable three-pane window. Excluded from the
//! workspace `default-members` so CLI builds never pull the GPU stack.

#![recursion_limit = "256"]
#![deny(dead_code, unused_imports, unused_variables)]

use gpui_kit::*;

mod app;
mod panels;
mod state;
mod tokens;

#[cfg(test)]
mod ui_tests;

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| app::Workspace::new(window, cx))
            })
            .detach();
        });
}
