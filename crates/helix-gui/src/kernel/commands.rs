use super::overlays::Overlay::*;
use crate::{App, state::Thread};
use helix_core::types::PermissionResponse;
use rune::{Key, KeyEvent, Tx};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Palette,
    Models,
    Sidebar,
    Diff,
    Web,
    Abort,
    Approve,
    Escape,
    New,
    Hardware,
    Offload,
    Help,
    Wrap,
    Settle,
}
use Action::*;
#[derive(Debug)]
pub struct CommandRegistry;
pub const COMMANDS: &[(Action, &str, &str)] = &[
    (Palette, "commands", "Ctrl+K"),
    (Models, "models", "Ctrl+M"),
    (Sidebar, "sidebar", "Ctrl+Shift+B"),
    (Diff, "diff", "Ctrl+B"),
    (Web, "web", "Alt+W"),
    (Abort, "stop", "Ctrl+C"),
    (Approve, "approve", "Enter"),
    (Escape, "dismiss", "Esc"),
    (New, "new", "Ctrl+N"),
    (Hardware, "hardware", "Ctrl+H"),
    (Offload, "offload", "Ctrl+O"),
    (Help, "shortcuts", "Ctrl+/"),
    (Wrap, "wrap", "Ctrl+W"),
    (Settle, "settle", "Ctrl+Shift+S"),
];
impl CommandRegistry {
    pub fn validate() -> bool {
        COMMANDS.iter().enumerate().all(|(i, (id, n, k))| {
            !COMMANDS[..i]
                .iter()
                .any(|(a, b, c)| a == id || b == n || c == k)
        })
    }
    pub fn key(e: &KeyEvent) -> Option<Action> {
        COMMANDS
            .iter()
            .find(|(_, _, k)| match *k {
                "Enter" => e.key == Key::Enter && !e.mods.shift,
                "Esc" => e.key == Key::Escape,
                "Alt+W" => {
                    e.mods.alt && matches!(&e.key,Key::Text(t) if t.eq_ignore_ascii_case("w"))
                }
                _ => {
                    e.mods.shift == k.contains("Shift")
                        && k.chars().last().is_some_and(|c| e.is_command(c))
                }
            })
            .map(|v| v.0)
    }
}
impl App {
    pub fn command(&mut self, a: Action, tx: &mut Tx) -> bool {
        match a {
            Palette => self.overlays.toggle(CommandPalette, tx),
            Models => {
                self.overlays.toggle(ModelTray, tx);
                if self.overlays.top() == Some(ModelTray) {
                    self.refresh_models()
                }
            }
            Hardware => self.overlays.toggle(TelemetryPopover, tx),
            Offload => {
                self.overlays.toggle(OffloadPopover, tx);
                if self.overlays.top() == Some(OffloadPopover) {
                    self.load_offload_config();
                }
            }
            Help => self.overlays.toggle(ShortcutsSheet, tx),
            Sidebar => self.panes.hide_left = !self.panes.hide_left,
            Diff => {
                self.panes.hide_right = !self.panes.hide_right;
                if self.panes.hide_right {
                    self.inspector.expanded = false
                }
            }
            Wrap => self.panes.wrap = !self.panes.wrap,
            Web => self.web.cycle(),
            Approve => {
                if self.overlays.top().is_some() || self.session.pending.is_none() {
                    return false;
                }
                self.session.decide(PermissionResponse::Allow);
                tx.focus("composer", false)
            }
            Escape if self.overlays.top().is_some() => {
                self.overlays.pop(tx);
            }
            Escape if self.session.pending.is_some() => {
                self.session.decide(PermissionResponse::Deny);
                tx.focus("composer", false)
            }
            Escape | Abort => {
                if let Some(c) = &self.session.cancel {
                    c.cancel()
                } else {
                    return false;
                }
            }
            New | Settle => {
                if self.session.cancel.is_some() {
                    return false;
                }
                let session = &mut *self.session;
                if a == Settle {
                    session.threads[session.index].settled = true
                }
                session.threads.push(Thread::default());
                session.index = session.threads.len() - 1;
                session.detached = false;
                tx.focus_when_shown("composer", false)
            }
        }
        true
    }
}
