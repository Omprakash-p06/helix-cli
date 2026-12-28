use crate::{
    actions::*,
    bridge::{self, RuntimeUiEvent, ToolsMode, Turn},
    panels::inspector::InspectorPanel,
    state::{
        stream_entity::{ActiveStreamEntity, Delta},
        telemetry_entity::TelemetryEntity,
        transcript_store::{ThreadSession, TranscriptStore},
        workspace_store::{WorkspaceEvent, WorkspaceStore},
    },
    widgets::{
        button,
        model_tray::{self, ModelTray},
        research_banner::WebMode,
        tool_card::{ToolCard, ToolState},
    },
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::{
    base::{Presence, Transition},
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonRounded, ButtonVariants},
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement,
    },
    prelude::FluentBuilder,
    *,
};
use helix_core::runtime::{
    LLAMA_SERVER_BIN, LlamaServer, discover_sidecar_model, find_runtime_binary,
    install_llama_server,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tray {
    Models,
}

#[derive(Debug)]
pub struct ThreadRow {
    pub index: usize,
    pub title: String,
    pub age: String,
    pub selected: bool,
}

pub struct ChatPanel {
    focus: FocusHandle,
    pub input: Entity<InputState>,
    pub stream: Entity<ActiveStreamEntity>,
    pub telemetry: Entity<TelemetryEntity>,
    pub inspector: Entity<InspectorPanel>,
    pub workspace: Entity<WorkspaceStore>,
    pub models: Entity<ModelTray>,
    pub tray: Option<Tray>,
    pub model: String,
    pub tools: ToolsMode,
    pub status: String,
    pub auto_scroll: bool,
    pub cards: Vec<Entity<ToolCard>>,
    web: WebMode,
    scroll: ScrollHandle,
    cancel: Option<CancellationToken>,
    server: Option<LlamaServer>,
    sessions: Vec<ThreadSession>,
    session: usize,
}
panel!(ChatPanel, "helix-chat", "Conversation");

fn default_model_name() -> String {
    if let Ok(name) = std::env::var("HELIX_MODEL_NAME")
        && !name.trim().is_empty()
    {
        return name;
    }
    if let Some(path) = discover_sidecar_model()
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        return stem.to_string();
    }
    "Select model".into()
}

fn placeholder_for(repo_name: &str) -> String {
    format!("Ask about {repo_name} or /models…")
}

impl ChatPanel {
    pub fn new(
        telemetry: &Entity<TelemetryEntity>,
        inspector: &Entity<InspectorPanel>,
        workspace: &Entity<WorkspaceStore>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (root, placeholder) = {
            let repo = workspace.read(cx).active();
            (repo.root.to_path_buf(), placeholder_for(&repo.name))
        };
        let input = cx.new(|cx| InputState::new(w, cx).placeholder(placeholder));
        cx.subscribe_in(&input, w, |s, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                s.submit(w, cx)
            }
        })
        .detach();
        cx.subscribe_in(
            workspace,
            w,
            |s, _, event: &WorkspaceEvent, w, cx| match event {
                WorkspaceEvent::Switched => s.follow_workspace(w, cx),
                WorkspaceEvent::Refreshed => cx.notify(),
            },
        )
        .detach();
        let owner = cx.weak_entity();
        Self {
            focus: cx.focus_handle(),
            input,
            stream: cx.new(|_| ActiveStreamEntity::new(inspector)),
            inspector: inspector.clone(),
            telemetry: telemetry.clone(),
            workspace: workspace.clone(),
            models: cx.new(|cx| ModelTray::new(owner, w, cx)),
            tray: None,
            model: default_model_name(),
            tools: ToolsMode::Auto,
            status: String::new(),
            auto_scroll: true,
            cards: Vec::new(),
            web: WebMode::Off,
            scroll: ScrollHandle::new(),
            cancel: None,
            server: None,
            sessions: vec![ThreadSession::new(root)],
            session: 0,
        }
    }

    pub fn history(&self) -> &TranscriptStore {
        &self.sessions[self.session].history
    }

    pub fn history_mut(&mut self) -> &mut TranscriptStore {
        &mut self.sessions[self.session].history
    }

    pub fn short_model_name(&self) -> &str {
        self.model.rsplit('/').next().unwrap_or(&self.model)
    }

    pub fn active_thread_title(&self) -> String {
        self.history().title()
    }

    pub fn thread_rows(&self, root: &Path) -> Vec<ThreadRow> {
        self.sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.workspace_root == root)
            .map(|(index, s)| ThreadRow {
                index,
                title: s.history.title(),
                age: s.age_label(),
                selected: index == self.session,
            })
            .collect()
    }

    fn follow_workspace(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (root, placeholder) = {
            let repo = self.workspace.read(cx).active();
            (repo.root.to_path_buf(), placeholder_for(&repo.name))
        };
        self.input
            .update(cx, |s, cx| s.set_placeholder(placeholder, w, cx));
        if self.sessions[self.session].workspace_root != root {
            match self.sessions.iter().rposition(|s| s.workspace_root == root) {
                Some(index) => {
                    self.select_session(index, cx);
                }
                None => {
                    self.new_session_in(&root, cx);
                }
            }
        }
        cx.notify();
    }

    pub fn new_session_in(&mut self, root: &Path, cx: &mut Context<Self>) -> bool {
        if self.cancel.is_some() {
            self.status = "Stop the current response before creating a new thread.".into();
            cx.notify();
            return false;
        }
        self.sessions.push(ThreadSession::new(root.to_path_buf()));
        self.session = self.sessions.len() - 1;
        self.cards.clear();
        self.status.clear();
        self.jump(cx);
        true
    }

    pub fn select_session(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.cancel.is_some() {
            self.status = "Stop the current response before switching threads.".into();
            cx.notify();
            return false;
        }
        if index >= self.sessions.len() {
            return false;
        }
        if index != self.session {
            self.session = index;
            self.cards.clear();
            self.status.clear();
            self.jump(cx);
        }
        true
    }

    pub fn start_local_model(&mut self, model_path: PathBuf, cx: &mut Context<Self>) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        self.server = None;
        let model_name = self.short_model_name().to_owned();
        self.status = if find_runtime_binary(LLAMA_SERVER_BIN).is_none() {
            format!("Installing llama.cpp and starting {model_name}…")
        } else {
            format!("Starting local llama.cpp for {model_name}…")
        };
        cx.notify();
        let task = rt.spawn(async move {
            if find_runtime_binary(LLAMA_SERVER_BIN).is_none() {
                install_llama_server().await.map_err(|e| e.to_string())?;
            }
            let mut server = LlamaServer::with_model_path(model_path);
            server.ensure_running().await.map_err(|e| e.to_string())?;
            Ok::<LlamaServer, String>(server)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            if let Err(e) = this.update(cx, |s, cx| {
                match result {
                    Ok(server) => {
                        let endpoint = server.endpoint().to_string();
                        s.server = Some(server);
                        s.telemetry.update(cx, |t, cx| {
                            t.endpoint = Some(endpoint);
                            cx.notify();
                        });
                        s.status.clear();
                    }
                    Err(err) => s.status = format!("Could not start local runtime: {err}"),
                }
                cx.notify();
            }) {
                tracing::debug!("{e}");
            }
        })
        .detach();
    }

    pub fn set_tray(&mut self, tray: Option<Tray>, w: &mut Window, cx: &mut Context<Self>) {
        self.tray = tray;
        if tray == Some(Tray::Models) {
            self.models.update(cx, |s, cx| {
                s.run("Load", None, cx);
                s.search.update(cx, |s, cx| s.focus(w, cx));
            });
        } else if tray.is_none() {
            self.input.update(cx, |s, cx| s.focus(w, cx))
        }
        cx.notify()
    }

    pub fn toggle(&mut self, tray: Tray, w: &mut Window, cx: &mut Context<Self>) {
        self.set_tray((self.tray != Some(tray)).then_some(tray), w, cx)
    }

    pub fn cycle(&mut self, cx: &mut Context<Self>) {
        self.web.cycle();
        cx.notify()
    }

    pub fn cycle_tools(&mut self, cx: &mut Context<Self>) {
        self.tools.cycle();
        cx.notify()
    }

    pub fn abort(&mut self) {
        if let Some(c) = &self.cancel {
            c.cancel()
        }
    }

    pub fn begin_turn(&mut self, prompt: String, cx: &mut Context<Self>) -> CancellationToken {
        let model_label = self.short_model_name().to_owned();
        self.stream.update(cx, |s, cx| {
            s.model_label = model_label;
            s.begin(&prompt);
            cx.notify()
        });
        let session = &mut self.sessions[self.session];
        session.history.append("user", prompt, None);
        session.updated_at = Instant::now();
        self.jump(cx);
        self.status.clear();
        let cancel = CancellationToken::new();
        let token = cancel.child_token();
        self.cancel = Some(cancel);
        token
    }

    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.cancel.is_some() || self.tray.is_some() {
            return;
        }
        let prompt = self.input.read(cx).value().trim().to_owned();
        if prompt.is_empty() {
            return;
        }
        if prompt.starts_with('/') {
            match prompt.as_str() {
                "/models" => self.toggle(Tray::Models, w, cx),
                "/web" => self.cycle(cx),
                "/tools" => self.cycle_tools(cx),
                "/open" => w.dispatch_action(Box::new(OpenWorkspace), cx),
                "/new" => w.dispatch_action(Box::new(NewThread), cx),
                _ => w.dispatch_action(Box::new(Palette), cx),
            }
            self.input.update(cx, |s, cx| s.set_value("", w, cx));
            return;
        }
        let Some(endpoint) = self.telemetry.read(cx).endpoint.clone() else {
            if let Some(path) = discover_sidecar_model() {
                self.start_local_model(path, cx);
                self.status =
                    "Starting your local model… send again once the runtime dot turns green."
                        .into();
            } else {
                self.status =
                    "No local model running. Click the model pill (Ctrl+M) to download or start one."
                        .into();
            }
            cx.notify();
            return;
        };
        self.input.update(cx, |s, cx| s.set_value("", w, cx));
        let cancel = self.begin_turn(prompt, cx);
        let mut rx = bridge::start(
            Turn {
                endpoint,
                model: self.model.to_owned(),
                messages: self.history().turns.to_vec(),
                web: self.web,
                tools: self.tools,
                repo: std::sync::Arc::clone(self.workspace.read(cx).active()),
            },
            cancel,
        );

        let stream = self.stream.downgrade();
        cx.spawn_in(w, async move |this, cx| {
            while let Some(event) = rx.recv().await {
                use RuntimeUiEvent::*;
                let result = match event {
                    TokenDelta(_) | ThinkingDelta(_) | ResearchProgress(_) => {
                        stream.update(cx, |s, cx| {
                            match event {
                                TokenDelta(t) => s.push(&t, Delta::Answer),
                                ThinkingDelta(t) => s.push(&t, Delta::Thought),
                                ResearchProgress(b) => s.research = b,
                                _ => return,
                            }
                            cx.notify()
                        })
                    }
                    _ => this.update_in(cx, |s, w, cx| s.dispatch(event, w, cx)),
                };
                if result.is_err() {
                    break;
                }
            }
        })
        .detach()
    }

    fn dispatch(&mut self, event: RuntimeUiEvent, w: &mut Window, cx: &mut Context<Self>) {
        match event {
            RuntimeUiEvent::ToolCallRequested(req) => {
                let card = cx.new(|cx| ToolCard::new(req, self.inspector.clone(), cx));
                self.cards.push(card);
            }
            RuntimeUiEvent::ToolResult(ok, out) => {
                if let Some(card) = self.cards.last() {
                    card.update(cx, |s, cx| {
                        s.complete(if ok { Ok(out) } else { Err(out) }, cx)
                    })
                }
                return;
            }
            RuntimeUiEvent::TurnFinalized(result) => {
                self.cancel = None;
                if let Err(e) = result {
                    for card in &self.cards {
                        if matches!(
                            card.read(cx).state,
                            ToolState::PendingApproval | ToolState::Running
                        ) {
                            card.update(cx, |s, cx| s.complete(Err(e.to_owned()), cx))
                        }
                    }
                    self.status = e;
                }
                self.stream.update(cx, |s, cx| {
                    s.finish();
                    cx.notify()
                });
                let next = cx.new(|_| ActiveStreamEntity::new(&self.inspector));
                let finished = std::mem::replace(&mut self.stream, next);
                self.sessions[self.session].history.commit(finished, cx);
                if self.auto_scroll {
                    self.scroll.scroll_to_bottom()
                }
                self.input.update(cx, |s, cx| s.focus(w, cx));
            }
            _ => return,
        }
        cx.notify()
    }

    pub fn jump(&mut self, cx: &mut Context<Self>) {
        self.auto_scroll = true;
        self.scroll.scroll_to_bottom();
        self.stream.update(cx, |s, _| {
            s.pinned = true;
            s.scroll.scroll_to_bottom()
        });
        cx.notify()
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = e.delta.pixel_delta(px(20.)).y;
        if dy > px(0.) {
            self.auto_scroll = false;
            self.stream.update(cx, |s, _| s.pinned = false);
            cx.notify()
        } else if dy < px(0.) && self.scroll.max_offset().y + self.scroll.offset().y + dy <= px(24.)
        {
            self.jump(cx)
        }
    }
}

impl Drop for ChatPanel {
    fn drop(&mut self) {
        self.abort()
    }
}

impl Render for ChatPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let jump = Presence::new("jump", !self.auto_scroll)
            .transition(Transition::new(Duration::from_millis(120)))
            .sample(w, cx);
        let (bg, popover, border, warning, muted) = {
            let t = cx.theme();
            (
                t.background,
                t.popover,
                t.border,
                t.warning,
                t.muted_foreground,
            )
        };
        let busy = self.cancel.is_some();
        let history = self.history();
        let mut feed = div()
            .id("feed")
            .test_support()
            .role(Role::List)
            .aria_label("Conversation")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .relative()
            .on_scroll(cx.listener(Self::wheel));

        if history.turns.is_empty() && !busy {
            let repo_name = self.workspace.read(cx).active().name.clone();
            feed = feed.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(muted)
                    .child(format!("Ask anything about {repo_name}…")),
            );
        } else {
            let mut column = div()
                .w_full()
                .max_w(rems(48.))
                .mx_auto()
                .px_4()
                .py_4()
                .flex()
                .flex_col()
                .gap_4()
                .children((0..history.turns.len()).map(|i| history.row(i, cx)));
            if busy {
                column = column.child(self.stream.clone());
            }
            feed = feed.child(
                div()
                    .id("messages-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .vertical_scrollbar(&self.scroll)
                    .child(column),
            );
        }
        if jump.should_render() {
            feed = feed.child(
                div()
                    .absolute()
                    .bottom_3()
                    .right_4()
                    .opacity(jump.progress)
                    .child(
                        Button::new("jump-live")
                            .outline()
                            .small()
                            .icon(IconName::ArrowDown)
                            .label("Jump to live")
                            .on_click(cx.listener(|s, _, _, cx| s.jump(cx))),
                    ),
            )
        }
        let composer = div()
            .w_full()
            .max_w(rems(48.))
            .mx_auto()
            .px_4()
            .pb_3()
            .child(
                div()
                    .id("composer")
                    .key_context("Composer")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded_xl()
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .on_action(cx.listener(|s, _: &SendPrompt, w, cx| s.submit(w, cx)))
                    .child(
                        Input::new(&self.input)
                            .appearance(false)
                            .aria_label("Message Helix"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .items_center()
                            .pt_1()
                            .child(model_tray::pill(self, cx))
                            .child(
                                button("tools-mode", self.tools.label())
                                    .on_click(cx.listener(|s, _, _, cx| s.cycle_tools(cx))),
                            )
                            .child(
                                button("web", format!("Web · {:?}", self.web))
                                    .icon(IconName::Globe)
                                    .on_click(cx.listener(|s, _, _, cx| s.cycle(cx))),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("send")
                                    .accessibility_label(if busy {
                                        "Stop response"
                                    } else {
                                        "Send message"
                                    })
                                    .icon(if busy {
                                        IconName::Square
                                    } else {
                                        IconName::ArrowUp
                                    })
                                    .rounded(ButtonRounded::Size(px(999.)))
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        if s.cancel.is_some() {
                                            s.abort()
                                        } else {
                                            s.submit(w, cx)
                                        }
                                    })),
                            ),
                    ),
            );
        div()
            .id("chat")
            .key_context(if busy { "Streaming" } else { "Chat" })
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .bg(bg)
            .text_sm()
            .line_height(relative(1.55))
            .on_action(cx.listener(|s, _: &Abort, _, _| s.abort()))
            .child(feed)
            .when(!self.cards.is_empty(), |v| {
                v.child(
                    div()
                        .id("tools")
                        .w_full()
                        .max_w(rems(48.))
                        .mx_auto()
                        .px_4()
                        .max_h(relative(0.4))
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .children(self.cards.iter().cloned()),
                )
            })
            .when(!self.status.is_empty(), |v| {
                v.child(
                    div()
                        .w_full()
                        .max_w(rems(48.))
                        .mx_auto()
                        .px_4()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(warning)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(self.status.to_owned()),
                )
            })
            .child(composer)
    }
}

impl std::fmt::Debug for ChatPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatPanel")
            .field("session", &self.session)
            .field("turns", &self.history().turns.len())
            .finish_non_exhaustive()
    }
}
