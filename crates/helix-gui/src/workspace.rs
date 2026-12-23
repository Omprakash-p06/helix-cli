use crate::{
    actions::*,
    panels::{
        chat::{ChatPanel, Tray},
        inspector::InspectorPanel,
        sidebar::{SidebarEvent, SidebarPanel},
    },
    state::{
        telemetry_entity::{RuntimeBadge, TelemetryEntity},
        workspace_store::{WorkspaceEvent, WorkspaceRepo, WorkspaceStore},
    },
    theme::HelixTheme,
    widgets::{button, icon_button},
};
use gpui_kit::{
    component::{
        ActiveTheme, IconName, ThemeMode, WindowExt,
        command::{Command, CommandItem, CommandState},
        dock::{
            DockArea, DockAreaState, DockEvent, DockLayout, DockPlacement, DockSkin, register_panel,
        },
    },
    *,
};
use helix_core::{
    model_hub::{catalog::data_dir, detect_hardware},
    runtime::{
        LLAMA_SERVER_BIN, detect_existing_endpoint, discover_sidecar_model, find_runtime_binary,
    },
};
use std::{path::PathBuf, sync::Arc, time::Duration};

#[derive(Debug)]
pub struct HelixWorkspace {
    pub dock: Entity<DockArea>,
    pub chat: Entity<ChatPanel>,
    pub sidebar: Entity<SidebarPanel>,
    pub inspector: Entity<InspectorPanel>,
    pub telemetry: Entity<TelemetryEntity>,
    pub workspace: Entity<WorkspaceStore>,
    badge: Entity<RuntimeBadge>,
    save: Option<Task<()>>,
    poll: Option<Task<()>>,
}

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

fn window_title(repo: &WorkspaceRepo) -> String {
    if repo.branch.is_empty() {
        format!("Helix · {}", repo.name)
    } else {
        format!("Helix · {} ({})", repo.name, repo.branch)
    }
}

impl HelixWorkspace {
    pub fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = std::env::current_dir().unwrap_or_default();
        let workspace = cx.new(|_| WorkspaceStore::new(&root));
        let telemetry = cx.new(|_| TelemetryEntity::default());
        let badge = cx.new(|cx| {
            cx.observe(&telemetry, |_, _, cx| cx.notify()).detach();
            RuntimeBadge(telemetry.clone())
        });
        let (chat, sidebar, inspector) = crate::panels::create(&telemetry, &workspace, w, cx);
        let (dock, skin) = DockSkin::dock_area("helix-main-dock", Some(1), w, cx);
        skin.set_close_button_visible(false, cx);
        skin.set_toggle_button_visible(false, cx);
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

        cx.subscribe_in(&workspace, w, |_, store, _: &WorkspaceEvent, w, cx| {
            w.set_window_title(&window_title(store.read(cx).active()));
            cx.notify();
        })
        .detach();

        cx.subscribe_in(&sidebar, w, |this, _, event: &SidebarEvent, _, cx| {
            match *event {
                SidebarEvent::SelectRepo(repo) => {
                    this.workspace.update(cx, |s, cx| s.switch_index(repo, cx));
                }
                SidebarEvent::SelectThread { repo, index } => {
                    this.workspace.update(cx, |s, cx| s.switch_index(repo, cx));
                    this.chat.update(cx, |c, cx| {
                        c.select_session(index, cx);
                    });
                    this.sidebar.update(cx, |_, cx| cx.notify());
                }
                SidebarEvent::NewThread(repo) => {
                    this.workspace.update(cx, |s, cx| s.switch_index(repo, cx));
                    let root = this.workspace.read(cx).active().root.to_path_buf();
                    this.chat.update(cx, |c, cx| {
                        c.new_session_in(&root, cx);
                    });
                    this.sidebar.update(cx, |_, cx| cx.notify());
                }
            }
            cx.notify();
        })
        .detach();

        let sidebar_sync = sidebar.downgrade();
        cx.observe(&chat, move |_, _, cx| {
            if let Some(sb) = sidebar_sync.upgrade() {
                sb.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        })
        .detach();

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

            workspace.update(cx, |s, cx| s.refresh_active(cx));

            let chat_auto = chat.downgrade();
            let rt_auto = rt.to_owned();
            cx.spawn(async move |_, cx| {
                let existing = rt_auto
                    .spawn(detect_existing_endpoint())
                    .await
                    .ok()
                    .flatten();
                if existing.is_none()
                    && find_runtime_binary(LLAMA_SERVER_BIN).is_some()
                    && let Some(model_path) = discover_sidecar_model()
                    && let Err(err) = chat_auto.update(cx, |c, cx| {
                        c.start_local_model(model_path, cx);
                    })
                {
                    tracing::debug!("Auto-start skipped: {err}");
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

        w.set_window_title(&window_title(workspace.read(cx).active()));
        let input = chat.read(cx).input.clone();
        input.update(cx, |s, cx| s.focus(w, cx));
        Self {
            dock,
            chat,
            sidebar,
            inspector,
            telemetry,
            workspace,
            badge,
            save: None,
            poll,
        }
    }

    fn open_workspace_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Repository".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
                && let Err(err) = this.update(cx, |s, cx| {
                    s.workspace.update(cx, |ws, cx| ws.switch(path, cx));
                })
            {
                tracing::debug!("Workspace switch skipped: {err}");
            }
        })
        .detach();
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
                            "Open repository",
                            "New thread",
                            "Select local model",
                            "Cycle tools mode",
                            "Cycle web research",
                            "Toggle inspector",
                            "Toggle sidebar",
                            "Wrap lines",
                        ]
                        .map(|label| CommandItem::new().label(label)),
                    )
                    .on_confirm(|index, w, cx| {
                        w.close_dialog(cx);
                        let action: Box<dyn Action> = match index.row {
                            0 => Box::new(OpenWorkspace),
                            1 => Box::new(NewThread),
                            2 => Box::new(Models),
                            3 => Box::new(Tools),
                            4 => Box::new(Web),
                            5 => Box::new(crate::actions::Inspector),
                            6 => Box::new(Sidebar),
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
        let thread_title = self.chat.read(cx).active_thread_title();
        let repo_name = self.workspace.read(cx).active().name.clone();
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.background)
            .text_color(t.foreground)
            .font_family(t.font_family.to_owned())
            .on_action(cx.listener(|s, _: &Palette, w, cx| s.palette(w, cx)))
            .on_action(cx.listener(|s, _: &OpenWorkspace, w, cx| s.open_workspace_dialog(w, cx)))
            .on_action(cx.listener(|s, _: &NewThread, _, cx| {
                let root = s.workspace.read(cx).active().root.to_path_buf();
                s.chat.update(cx, |c, cx| {
                    c.new_session_in(&root, cx);
                });
                s.sidebar.update(cx, |_, cx| cx.notify());
                cx.notify();
            }))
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
            .on_action(cx.listener(|s, _: &Web, _, cx| s.chat.update(cx, |c, cx| c.cycle(cx))))
            .on_action(
                cx.listener(|s, _: &Tools, _, cx| s.chat.update(cx, |c, cx| c.cycle_tools(cx))),
            )
            .on_action(cx.listener(|s, _: &Wrap, w, cx| {
                s.inspector.update(cx, |i, cx| i.toggle_wrap(w, cx))
            }))
            .child(
                div()
                    .h_10()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .bg(t.secondary)
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        icon_button("sidebar", IconName::PanelLeft, "Toggle sidebar").on_click(
                            cx.listener(|s, _, w, cx| s.toggle(DockPlacement::Left, w, cx)),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_1()
                            .min_w_0()
                            .child(
                                button("open-repo-top", repo_name)
                                    .icon(IconName::FolderOpen)
                                    .on_click(
                                        cx.listener(|s, _, w, cx| s.open_workspace_dialog(w, cx)),
                                    ),
                            )
                            .child(div().text_xs().text_color(t.muted_foreground).child("/"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.foreground)
                                    .truncate()
                                    .child(thread_title),
                            ),
                    )
                    .child(self.badge.clone())
                    .child(
                        icon_button("commands", IconName::SquareTerminal, "Commands")
                            .on_click(cx.listener(|s, _, w, cx| s.palette(w, cx))),
                    )
                    .child(
                        icon_button(
                            "theme",
                            if t.is_dark() {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            },
                            if t.is_dark() {
                                "Switch to light mode"
                            } else {
                                "Switch to AMOLED dark mode"
                            },
                        )
                        .on_click(|_, _, cx| {
                            HelixTheme::apply(
                                if cx.theme().is_dark() {
                                    ThemeMode::Light
                                } else {
                                    ThemeMode::Dark
                                },
                                cx,
                            )
                        }),
                    )
                    .child(
                        icon_button("inspector", IconName::PanelRight, "Toggle inspector")
                            .on_click(
                                cx.listener(|s, _, w, cx| s.toggle(DockPlacement::Right, w, cx)),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
    }
}
