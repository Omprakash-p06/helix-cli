//! Workspace shell: dock layout, overlay dismissal, and host telemetry.

use std::path::Path;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::dock::{DockArea, DockLayout, DockPlacement, DockSkin};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::panels::{ChatPanel, InspectorPanel, SidebarPanel};
use crate::state::{Overlay, Telemetry, WorkspaceState};

gpui_kit::actions!(helix, [Dismiss, ToggleHelp]);

/// A fixed width for the inspector dock.
const INSPECTOR_WIDTH: Pixels = px(320.);

/// The desktop workspace: a dockable shell over one shared state entity.
pub struct Workspace {
    dock: Entity<DockArea>,
    state: Entity<WorkspaceState>,
    focus_handle: FocusHandle,
}

impl Workspace {
    /// Build the sidebar / chat / inspector layout for `root`.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.bind_keys([KeyBinding::new("escape", Dismiss, None)]);

        let state = cx
            .new(|_| WorkspaceState::demo(host_telemetry(), rust_sources(Path::new("crates"), 40)));

        let sidebar = cx.new(|cx| SidebarPanel::new(state.clone(), cx));
        let chat = cx.new(|cx| ChatPanel::new(state.clone(), cx));
        let inspector = cx.new(|cx| InspectorPanel::new(state.clone(), cx));

        let dock = cx.new(|cx| {
            DockArea::new("helix-workspace", Some(1), window, cx).with_renderer(DockSkin::new(cx))
        });

        dock.update(cx, |dock, cx| {
            dock.set_dock(
                DockPlacement::Left,
                DockLayout::tabs().panel(sidebar),
                window,
                cx,
            );
            dock.set_center(
                DockLayout::h_split()
                    .child(DockLayout::tabs().panel(chat), None)
                    .child(DockLayout::tabs().panel(inspector), Some(INSPECTOR_WIDTH)),
                window,
                cx,
            );
        });

        let focus_handle = cx.focus_handle();
        Self {
            dock,
            state,
            focus_handle,
        }
    }

    /// Shared workspace state (used by the headless interaction tests).
    #[cfg(test)]
    pub fn state(&self) -> &Entity<WorkspaceState> {
        &self.state
    }

    /// Show the shortcuts overlay.
    pub fn open_help(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.toggle_overlay(Overlay::Help);
            cx.notify();
        });
    }

    /// The root focus handle (the headless tests focus it before pressing keys).
    #[cfg(test)]
    pub fn root_focus(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// The overlay currently shown, if any.
    pub fn overlay(&self, cx: &App) -> Option<Overlay> {
        self.state.read(cx).overlay
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if state.dismiss_overlay() {
                cx.notify();
            }
        });
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let overlay = self.overlay(cx);
        let pending = self.state.read(cx).pending_approvals();
        let status = self.state.read(cx).status.clone();
        let help_state = self.state.clone();

        div()
            .id("helix-workspace-root")
            .track_focus(&self.focus_handle.clone())
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(|this, _: &Dismiss, _, cx| this.dismiss(cx)))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| this.open_help(cx)))
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(div().child(format!(
                        "{status} · {pending} approval(s) pending · Esc closes overlays"
                    )))
                    .child(
                        div()
                            .id("help-hint")
                            .cursor_pointer()
                            .child("? shortcuts")
                            .on_click(move |_, _, cx| {
                                help_state.update(cx, |state, cx| {
                                    state.toggle_overlay(Overlay::Help);
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .when_some(overlay, |this, overlay| {
                this.child(render_overlay(overlay, &theme))
            })
    }
}

/// A centered dialog over a scrim, styled from theme tokens only.
fn render_overlay(overlay: Overlay, theme: &gpui_kit::component::Theme) -> impl IntoElement {
    let title = match overlay {
        Overlay::Help => "Keyboard shortcuts",
        Overlay::Approval => "Approve tool call",
    };
    let body = match overlay {
        Overlay::Help => "Esc  close overlay\n?    toggle this help",
        Overlay::Approval => "Decide the pending tool call in the chat pane.",
    };

    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.background.opacity(0.72))
        .child(
            div()
                .id("overlay-dialog")
                .w(px(420.))
                .flex()
                .flex_col()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .p_4()
                .child(div().text_base().child(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(body),
                ),
        )
}

/// Hardware telemetry for the sidebar badge.
fn host_telemetry() -> Telemetry {
    let profile = helix_core::model_hub::detect_hardware();
    let model = std::env::var("HELIX_MODEL_NAME").ok();
    Telemetry::from_profile(&profile, model)
}

/// Collect up to `limit` Rust sources under `root` for the repository tree.
fn rust_sources(root: &Path, limit: usize) -> Vec<String> {
    let mut files = Vec::new();
    collect_rust_sources(root, &mut files, limit);
    files.sort();
    files
}

fn collect_rust_sources(root: &Path, files: &mut Vec<String>, limit: usize) {
    if files.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if files.len() >= limit {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_rust_sources(&path, files, limit);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            files.push(path.display().to_string());
        }
    }
}
