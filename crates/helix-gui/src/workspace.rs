use crate::{
    actions::*,
    panels::{
        chat::{ChatPanel, Tray},
        inspector::InspectorPanel,
        sidebar::{SidebarEvent, SidebarPanel},
    },
    state::{
        telemetry_entity::{RuntimeBadge, TelemetryEntity},
        workspace_store::{WorkspaceRepo, load_recent_repos, save_recent_repos},
    },
    workspace_chrome,
};
use gpui_kit::{
    component::{
        ActiveTheme,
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
    badge: Entity<RuntimeBadge>,
    repos: Vec<Arc<WorkspaceRepo>>,
    active_repo: Arc<WorkspaceRepo>,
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

impl HelixWorkspace {
    pub fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = std::env::current_dir().unwrap_or_default();
        let repos: Vec<Arc<WorkspaceRepo>> = load_recent_repos(&root)
            .into_iter()
            .map(|p| Arc::new(WorkspaceRepo::light(p)))
            .collect();
        let active_repo = Arc::new(WorkspaceRepo::light(root));

        let telemetry = cx.new(|_| TelemetryEntity::default());
        let badge = cx.new(|cx| {
            cx.observe(&telemetry, |_, _, cx| cx.notify()).detach();
            RuntimeBadge(Entity::clone(&telemetry))
        });
        let (chat, sidebar, inspector) = crate::panels::create(
            Entity::clone(&telemetry),
            Arc::clone(&active_repo),
            repos.iter().map(Arc::clone).collect(),
            w,
            cx,
        );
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

        cx.subscribe_in(
            &sidebar,
            w,
            |this, _, event: &SidebarEvent, w, cx| match event {
                SidebarEvent::SelectRepo(path) => this.switch_workspace(path.to_path_buf(), w, cx),
                SidebarEvent::SelectThread { repo, index } => {
                    this.switch_workspace(repo.to_path_buf(), w, cx);
                    this.chat.update(cx, |c, cx| {
                        c.select_session(*index, cx);
                    });
                    this.sidebar.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
                SidebarEvent::NewThread(path) => {
                    this.switch_workspace(path.to_path_buf(), w, cx);
                    this.chat.update(cx, |c, cx| {
                        c.new_session_in(path.to_path_buf(), cx);
                    });
                    this.sidebar.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
            },
        )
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

            let initial_root = active_repo.root.to_path_buf();
            let repo_job = cx
                .background_spawn(async move { Arc::new(WorkspaceRepo::from_path(initial_root)) });
            cx.spawn(async move |this, cx| {
                let updated = repo_job.await;
                if let Err(err) = this.update(cx, |s, cx| s.apply_repo_metadata(updated, cx)) {
                    tracing::debug!("{err}");
                }
            })
            .detach();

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

        let title = format_window_title(&active_repo);
        w.set_window_title(&title);
        let input = Entity::clone(&chat.read(cx).input);
        input.update(cx, |s, cx| s.focus(w, cx));
        Self {
            dock,
            chat,
            sidebar,
            inspector,
            telemetry,
            badge,
            repos,
            active_repo,
            save: None,
            poll,
        }
    }

    fn apply_repo_metadata(&mut self, updated: Arc<WorkspaceRepo>, cx: &mut Context<Self>) {
        if let Some(slot) = self.repos.iter_mut().find(|r| r.root == updated.root) {
            *slot = Arc::clone(&updated);
        }
        if self.active_repo.root == updated.root {
            self.active_repo = Arc::clone(&updated);
            self.inspector
                .update(cx, |i, cx| i.update_repo_status(Arc::clone(&updated), cx));
            self.chat.update(cx, |c, cx| {
                c.repo = updated;
                cx.notify();
            });
        }
        let repos = self.repos.iter().map(Arc::clone).collect();
        let active_root = self.active_repo.root.to_path_buf();
        self.sidebar
            .update(cx, |s, cx| s.set_repos(repos, active_root, cx));
        cx.notify();
    }

    pub fn switch_workspace(&mut self, root: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        if !root.is_dir() {
            return;
        }
        let repo = self
            .repos
            .iter()
            .find(|r| r.root == root)
            .map(Arc::clone)
            .unwrap_or_else(|| Arc::new(WorkspaceRepo::light(root.to_path_buf())));
        if !self.repos.iter().any(|r| r.root == repo.root) {
            self.repos.insert(0, Arc::clone(&repo));
            self.repos.truncate(12);
            let paths: Vec<PathBuf> = self.repos.iter().map(|r| r.root.to_path_buf()).collect();
            cx.background_spawn(async move { save_recent_repos(&paths) })
                .detach();
        }
        self.active_repo = Arc::clone(&repo);
        w.set_window_title(&format_window_title(&self.active_repo));
        self.chat
            .update(cx, |c, cx| c.set_workspace(Arc::clone(&repo), w, cx));
        self.inspector
            .update(cx, |i, cx| i.set_workspace(Arc::clone(&repo), cx));
        let repos = self.repos.iter().map(Arc::clone).collect();
        let active_root = self.active_repo.root.to_path_buf();
        self.sidebar
            .update(cx, |s, cx| s.set_repos(repos, active_root, cx));
        let bg_root = repo.root.to_path_buf();
        let job = cx.background_spawn(async move { Arc::new(WorkspaceRepo::from_path(bg_root)) });
        cx.spawn(async move |this, cx| {
            let full = job.await;
            if let Err(err) = this.update(cx, |s, cx| s.apply_repo_metadata(full, cx)) {
                tracing::debug!("{err}");
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn open_workspace_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Repository".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
                && let Err(err) = this.update_in(cx, |s, w, cx| s.switch_workspace(path, w, cx))
            {
                tracing::debug!("Workspace switch skipped: {err}");
            }
        })
        .detach();
    }

    pub(crate) fn toggle(&self, side: DockPlacement, w: &mut Window, cx: &mut App) {
        self.dock.update(cx, |d, cx| d.toggle_dock(side, w, cx))
    }
}

fn format_window_title(repo: &WorkspaceRepo) -> String {
    if repo.branch.is_empty() {
        format!("Helix · {}", repo.name)
    } else {
        format!("Helix · {} ({})", repo.name, repo.branch)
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
        let repo_name = self.active_repo.name.to_owned();
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.background)
            .text_color(t.foreground)
            .font_family(t.font_family.to_owned())
            .on_action(cx.listener(|_, _: &Palette, w, cx| workspace_chrome::open_palette(w, cx)))
            .on_action(cx.listener(|s, _: &OpenWorkspace, w, cx| s.open_workspace_dialog(w, cx)))
            .on_action(cx.listener(|s, _: &NewThread, _, cx| {
                let root = s.active_repo.root.to_path_buf();
                s.chat.update(cx, |c, cx| {
                    c.new_session_in(root, cx);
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
            .on_action(cx.listener(|s, _: &Harness, w, cx| {
                s.chat.update(cx, |c, cx| c.toggle(Tray::Harness, w, cx))
            }))
            .on_action(cx.listener(|s, _: &Web, _, cx| s.chat.update(cx, |c, cx| c.cycle(cx))))
            .on_action(
                cx.listener(|s, _: &Tools, _, cx| s.chat.update(cx, |c, cx| c.cycle_tools(cx))),
            )
            .on_action(cx.listener(|s, _: &Wrap, w, cx| {
                s.inspector.update(cx, |i, cx| i.toggle_wrap(w, cx))
            }))
            .child(workspace_chrome::top_bar(
                repo_name,
                thread_title,
                Entity::clone(&self.badge),
                cx,
            ))
            .child(div().flex_1().min_h_0().child(Entity::clone(&self.dock)))
    }
}
