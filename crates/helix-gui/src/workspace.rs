use crate::{
    actions::*,
    panels::{
        chat::{ChatPanel, Tray},
        inspector::InspectorPanel,
        sidebar::SidebarPanel,
    },
    state::telemetry_entity::{RuntimeBadge, TelemetryEntity},
    theme::HelixTheme,
    widgets::button,
};
use gpui_kit::{
    component::{
        ActiveTheme, ThemeMode, WindowExt,
        command::{Command, CommandItem, CommandState},
        dock::{
            DockArea, DockAreaState, DockEvent, DockLayout, DockPlacement, DockSkin, register_panel,
        },
    },
    *,
};
use helix_core::{
    model_hub::{catalog::data_dir, detect_hardware},
    runtime::detect_existing_endpoint,
};
use std::{sync::Arc, time::Duration};
#[derive(Debug)]
pub struct HelixWorkspace {
    pub dock: Entity<DockArea>,
    pub chat: Entity<ChatPanel>,
    pub sidebar: Entity<SidebarPanel>,
    pub inspector: Entity<InspectorPanel>,
    pub telemetry: Entity<TelemetryEntity>,
    badge: Entity<RuntimeBadge>,
    title: String,
    save: Option<Task<()>>,
    poll: Option<Task<()>>,
}
fn layout_path() -> std::path::PathBuf {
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
impl HelixWorkspace {
    pub fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let telemetry = cx.new(|_| TelemetryEntity::default());
        let badge = cx.new(|cx| {
            cx.observe(&telemetry, |_, _, cx| cx.notify()).detach();
            RuntimeBadge(telemetry.clone())
        });
        let (chat, sidebar, inspector) = crate::panels::create(&telemetry, w, cx);
        let (dock, skin) = DockSkin::dock_area("helix-main-dock", Some(1), w, cx);
        skin.set_close_button_visible(false, cx);
        let runtime = tokio::runtime::Handle::try_current().ok();
        let layout = runtime.as_ref().and_then(|_| load_layout());
        let [left, center, right] = crate::panels::handles(&chat, &sidebar, &inspector, cx);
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
        let mut poll = None;
        if let Some(rt) = runtime {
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
            let target = telemetry.downgrade();
            poll = Some(cx.spawn(async move |_, cx| {
                loop {
                    let job = rt.spawn(async {
                        tokio::join!(
                            tokio::task::spawn_blocking(detect_hardware),
                            detect_existing_endpoint()
                        )
                    });
                    let Ok((Ok(hw), endpoint)) = job.await else {
                        break;
                    };
                    if target
                        .update(cx, |s, cx| {
                            s.profile = Some(hw);
                            s.endpoint = endpoint;
                            cx.notify()
                        })
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                }
            }));
        }
        let root = std::env::current_dir().unwrap_or_default();
        let branch = gix::discover(&root)
            .ok()
            .and_then(|r| {
                r.head_name()
                    .ok()
                    .flatten()
                    .map(|n| n.shorten().to_string())
            })
            .unwrap_or_default();
        let title = format!("helix · {}  {branch}", root.display());
        w.set_window_title(&title);
        let input = chat.read(cx).input.clone();
        input.update(cx, |s, cx| s.focus(w, cx));
        Self {
            dock,
            chat,
            sidebar,
            inspector,
            telemetry,
            badge,
            title,
            save: None,
            poll,
        }
    }
    fn toggle(&self, side: DockPlacement, w: &mut Window, cx: &mut App) {
        self.dock.update(cx, |d, cx| d.toggle_dock(side, w, cx))
    }
    fn palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|cx| CommandState::new(w, cx));
        w.open_dialog(cx, move |dialog, _, _| {
            dialog.title("Workspace commands").child(
                Command::new(&state)
                    .aria_label("Workspace commands")
                    .placeholder("Find a command")
                    .items(
                        [
                            "Select model",
                            "Select harness",
                            "Cycle web research",
                            "Toggle inspector",
                            "Toggle repository",
                            "Wrap lines",
                        ]
                        .map(|label| CommandItem::new().label(label)),
                    )
                    .on_confirm(|index, w, cx| {
                        w.close_dialog(cx);
                        let action: Box<dyn Action> = match index.row {
                            0 => Box::new(Models),
                            1 => Box::new(Harness),
                            2 => Box::new(Web),
                            3 => Box::new(crate::actions::Inspector),
                            4 => Box::new(Sidebar),
                            _ => Box::new(Wrap),
                        };
                        w.dispatch_action(action, cx);
                    }),
            )
        });
    }
}
impl Drop for HelixWorkspace {
    fn drop(&mut self) {
        self.poll.take();
    }
}
impl Render for HelixWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.background)
            .text_color(t.foreground)
            .font_family(t.font_family.clone())
            .on_action(cx.listener(|s, _: &Palette, w, cx| s.palette(w, cx)))
            .on_action(cx.listener(|s, _: &crate::actions::Inspector, w, cx| {
                s.toggle(DockPlacement::Right, w, cx)
            }))
            .on_action(cx.listener(|s, _: &RevealInspector, w, cx| {
                if !s.dock.read(cx).is_dock_open(DockPlacement::Right) {
                    s.toggle(DockPlacement::Right, w, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &Sidebar, w, cx| s.toggle(DockPlacement::Left, w, cx)))
            .on_action(cx.listener(|s, _: &Models, w, cx| {
                s.chat.update(cx, |c, cx| c.toggle(Tray::Models, w, cx))
            }))
            .on_action(cx.listener(|s, _: &Harness, w, cx| {
                s.chat.update(cx, |c, cx| c.toggle(Tray::Harness, w, cx))
            }))
            .on_action(cx.listener(|s, _: &Web, _, cx| s.chat.update(cx, |c, cx| c.cycle(cx))))
            .on_action(cx.listener(|s, _: &Wrap, w, cx| {
                s.inspector.update(cx, |i, cx| i.toggle_wrap(w, cx))
            }))
            .child(
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        button("sidebar", "Repository").on_click(
                            cx.listener(|s, _, w, cx| s.toggle(DockPlacement::Left, w, cx)),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(self.title.clone()),
                    )
                    .child(self.badge.clone())
                    .child(
                        button("commands", "Commands")
                            .on_click(cx.listener(|s, _, w, cx| s.palette(w, cx))),
                    )
                    .child(
                        button("theme", if t.is_dark() { "Light" } else { "Dark" }).on_click(
                            |_, _, cx| {
                                HelixTheme::apply(
                                    if cx.theme().is_dark() {
                                        ThemeMode::Light
                                    } else {
                                        ThemeMode::Dark
                                    },
                                    cx,
                                )
                            },
                        ),
                    )
                    .child(button("inspector", "Inspector").on_click(
                        cx.listener(|s, _, w, cx| s.toggle(DockPlacement::Right, w, cx)),
                    )),
            )
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
    }
}
