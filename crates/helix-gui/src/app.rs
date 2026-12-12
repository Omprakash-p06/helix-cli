//! Workspace shell: dock layout, overlay dismissal, and host telemetry.

use std::path::Path;

use gpui_kit::component::dock::{DockArea, DockLayout, DockPlacement, DockSkin};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::panels::{ChatPanel, InspectorPanel, SidebarPanel};
use crate::state::{Overlay, Telemetry, WorkspaceState};
use crate::tokens::Tokens;

gpui_kit::actions!(helix, [Dismiss, ToggleHelp]);

/// Inspector width in `rem`, so the split scales with the shell's root size.
const INSPECTOR_WIDTH_REMS: f32 = 20.;
/// Overlay dialog width in `rem`.
const OVERLAY_WIDTH_REMS: f32 = 24.;
/// How many repository files the sidebar lists.
const FILE_LIMIT: usize = 40;

/// The desktop workspace: a dockable shell over one shared state entity.
pub struct Workspace {
    dock: Entity<DockArea>,
    state: Entity<WorkspaceState>,
    focus_handle: FocusHandle,
}

impl Workspace {
    /// Build the sidebar / chat / inspector layout inside `window`.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.bind_keys([
            KeyBinding::new("escape", Dismiss, None),
            KeyBinding::new("?", ToggleHelp, None),
        ]);

        let state = cx.new(|_| {
            WorkspaceState::demo(
                host_telemetry(),
                rust_sources(Path::new("crates"), FILE_LIMIT),
            )
        });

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
                    .child(
                        DockLayout::tabs().panel(inspector),
                        Some(rems(INSPECTOR_WIDTH_REMS).to_pixels(window.rem_size())),
                    ),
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

    /// The root focus handle (the headless tests focus it before pressing keys).
    #[cfg(test)]
    pub fn root_focus(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// Show the shortcuts overlay.
    pub fn open_help(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.toggle_overlay(Overlay::Help);
            cx.notify();
        });
    }

    /// The overlay currently shown, if any.
    pub fn overlay(&self, cx: &App) -> Option<Overlay> {
        self.state.read(cx).overlay
    }

    /// Close the topmost overlay and hand focus back to the workspace root.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dismissed = self.state.update(cx, |state, cx| {
            let dismissed = state.dismiss_overlay();
            if dismissed {
                cx.notify();
            }
            dismissed
        });
        if dismissed {
            window.focus(&self.focus_handle, cx);
        }
    }

    /// Toggle the shortcuts overlay from a pointer trigger.
    fn toggle_help(&mut self, cx: &mut Context<Self>) {
        self.open_help(cx);
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Tokens::read(cx);
        let overlay = self.overlay(cx);
        let (status, pending) = {
            let state = self.state.read(cx);
            (state.status.clone(), state.pending_approvals())
        };

        div()
            .id("helix-workspace-root")
            .track_focus(&self.focus_handle.clone())
            .flex()
            .flex_col()
            .size_full()
            .bg(tokens.background)
            .text_color(tokens.foreground)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| this.toggle_help(cx)))
            .child(div().flex_1().min_h_0().child(self.dock.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(tokens.border)
                    .text_xs()
                    .text_color(tokens.muted_foreground)
                    .child(div().child(format!(
                        "{status} · {pending} pending · Esc closes overlays · ? shortcuts"
                    )))
                    .child(
                        div()
                            .id("help-hint")
                            .cursor_pointer()
                            .hover(|this| this.text_color(tokens.foreground))
                            .child("? shortcuts")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_help(cx))),
                    ),
            )
            .when_some(overlay, |this, overlay| {
                this.child(render_overlay(overlay, &tokens))
            })
    }
}

/// A centered dialog over a scrim, styled from theme tokens only.
fn render_overlay(overlay: Overlay, tokens: &Tokens) -> impl IntoElement {
    let (title, body) = match overlay {
        Overlay::Help => (
            "Keyboard shortcuts",
            "Esc   close this overlay\n?      toggle this help",
        ),
        Overlay::Approval => (
            "Approve tool call",
            "Decide the pending tool call in the chat pane.",
        ),
    };

    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(tokens.background.opacity(0.72))
        .child(
            div()
                .id("overlay-dialog")
                .w(rems(OVERLAY_WIDTH_REMS))
                .flex()
                .flex_col()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(tokens.border)
                .bg(tokens.popover)
                .p_4()
                .child(div().text_base().child(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(tokens.muted_foreground)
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
