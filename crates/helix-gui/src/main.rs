use gpui_kit::*;
use helix_gui::{actions, theme, workspace::HelixWorkspace};

fn main() -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _guard = runtime.enter();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            theme::apply_helix_dark(cx);
            actions::bind(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1320.), px(840.)),
                    cx,
                ))),
                window_background: if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                    WindowBackgroundAppearance::Blurred
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| HelixWorkspace::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}
