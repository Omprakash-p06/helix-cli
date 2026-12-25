#![forbid(unsafe_code)]
use rune::{AppSpec, Cx, El, KeyEvent, Tx};
struct App {
    offline: bool,
}
fn view(app: &App, _: &mut Cx<App>) -> El {
    rune::col()
        .w_full()
        .h_full()
        .center()
        .child(rune::text(if app.offline {
            "Helix (offline)"
        } else {
            "Helix"
        }))
}
fn poll(_: &mut App, _: f64, _: &mut Tx) -> bool {
    false
}
fn on_key(_: &mut App, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
pub fn run_native() {
    let spec = AppSpec {
        fonts: &[],
        families: ("Inter", "IBM Plex Mono"),
        scenes: &[],
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new(
            "Helix",
            (1280., 800.),
            || App {
                offline: helix_core::network::offline(),
            },
            view,
        )
    };
    rune::App::new(spec)
        .ambient_fps(60.)
        .unfocused_fps(30.)
        .run();
}
