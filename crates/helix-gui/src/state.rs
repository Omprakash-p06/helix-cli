//! Pure workspace state for the desktop shell.
//!
//! Everything here is plain data with no GPUI types, so the interaction rules
//! (approval outcomes, overlay dismissal, session selection, chat appends) are
//! covered by ordinary unit tests in addition to the headless UI tests.

use helix_core::model_hub::HardwareProfile;

/// Who produced a transcript entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Tool,
}

impl Role {
    /// Label shown in the transcript gutter.
    pub fn label(self) -> &'static str {
        match self {
            Self::User => "You",
            Self::Assistant => "Helix",
            Self::Tool => "Tool",
        }
    }
}

/// One transcript line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEntry {
    pub role: Role,
    pub text: String,
}

/// A mutating tool call awaiting an explicit decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub tool: String,
    pub summary: String,
    pub state: ApprovalState,
}

/// The three states an approval card can be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalState {
    Pending,
    Approved,
    Denied,
}

impl ApprovalState {
    pub fn is_pending(self) -> bool {
        matches!(self, Self::Pending)
    }
}

/// What the user decided about a pending tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Deny,
}

impl Decision {
    pub fn approved(self) -> bool {
        matches!(self, Self::Approve)
    }
}

/// Which overlay currently owns the keyboard, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    Help,
    Approval,
}

/// A reviewable diff line in the inspector pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

/// A logged-in session shown in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub name: String,
    pub detail: String,
}

/// Hardware and model telemetry displayed as a badge.
#[derive(Debug, Clone, PartialEq)]
pub struct Telemetry {
    pub cpu_cores: usize,
    pub ram_gb: f32,
    pub vram_gb: f32,
    pub free_disk_gb: f32,
    pub on_battery: bool,
    pub model: Option<String>,
}

impl Telemetry {
    /// Build telemetry from a profiler run plus the active model name.
    pub fn from_profile(profile: &HardwareProfile, model: Option<String>) -> Self {
        Self {
            cpu_cores: profile.cpu_cores,
            ram_gb: profile.ram_gb,
            vram_gb: profile.vram_gb,
            free_disk_gb: profile.free_disk_gb,
            on_battery: profile.on_battery,
            model,
        }
    }

    /// One-line badge text, e.g. `Qwen2.5-Coder · 12c · 22.8 GB · AC`.
    pub fn badge(&self) -> String {
        let model = self.model.clone().unwrap_or_else(|| "no model".to_string());
        let power = if self.on_battery { "battery" } else { "AC" };
        format!(
            "{} · {}c · {:.1} GB RAM · {:.1} GB VRAM · {:.1} GB free · {}",
            model, self.cpu_cores, self.ram_gb, self.vram_gb, self.free_disk_gb, power
        )
    }
}

/// The whole desktop workspace state.
#[derive(Debug, Clone)]
pub struct WorkspaceState {
    pub telemetry: Telemetry,
    pub entries: Vec<ChatEntry>,
    pub tool_calls: Vec<ToolCall>,
    pub sessions: Vec<SessionSummary>,
    pub selected_session: usize,
    pub files: Vec<String>,
    pub selected_file: Option<usize>,
    pub diff: Vec<DiffLine>,
    pub overlay: Option<Overlay>,
    pub status: String,
}

impl WorkspaceState {
    /// Seed a workspace with representative repository and session data.
    pub fn demo(telemetry: Telemetry, files: Vec<String>) -> Self {
        let selected_file = (!files.is_empty()).then_some(0);
        Self {
            telemetry,
            entries: vec![
                ChatEntry {
                    role: Role::User,
                    text: "Run the test suite and tell me what failed.".to_string(),
                },
                ChatEntry {
                    role: Role::Assistant,
                    text: "Running `cargo test --workspace` before touching anything.".to_string(),
                },
                ChatEntry {
                    role: Role::Tool,
                    text: "cargo test --workspace: 289 passed, 1 ignored".to_string(),
                },
            ],
            tool_calls: vec![ToolCall {
                tool: "write_file".to_string(),
                summary: "src/config.rs: raise the retry budget to 3".to_string(),
                state: ApprovalState::Pending,
            }],
            sessions: vec![
                SessionSummary {
                    name: "phase3-gpui".to_string(),
                    detail: "workspace shell".to_string(),
                },
                SessionSummary {
                    name: "phase2-review".to_string(),
                    detail: "gix reviewer".to_string(),
                },
            ],
            selected_session: 0,
            files,
            selected_file,
            diff: diff_sample(),
            overlay: None,
            status: "Ready".to_string(),
        }
    }

    /// Append a transcript line and keep the transcript bounded.
    pub fn push_entry(&mut self, role: Role, text: impl Into<String>) {
        const MAX_ENTRIES: usize = 500;
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.remove(0);
        }
        self.entries.push(ChatEntry {
            role,
            text: text.into(),
        });
    }

    /// Approve or deny a tool call by index; returns false when nothing changed.
    pub fn decide(&mut self, index: usize, decision: Decision) -> bool {
        let Some(call) = self.tool_calls.get_mut(index) else {
            return false;
        };
        if !call.state.is_pending() {
            return false;
        }
        let approved = decision.approved();
        call.state = if approved {
            ApprovalState::Approved
        } else {
            ApprovalState::Denied
        };
        self.status = format!(
            "{} {}",
            if approved { "Approved" } else { "Denied" },
            call.tool
        );
        if self.overlay == Some(Overlay::Approval) {
            self.overlay = None;
        }
        let verdict = if approved { "approved" } else { "denied" };
        let log = format!("{} {verdict}", call.tool);
        self.push_entry(Role::Tool, log);
        true
    }

    /// Number of tool calls still waiting on the user.
    pub fn pending_approvals(&self) -> usize {
        self.tool_calls
            .iter()
            .filter(|call| call.state.is_pending())
            .count()
    }

    /// Open or close an overlay. Opening the approval overlay requires a
    /// pending call, so Escape and the card never disagree about what is shown.
    pub fn toggle_overlay(&mut self, overlay: Overlay) {
        if overlay == Overlay::Approval && self.pending_approvals() == 0 {
            return;
        }
        self.overlay = if self.overlay == Some(overlay) {
            None
        } else {
            Some(overlay)
        };
    }

    /// Dismiss the topmost overlay. Returns whether anything was dismissed.
    pub fn dismiss_overlay(&mut self) -> bool {
        self.overlay.take().is_some()
    }

    /// Select a session in the sidebar.
    pub fn select_session(&mut self, index: usize) {
        if let Some(session) = self.sessions.get(index) {
            self.selected_session = index;
            self.status = format!("Session: {}", session.name);
        }
    }

    /// Select a file in the repository tree and load its sample diff.
    pub fn select_file(&mut self, index: usize) {
        if let Some(file) = self.files.get(index) {
            self.selected_file = Some(index);
            self.status = format!("Inspecting {file}");
        }
    }
}

/// A short diff used by the inspector until a real review is requested.
fn diff_sample() -> Vec<DiffLine> {
    [
        (DiffKind::Context, "impl Workspace {"),
        (DiffKind::Removed, "    let approval = gate.check(call);"),
        (DiffKind::Added, "    let approval = gate.check(call)?;"),
        (DiffKind::Context, "    self.render(approval)"),
        (DiffKind::Context, "}"),
    ]
    .into_iter()
    .map(|(kind, text)| DiffLine {
        kind,
        text: text.to_string(),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> WorkspaceState {
        WorkspaceState::demo(
            Telemetry {
                cpu_cores: 12,
                ram_gb: 22.8,
                vram_gb: 0.0,
                free_disk_gb: 21.5,
                on_battery: false,
                model: Some("Qwen2.5-Coder-7B".to_string()),
            },
            vec!["src/main.rs".to_string(), "src/app.rs".to_string()],
        )
    }

    #[test]
    fn demo_selects_the_file_its_diff_belongs_to() {
        let state = sample();
        assert_eq!(state.selected_file, Some(0));
        assert!(!state.diff.is_empty());
    }

    #[test]
    fn badge_names_model_and_power_state() {
        let state = sample();
        let badge = state.telemetry.badge();
        assert!(badge.contains("Qwen2.5-Coder-7B"));
        assert!(badge.contains("AC"));
    }

    #[test]
    fn approving_a_pending_call_records_the_decision() {
        let mut state = sample();
        assert_eq!(state.pending_approvals(), 1);
        assert!(state.decide(0, Decision::Approve));
        assert_eq!(state.tool_calls[0].state, ApprovalState::Approved);
        assert_eq!(state.pending_approvals(), 0);
        assert!(state.status.starts_with("Approved"));
    }

    #[test]
    fn a_decided_call_cannot_be_decided_twice() {
        let mut state = sample();
        assert!(state.decide(0, Decision::Deny));
        assert!(
            !state.decide(0, Decision::Approve),
            "second decision must be ignored"
        );
        assert_eq!(state.tool_calls[0].state, ApprovalState::Denied);
    }

    #[test]
    fn escape_dismisses_only_the_topmost_overlay() {
        let mut state = sample();
        assert!(!state.dismiss_overlay(), "nothing to dismiss initially");
        state.toggle_overlay(Overlay::Help);
        assert_eq!(state.overlay, Some(Overlay::Help));
        assert!(state.dismiss_overlay());
        assert_eq!(state.overlay, None);
    }

    #[test]
    fn approval_overlay_requires_a_pending_call() {
        let mut state = sample();
        state.toggle_overlay(Overlay::Approval);
        assert_eq!(state.overlay, Some(Overlay::Approval));
        state.decide(0, Decision::Approve);
        assert_eq!(state.overlay, None, "deciding closes the approval overlay");
        state.toggle_overlay(Overlay::Approval);
        assert_eq!(state.overlay, None, "no pending call, so no overlay");
    }

    #[test]
    fn transcript_is_bounded() {
        let mut state = sample();
        for n in 0..600 {
            state.push_entry(Role::Assistant, format!("line {n}"));
        }
        assert!(state.entries.len() <= 500);
        assert!(state.entries.last().unwrap().text.ends_with("599"));
    }

    #[test]
    fn selecting_entries_updates_status() {
        let mut state = sample();
        state.select_session(1);
        assert_eq!(state.selected_session, 1);
        state.select_file(1);
        assert_eq!(state.selected_file, Some(1));
        assert!(state.status.contains("src/app.rs"));
        state.select_file(99);
        assert_eq!(state.selected_file, Some(1), "out-of-range is ignored");
    }
}
