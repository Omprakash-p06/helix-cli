//! Dockable panes: repository sidebar, chat/tool log, and diff inspector.

use gpui_kit::base::Disableable as _;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel as StyledPanel;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::state::{ApprovalState, Decision, DiffKind, Role, WorkspaceState};

/// Shared constructor details for the three panes.
fn pane_name(name: &'static str) -> SharedString {
    SharedString::from(name)
}

fn role_color(role: Role, cx: &App) -> Hsla {
    let theme = cx.theme();
    match role {
        Role::User => theme.foreground,
        Role::Assistant => theme.accent,
        Role::Tool => theme.muted_foreground,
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
        Some(pane_name("Repository"))
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(pane_name("Repository"))
    }
}

impl Render for SidebarPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.state.read(cx).clone();
        let state = self.state.clone();
        let theme = cx.theme().clone();

        let mut files = div().flex().flex_col().gap_1();
        for (index, file) in snapshot.files.iter().enumerate() {
            let selected = snapshot.selected_file == Some(index);
            let state = state.clone();
            files = files.child(
                div()
                    .id(("file", index))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .when(selected, |this| this.bg(theme.accent.opacity(0.18)))
                    .hover(|this| this.bg(theme.accent.opacity(0.10)))
                    .child(file.clone())
                    .on_click(move |_, _, cx| {
                        state.update(cx, |state, cx| {
                            state.select_file(index);
                            cx.notify();
                        });
                    }),
            );
        }

        let mut sessions = div().flex().flex_col().gap_1();
        for (index, session) in snapshot.sessions.iter().enumerate() {
            let selected = snapshot.selected_session == index;
            let state = state.clone();
            sessions = sessions.child(
                div()
                    .id(("session", index))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(selected, |this| this.bg(theme.accent.opacity(0.18)))
                    .hover(|this| this.bg(theme.accent.opacity(0.10)))
                    .child(div().text_sm().child(session.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(session.detail.clone()),
                    )
                    .on_click(move |_, _, cx| {
                        state.update(cx, |state, cx| {
                            state.select_session(index);
                            cx.notify();
                        });
                    }),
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
                    .border_color(theme.border)
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(snapshot.telemetry.badge()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Workspace"),
            )
            .child(
                div()
                    .id("file-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(files),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Sessions"),
            )
            .child(sessions)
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
        Some(pane_name("Chat"))
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(pane_name("Chat"))
    }
}

impl Render for ChatPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.state.read(cx).clone();
        let state = self.state.clone();
        let theme = cx.theme().clone();

        let mut log = div().flex().flex_col().gap_2();
        for (index, entry) in snapshot.entries.iter().enumerate() {
            log = log.child(
                div()
                    .id(("entry", index))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(role_color(entry.role, cx))
                            .child(entry.role.label()),
                    )
                    .child(div().text_sm().child(entry.text.clone())),
            );
        }

        let mut cards = div().flex().flex_col().gap_2();
        for (index, call) in snapshot.tool_calls.iter().enumerate() {
            let approve_state = state.clone();
            let deny_state = state.clone();
            let badge = match call.state {
                ApprovalState::Pending => "Awaiting approval",
                ApprovalState::Approved => "Approved",
                ApprovalState::Denied => "Denied",
            };
            cards = cards.child(
                div()
                    .id(("approval", index))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .p_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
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
                                    .disabled(!call.state.is_pending())
                                    .on_click(move |_, _, cx| {
                                        approve_state.update(cx, |state, cx| {
                                            state.decide(index, Decision::Approve);
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                Button::new(("deny", index))
                                    .label(format!("Deny {}", call.tool))
                                    .danger()
                                    .disabled(!call.state.is_pending())
                                    .on_click(move |_, _, cx| {
                                        deny_state.update(cx, |state, cx| {
                                            state.decide(index, Decision::Deny);
                                            cx.notify();
                                        });
                                    }),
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
        Some(pane_name("Diff"))
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(pane_name("Diff"))
    }
}

impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.state.read(cx).clone();
        let theme = cx.theme().clone();

        let mut lines = div()
            .flex()
            .flex_col()
            .gap_1()
            .font_family(theme.mono_font_family.clone())
            .text_sm();
        for (index, line) in snapshot.diff.iter().enumerate() {
            let (marker, color) = match line.kind {
                DiffKind::Added => ("+", theme.success),
                DiffKind::Removed => ("-", theme.danger),
                DiffKind::Context => (" ", theme.muted_foreground),
            };
            lines = lines.child(
                div()
                    .id(("diff", index))
                    .flex()
                    .gap_2()
                    .child(div().text_color(color).child(marker))
                    .child(div().text_color(theme.foreground).child(line.text.clone())),
            );
        }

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
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "Inspecting {}",
                        snapshot
                            .selected_file
                            .and_then(|index| snapshot.files.get(index).cloned())
                            .unwrap_or_else(|| "no file selected".to_string())
                    )),
            )
            .child(
                div()
                    .id("diff-lines")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(lines),
            )
    }
}
