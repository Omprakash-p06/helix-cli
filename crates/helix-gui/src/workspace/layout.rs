use super::*;
fn layout_path() -> PathBuf {
    data_dir().join("gui_layout.json")
}

fn save_layout(state: DockAreaState) -> std::io::Result<()> {
    let path = layout_path();
    std::fs::create_dir_all(data_dir())?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&state)?)?;
    std::fs::rename(tmp, path)
}

fn load_layout() -> Option<DockAreaState> {
    let bytes = std::fs::read(layout_path()).ok()?;
    let layout = serde_json::from_slice::<DockAreaState>(&bytes).ok()?;
    (layout.version == Some(1) && layout.left_dock.is_some() && layout.right_dock.is_some())
        .then_some(layout)
}

pub(super) fn mount(
    chat: &Entity<ChatPanel>,
    sidebar: &Entity<SidebarPanel>,
    inspector: &Entity<InspectorPanel>,
    w: &mut Window,
    cx: &mut Context<HelixWorkspace>,
) -> Entity<DockArea> {
    let (dock, skin) = DockSkin::dock_area("helix-main-dock", Some(1), w, cx);
    skin.set_close_button_visible(false, cx);
    skin.set_toggle_button_visible(false, cx);
    let runtime = tokio::runtime::Handle::try_current().ok();
    let layout = runtime.as_ref().and_then(|_| load_layout());
    let [left, center, right] = crate::panels::handles(chat, sidebar, inspector, cx);
    for (name, panel) in [
        ("helix-sidebar", Arc::clone(&left)),
        ("helix-chat", Arc::clone(&center)),
        ("helix-inspector", Arc::clone(&right)),
    ] {
        register_panel(cx, name, move |_, _, _| Arc::clone(&panel));
    }
    dock.update(cx, |d, cx| {
        if let Some(layout) = layout
            && d.load(layout, w, cx).is_ok()
        {
            return;
        }
        d.set_center(DockLayout::tabs().panel_view(center, cx), w, cx);
        for (side, panel, width) in [
            (DockPlacement::Left, left, 240.),
            (DockPlacement::Right, right, 420.),
        ] {
            d.set_dock(side, DockLayout::tabs().panel_view(panel, cx), w, cx);
            d.set_dock_size(side, px(width), w, cx)
        }
    });

    if runtime.is_some() {
        cx.subscribe(&dock, |s, dock, event: &DockEvent, cx| {
            if matches!(event, DockEvent::LayoutChanged) {
                let state = dock.read(cx).dump(cx);
                let timer = cx.background_executor().timer(Duration::from_millis(180));
                s.save = Some(cx.background_spawn(async move {
                    timer.await;
                    if let Err(e) = save_layout(state) {
                        tracing::warn!("Layout save failed: {e}")
                    }
                }))
            }
        })
        .detach();
    }
    dock
}
