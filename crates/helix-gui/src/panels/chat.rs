mod composer;
mod turn;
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
        input::{InputEvent, Textarea, TextareaState},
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
    pub input: Entity<TextareaState>,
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
    pub scroll: ListState,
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
        let input = cx.new(|cx| {
            TextareaState::new(w, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder(placeholder)
        });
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
            scroll: ListState::new(0, ListAlignment::Top, px(256.)),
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
            self.scroll.reset(0);
            self.cards.clear();
            self.status.clear();
            self.jump(cx);
        }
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

    pub fn jump(&mut self, cx: &mut Context<Self>) {
        self.auto_scroll = true;
        self.scroll.set_follow_mode(FollowMode::Tail);
        self.scroll.scroll_to_end();
        cx.notify()
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = e.delta.pixel_delta(px(20.)).y;
        if dy > px(0.) {
            self.auto_scroll = false;
            self.scroll.pause_following_tail();
            cx.notify()
        } else if dy < px(0.) && self.scroll.is_scrolled_to_end() == Some(true) {
            self.jump(cx)
        }
    }
}

impl Drop for ChatPanel {
    fn drop(&mut self) {
        self.abort()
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
