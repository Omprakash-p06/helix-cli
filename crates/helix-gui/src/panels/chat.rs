use crate::state::stream_entity::Delta;
use crate::{
    actions::*,
    bridge::{self, RuntimeUiEvent, Turn},
    panels::inspector::InspectorPanel,
    state::{
        stream_entity::ActiveStreamEntity, telemetry_entity::TelemetryEntity,
        transcript_store::TranscriptStore,
    },
    widgets::{
        button,
        harness_pill::{self, HarnessAdapter},
        model_tray::{self, ModelTray},
        research_banner::WebMode,
        tool_card::{ToolCard, ToolState},
    },
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::{
    base::{Presence, Transition},
    component::{
        ActiveTheme, VirtualListScrollHandle,
        button::ButtonVariants,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement,
        v_virtual_list,
    },
    prelude::FluentBuilder,
    *,
};
use helix_core::runtime::{
    LLAMA_SERVER_BIN, LlamaServer, find_runtime_binary, install_llama_server,
};
use std::path::PathBuf;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tray {
    Models,
    Harness,
}
pub struct ChatPanel {
    focus: FocusHandle,
    pub input: Entity<InputState>,
    pub stream: Entity<ActiveStreamEntity>,
    pub telemetry: Entity<TelemetryEntity>,
    pub inspector: Entity<InspectorPanel>,
    pub models: Entity<ModelTray>,
    pub tray: Option<Tray>,
    pub model: String,
    pub harness: HarnessAdapter,
    pub status: String,
    pub auto_scroll: bool,
    pub history: TranscriptStore,
    pub cards: Vec<Entity<ToolCard>>,
    web: WebMode,
    scroll: VirtualListScrollHandle,
    cancel: Option<CancellationToken>,
    server: Option<LlamaServer>,
    sessions: Vec<TranscriptStore>,
    session: usize,
}
panel!(ChatPanel, "helix-chat", "Conversation");
impl ChatPanel {
    pub fn new(
        telemetry: Entity<TelemetryEntity>,
        inspector: Entity<InspectorPanel>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Ask Helix or /command"));
        cx.subscribe_in(&input, w, |s, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                s.submit(w, cx)
            }
        })
        .detach();
        let owner = cx.weak_entity();
        Self {
            focus: cx.focus_handle(),
            input,
            stream: cx.new(|_| ActiveStreamEntity::new(&inspector)),
            inspector,
            telemetry,
            models: cx.new(|cx| ModelTray::new(owner, w, cx)),
            tray: None,
            model: std::env::var("HELIX_MODEL_NAME").unwrap_or_else(|_| "local".into()),
            harness: Default::default(),
            status: String::new(),
            auto_scroll: true,
            history: Default::default(),
            cards: vec![],
            web: WebMode::Auto,
            scroll: VirtualListScrollHandle::new(),
            cancel: None,
            server: None,
            sessions: vec![Default::default()],
            session: 0,
        }
    }
    pub fn start_local_model(&mut self, model_path: PathBuf, cx: &mut Context<Self>) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        // Stop any previously managed local server before switching models.
        self.server = None;
        let model_name = self
            .model
            .split('/')
            .next_back()
            .unwrap_or(&self.model)
            .to_owned();
        let needs_install = find_runtime_binary(LLAMA_SERVER_BIN).is_none();
        self.status = if needs_install {
            format!("Installing llama-server and starting {model_name}…")
        } else {
            format!("Starting local runtime for {model_name}…")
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
                    Err(err) => {
                        s.status = format!("Could not start local runtime: {err}");
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("{e}");
            }
        })
        .detach();
    }
    pub fn select_session(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.cancel.is_some() {
            self.status = "Stop the current response before switching sessions.".into();
            cx.notify();
            return false;
        }
        if index == self.sessions.len() {
            self.sessions.push(Default::default())
        }
        self.sessions[self.session] = std::mem::take(&mut self.history);
        self.history = std::mem::take(&mut self.sessions[index]);
        self.session = index;
        self.cards.clear();
        self.status.clear();
        self.jump(cx);
        true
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
    pub fn abort(&mut self) {
        if let Some(c) = &self.cancel {
            c.cancel()
        }
    }
    pub fn begin_turn(&mut self, prompt: String, cx: &mut Context<Self>) -> CancellationToken {
        self.stream.update(cx, |s, cx| {
            s.begin(&prompt);
            cx.notify()
        });
        self.history.append("user", prompt, None);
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
                "/harness" => self.toggle(Tray::Harness, w, cx),
                _ => w.dispatch_action(Box::new(Palette), cx),
            }
            self.input.update(cx, |s, cx| s.set_value("", w, cx));
            return;
        }
        let Some(endpoint) = self.telemetry.read(cx).endpoint.clone() else {
            self.status =
                "No runtime connected. Open /models and click Use on a downloaded model to start llama-server automatically."
                    .into();
            cx.notify();
            return;
        };
        self.input.update(cx, |s, cx| s.set_value("", w, cx));
        let cancel = self.begin_turn(prompt, cx);
        let mut rx = bridge::start(
            Turn {
                endpoint,
                model: self.model.clone(),
                messages: self.history.turns.clone(),
                web: self.web,
                harness: self.harness,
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
                    self.status = e;
                    for card in &self.cards {
                        if matches!(
                            card.read(cx).state,
                            ToolState::PendingApproval | ToolState::Running
                        ) {
                            card.update(cx, |s, cx| s.complete(Err(self.status.clone()), cx))
                        }
                    }
                }
                self.stream.update(cx, |s, cx| {
                    s.finish();
                    cx.notify()
                });
                let next = cx.new(|_| ActiveStreamEntity::new(&self.inspector));
                self.history
                    .commit(std::mem::replace(&mut self.stream, next), cx);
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
        } else if dy < px(0.) {
            let handle = self.scroll.base_handle();
            let live = &self.stream.read(cx).scroll;
            if handle.max_offset().y
                + handle.offset().y
                + live.max_offset().y
                + live.offset().y
                + dy
                <= px(24.)
            {
                self.jump(cx)
            }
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
        let t = cx.theme();
        let list = v_virtual_list(
            cx.entity(),
            "transcript-list",
            std::rc::Rc::clone(&self.history.sizes),
            |s, range, _, cx| range.map(|i| s.history.row(i, cx)).collect(),
        )
        .track_scroll(&self.scroll)
        .size_full();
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
        if self.history.turns.is_empty() {
            feed = feed.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted_foreground)
                    .child("Ask about this repository or select a file to inspect."),
            )
        } else {
            feed = feed.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .vertical_scrollbar(self.scroll.base_handle())
                    .child(list),
            )
        }
        if self.cancel.is_some() {
            let scroll = &self.stream.read(cx).scroll;
            feed = feed.child(
                div()
                    .id("active")
                    .min_h_0()
                    .max_h(relative(0.65))
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .vertical_scrollbar(scroll)
                    .child(self.stream.clone()),
            )
        }
        if jump.should_render() {
            feed = feed.child(
                div()
                    .absolute()
                    .bottom_3()
                    .right_4()
                    .opacity(jump.progress)
                    .child(
                        button("jump-live", "↓ Jump to live")
                            .on_click(cx.listener(|s, _, _, cx| s.jump(cx))),
                    ),
            )
        }
        let busy = self.cancel.is_some();
        let composer = div()
            .id("composer")
            .key_context("Composer")
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .rounded_md()
            .bg(t.secondary)
            .border_1()
            .border_color(t.border)
            .on_action(cx.listener(|s, _: &SendPrompt, w, cx| s.submit(w, cx)))
            .child(Input::new(&self.input).aria_label("Message Helix"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .child(model_tray::pill(self, cx))
                    .child(harness_pill::pill(self, cx))
                    .child(
                        button("web", format!("Web · {:?}", self.web))
                            .on_click(cx.listener(|s, _, _, cx| s.cycle(cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        button("send", if busy { "Stop" } else { "Send ↵" })
                            .primary()
                            .on_click(cx.listener(|s, _, w, cx| {
                                if s.cancel.is_some() {
                                    s.abort()
                                } else {
                                    s.submit(w, cx)
                                }
                            })),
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
            .gap_2()
            .p_3()
            .text_size(px(13.5))
            .line_height(relative(1.55))
            .on_action(cx.listener(|s, _: &Abort, _, _| s.abort()))
            .child(feed)
            .when(!self.cards.is_empty(), |v| {
                v.child(
                    div()
                        .id("tools")
                        .max_h(relative(0.45))
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .children(self.cards.iter().cloned()),
                )
            })
            .when(!self.status.is_empty(), |v| {
                v.child(
                    div()
                        .text_color(cx.theme().warning)
                        .child(self.status.clone()),
                )
            })
            .child(composer)
    }
}
impl std::fmt::Debug for ChatPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatPanel")
            .field("session", &self.session)
            .field("turns", &self.history.turns.len())
            .finish_non_exhaustive()
    }
}
