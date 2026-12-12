//! Terminal UI shell: state, events, and the frame loop.

pub mod api;
pub mod app;
pub mod approval;
pub mod commands;
pub mod events;
pub mod keys;
pub mod render;
pub mod runner;
pub mod state;
pub mod themes;

pub use app::{ChatEntry, ChatSpan, TuiApp};
pub use runner::run_tui;

// ── Slash commands for autocomplete ──────────────────────────────────────────

const SLASH_COMMANDS: &[&str] = &[
    "/help",
    "/quit",
    "/exit",
    "/clear",
    "/diagnose",
    "/repair",
    "/status",
    "/context",
    "/history",
    "/research",
    "/tools",
    "/model",
    "/mode",
    "/agent",
    "/chat",
    "/theme",
];

// ── Application state ────────────────────────────────────────────────────────

/// Messages sent from the TUI to the orchestrator.
#[derive(Debug)]
pub enum TuiAction {
    /// User submitted a prompt.
    Submit(String),
    /// User requested quit.
    Quit,
    /// User requested to interrupt generation.
    Interrupt,
    /// System command issued.
    SystemCommand(String),
    /// Cancel current input.
    CancelInput,
    /// Start a new chat session.
    NewChat,
    /// Clear conversation history.
    ClearHistory,
    /// Toggle sidebar visibility.
    ToggleSidebar,
    /// Cycle to next theme.
    ToggleTheme,
    /// Scroll conversation up.
    ScrollUp,
    /// Scroll conversation down.
    ScrollDown,
    /// Scroll conversation up by half page.
    ScrollPageUp,
    /// Scroll conversation down by half page.
    ScrollPageDown,
    /// Show help overlay.
    ShowHelp,
    /// Open the command palette.
    OpenCommandPalette,
    /// Close the command palette.
    CloseCommandPalette,
    /// Select a command from the palette by index.
    SelectCommand(usize),
    /// Open the settings modal.
    OpenSettings,
    /// Close the settings modal.
    CloseSettings,
    /// Set the TUI layout mode.
    SetLayout(api::TuiLayoutMode),
    /// Set a named theme.
    SetTheme(String),
    /// Open the system editor for multiline input.
    OpenEditor,
}

/// Information about a tool being invoked.
#[derive(Debug, Clone)]
pub struct ToolInfo {
    pub name: String,
    pub arguments: String,
}

/// Result of a tool invocation.
#[derive(Debug, Clone)]
pub struct ToolResultInfo {
    pub name: String,
    pub output: String,
    pub success: bool,
}

/// Messages sent from the orchestrator to the TUI.
#[derive(Debug)]
pub enum TuiEvent {
    /// A batch of tokens streamed from the model (flushed every ~30ms).
    TokenChunk(String),
    /// A tool execution has started.
    ToolStart(ToolInfo),
    /// A tool execution has completed.
    ToolResult(ToolResultInfo),
    /// Model finished its response.
    ResponseDone,
    /// Status text for the status bar.
    Status(String),
    /// A precise status tick for metrics (like TTFT updates).
    StatusUpdate(String),
    /// System message (info/warning).
    SystemMessage(String),
    /// Signals the start of actual token generation (locks TTFT).
    GenerationStarted,
    // Visible heartbeat while model is streaming non-token/tool-only deltas.
    StreamingHeartbeat(String),
    /// Updates the token context HUD (current_tokens, max_tokens).
    ContextUpdate(usize, usize),
    /// Wipe visual UI memory.
    ClearHistory,
    /// Theme was changed.
    ThemeChanged(state::ThemeName),
    /// Full context snapshot for sidebar and status bar.
    ContextSnapshot {
        tokens_used: usize,
        max_tokens: usize,
        files: Vec<api::ContextFileEntry>,
        model_name: String,
        exec_mode: String,
        connection: api::ConnectionState,
    },
}
