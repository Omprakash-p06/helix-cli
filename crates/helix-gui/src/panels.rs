//! Dockable panes: repository sidebar, chat/tool log, and diff inspector.
//!
//! Panes read shared state through one `Entity<WorkspaceState>` and write back
//! through `cx.listener`, so a row never needs to clone the entity to know
//! which item was clicked.

use gpui_kit::base::Disableable as _;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel as StyledPanel;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::state::{ApprovalState, Decision, DiffKind, Role, WorkspaceState};
use crate::tokens::Tokens;

fn pane_title(name: &'static str) -> SharedString {
    SharedString::from(name)
}

fn role_color(role: Role, tokens: &Tokens) -> Hsla {
    match role {
        Role::User => tokens.foreground,
        Role::Assistant => tokens.accent,
        Role::Tool => tokens.muted_foreground,
    }
}

/// Left pane: hardware badge, repository tree, and session list.
pub struct SidebarPanel {
    state: Entity<WorkspaceState>,
    focus_handle: FocusHandle,
}

impl SidebarPanel {
    pub fn new(state: Entity<WorkspaceState>, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl Focusable for SidebarPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for SidebarPanel {}

impl BasePanel for SidebarPanel {
    fn panel_name(&self) -> &'static str {
        "helix-sidebar"
    }
}

impl StyledPanel for SidebarPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(pane_title("Repository"))
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(pane_title("Repository"))
    }
}

impl Render for SidebarPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Tokens::read(cx);
        let state = self.state.read(cx);
        let badge = state.telemetry.badge();

        let mut file_rows = div().flex().flex_col().gap_1();
        for (index, file) in state.files.iter().enumerate() {
            let selected = state.selected_file == Some(index);
            file_rows = file_rows.child(
                div()
                    .id(("file", index))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .when(selected, |this| this.bg(tokens.accent_wash(0.18)))
                    .hover(|this| this.bg(tokens.accent_wash(0.10)))
                    .child(file.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |state, cx| {
                            state.select_file(index);
                            cx.notify();
                        });
                    })),
            );
        }

        let mut session_rows = div().flex().flex_col().gap_1();
        for (index, session) in state.sessions.iter().enumerate() {
            let selected = state.selected_session == index;
            session_rows = session_rows.child(
                div()
                    .id(("session", index))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .when(selected, |this| this.bg(tokens.accent_wash(0.18)))
                    .hover(|this| this.bg(tokens.accent_wash(0.10)))
                    .child(session.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |state, cx| {
                            state.select_session(index);
                            cx.notify();
                        });
                    })),
            );
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_3()
            .child(
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(tokens.border)
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(tokens.muted_foreground)
                    .child(badge),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_xs()
                    .text_color(tokens.muted_foreground)
                    .child("Workspace")
                    .child(format!("{} entries", state.entries.len())),
            )
            .child(
                div()
                    .id("file-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(file_rows),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.muted_foreground)
                    .child("Sessions"),
            )
            .child(session_rows)
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.muted_foreground)
                    .child(state.status.clone()),
            )
    }
}

/// Center pane: streaming transcript plus approval cards for tool calls.
pub struct ChatPanel {
    state: Entity<WorkspaceState>,
    focus_handle: FocusHandle,
}

impl ChatPanel {
    pub fn new(state: Entity<WorkspaceState>, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl Focusable for ChatPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for ChatPanel {}

impl BasePanel for ChatPanel {
    fn panel_name(&self) -> &'static str {
        "helix-chat"
    }
}

impl StyledPanel for ChatPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(pane_title("Chat"))
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(pane_title("Chat"))
    }
}

impl Render for ChatPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Tokens::read(cx);
        let state = self.state.read(cx);

        let mut log = div().flex().flex_col().gap_2();
        for (index, entry) in state.entries.iter().enumerate() {
            log = log.child(
                div()
                    .id(("entry", index))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(role_color(entry.role, &tokens))
                            .child(entry.role.label()),
                    )
                    .child(div().text_sm().child(entry.text.clone())),
            );
        }

        let mut cards = div().flex().flex_col().gap_2();
        for (index, call) in state.tool_calls.iter().enumerate() {
            let badge = match call.state {
                ApprovalState::Pending => "Awaiting approval",
                ApprovalState::Approved => "Approved",
                ApprovalState::Denied => "Denied",
            };
            let pending = call.state.is_pending();
            cards = cards.child(
                div()
                    .id(("approval", index))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(tokens.border)
                    .p_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.muted_foreground)
                            .child(format!("{badge} · {}", call.tool)),
                    )
                    .child(div().text_sm().child(call.summary.clone()))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new(("approve", index))
                                    .label(format!("Approve {}", call.tool))
                                    .primary()
                                    .disabled(!pending)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.update(cx, |state, cx| {
                                            state.decide(index, Decision::Approve);
                                            cx.notify();
                                        });
                                    })),
                            )
                            .child(
                                Button::new(("deny", index))
                                    .label(format!("Deny {}", call.tool))
                                    .disabled(!pending)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.update(cx, |state, cx| {
                                            state.decide(index, Decision::Deny);
                                            cx.notify();
                                        });
                                    })),
                            ),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_3()
            .child(
                div()
                    .id("chat-log")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(log),
            )
            .child(cards)
    }
}

/// Right pane: the diff under review.
pub struct InspectorPanel {
    state: Entity<WorkspaceState>,
    focus_handle: FocusHandle,
}

impl InspectorPanel {
    pub fn new(state: Entity<WorkspaceState>, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl Focusable for InspectorPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for InspectorPanel {}

impl BasePanel for InspectorPanel {
    fn panel_name(&self) -> &'static str {
        "helix-inspector"
    }
}

impl StyledPanel for InspectorPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(pane_title("Diff"))
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(pane_title("Diff"))
    }
}

impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Tokens::read(cx);
        let state = self.state.read(cx);
        let target = state
            .selected_file
            .and_then(|index| state.files.get(index))
            .cloned()
            .unwrap_or_else(|| "no file selected".to_string());

        // Rows size to their content so long lines can be scrolled sideways
        // instead of being clipped at the pane edge.
        let mut diff_rows = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .font_family(tokens.mono_font.clone())
            .text_sm();
        for (index, line) in state.diff.iter().enumerate() {
            let (marker, color) = match line.kind {
                DiffKind::Added => ("+", tokens.success),
                DiffKind::Removed => ("-", tokens.danger),
                DiffKind::Context => (" ", tokens.muted_foreground),
            };
            diff_rows = diff_rows.child(
                div()
                    .id(("diff", index))
                    .flex()
                    .flex_shrink_0()
                    .gap_2()
                    .whitespace_nowrap()
                    .child(div().text_color(color).child(marker))
                    .child(div().text_color(tokens.foreground).child(line.text.clone())),
            );
        }

        let label = if state.selected_file.is_none() {
            "No file selected — use the sidebar to inspect a file".to_string()
        } else {
            format!("Inspecting {target}")
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_3()
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.muted_foreground)
                    .child(label.clone()),
            )
            .child(
                div()
                    .id("diff-lines")
                    .flex_1()
                    .min_h_0()
                    .overflow_scrollbar()
                    .child(
                        div()
                            .flex_1()
                            .flex_col()
                            .gap_1()
                            .font_family(tokens.mono_font.clone())
                            .text_sm()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(tokens.muted_foreground)
                                    .child(label),
                            )
                            .child(diff_rows),
                    ),
            )
    }
}
