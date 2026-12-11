pub mod api;
pub mod approval;
pub mod commands;
pub mod events;
pub mod render;
pub mod state;
pub mod themes;
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use render::*;
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;
use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;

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

#[derive(Debug, Clone, PartialEq)]
enum InputMode {
    Normal,
    Preview,
    Help,
    Settings,
}

/// A styled span within a chat entry.
#[derive(Debug, Clone)]
pub struct ChatSpan {
    pub text: String,
    pub style: Style,
}

/// A message in the chat history.
#[derive(Debug, Clone)]
pub struct ChatEntry {
    pub role: String,
    pub content: String,
    /// Pre-parsed styled spans for rich rendering (think blocks, etc.).
    pub spans: Vec<ChatSpan>,
    pub tool_id: Option<u64>,
}

pub struct TuiApp {
    input: Input,
    input_mode: InputMode,
    multiline_buffer: Vec<String>,
    chat_history: Vec<ChatEntry>,
    /// Current streaming content (accumulated tokens).
    streaming_content: String,
    /// Pre-parsed spans for the current streaming content.
    streaming_spans: Vec<ChatSpan>,
    /// Whether we are currently inside a <think> block.
    in_think_block: bool,
    // Optional heartbeat line shown when generation has no visible token chunk yet.
    streaming_heartbeat: Option<String>,
    /// Whether the model is currently generating.
    is_generating: bool,
    /// Toggle visibility of thinking blocks (Ctrl+T).
    show_thoughts: bool,
    scroll_offset: u16,
    max_scroll_offset: u16,
    status_text: String,
    no_color: bool,
    command_history: Vec<String>,
    history_index: Option<usize>,
    ttft_start: Option<Instant>,
    ttft_locked: Option<Duration>,
    pub cwd: String,
    pub current_tokens: usize,
    pub max_tokens: usize,
    animations: state::AnimationState,
    // ── Phase 19/26 additions ──
    layout_mode: api::TuiLayoutMode,
    sidebar_visible: bool,
    sidebar_tab: state::SidebarTab,
    tool_timeline: Vec<state::ToolTimelineEntry>,
    collapsed_tools: Vec<u64>,
    model_name: String,
    exec_mode_label: String,
    connection_label: String,
    current_theme: state::ThemeName,
    settings: state::SettingsState,
    // Helix state tracking
    last_helix_command: Option<String>,
    suppress_ghost_suggestion: bool,
    command_palette: state::CommandPaletteState,
}

impl std::fmt::Debug for TuiApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TuiApp")
            .field("cwd", &self.cwd)
            .field("model_name", &self.model_name)
            .field("exec_mode_label", &self.exec_mode_label)
            .finish_non_exhaustive()
    }
}

impl TuiApp {
    pub fn new(layout_mode: api::TuiLayoutMode) -> Self {
        let no_color = std::env::var("NO_COLOR").is_ok();
        Self {
            input: Input::default(),
            input_mode: InputMode::Normal,
            multiline_buffer: Vec::new(),
            chat_history: Vec::new(),
            streaming_content: String::new(),
            streaming_spans: Vec::new(),
            in_think_block: false,
            streaming_heartbeat: None,
            is_generating: false,
            show_thoughts: true,
            scroll_offset: 0,
            max_scroll_offset: 0,
            status_text: String::from("Ready"),
            no_color,
            command_history: Vec::new(),
            history_index: None,
            ttft_start: None,
            ttft_locked: None,
            cwd: Self::get_formatted_cwd(),
            current_tokens: 0,
            max_tokens: 8192,
            animations: state::AnimationState::new(),
            layout_mode,
            sidebar_visible: true,
            sidebar_tab: state::SidebarTab::ContextFiles,
            tool_timeline: Vec::new(),
            collapsed_tools: Vec::new(),
            model_name: String::new(),
            exec_mode_label: String::new(),
            connection_label: String::from("connecting"),
            current_theme: state::ThemeName::Dark,
            settings: state::SettingsState::new(),
            last_helix_command: None,
            suppress_ghost_suggestion: false,
            command_palette: state::CommandPaletteState {
                visible: false,
                commands: commands::default_commands(),
                selected_index: 0,
                filter: String::new(),
            },
        }
    }

    fn get_formatted_cwd() -> String {
        if let Ok(path) = std::env::current_dir() {
            let mut path_str = path.to_string_lossy().to_string();
            if let Ok(home) = std::env::var("HOME")
                && path_str.starts_with(&home)
            {
                path_str = path_str.replacen(&home, "~", 1);
            }
            path_str
        } else {
            "~".to_string()
        }
    }

    /// Get ghost autocomplete suggestion based on current input.
    fn ghost_suggestion(&self) -> Option<String> {
        if self.suppress_ghost_suggestion {
            return None;
        }

        let current = self.input.value();

        // Helix Autofill logic: suggest next workflow step based on last command
        if current.is_empty() {
            if let Some(last) = &self.last_helix_command {
                let next = if last.starts_with("/diagnose") {
                    "/repair"
                } else if last.starts_with("/repair") {
                    "/status"
                } else if last.starts_with("/research") {
                    "/agent"
                } else {
                    return None;
                };
                return Some(next.to_string());
            }
            return None;
        }

        if current.starts_with('/') {
            // Check legacy SLASH_COMMANDS first
            let cmds = commands::default_commands();

            // Check registry names for inline ghost text first.
            if let Some(cmd) = commands::match_partial(&cmds, current)
                && cmd.name.starts_with(current)
                && cmd.name != current
            {
                return Some(cmd.name[current.len()..].to_string());
            }

            // Then check legacy slash commands.
            for cmd in SLASH_COMMANDS {
                if cmd.starts_with(current) && *cmd != current {
                    return Some(cmd[current.len()..].to_string());
                }
            }
        }
        // History-based suggestion
        for prev in self.command_history.iter().rev() {
            if prev.starts_with(current) && prev != current {
                return Some(prev[current.len()..].to_string());
            }
        }
        None
    }

    fn submit_input(&mut self) -> Option<String> {
        let text = if self.multiline_buffer.is_empty() {
            self.input.value().to_string()
        } else {
            self.multiline_buffer.push(self.input.value().to_string());
            let full = self.multiline_buffer.join("\n");
            self.multiline_buffer.clear();
            full
        };

        let trimmed = text.trim().to_string();
        self.input.reset();
        self.suppress_ghost_suggestion = false;

        if trimmed.is_empty() {
            return None;
        }

        // Track native commands for autofill
        if trimmed.starts_with('/') {
            self.last_helix_command = Some(trimmed.clone());
        }

        self.command_history.push(trimmed.clone());
        self.history_index = None;
        self.push_chat_entry(
            "user",
            trimmed.clone(),
            vec![ChatSpan {
                text: trimmed.clone(),
                style: Style::default(),
            }],
            None,
        );
        // Follow the latest message after submission so new responses stay visible.
        self.scroll_offset = 0;
        Some(trimmed)
    }

    fn add_newline(&mut self) {
        self.multiline_buffer.push(self.input.value().to_string());
        self.input.reset();
    }

    /// Append a token chunk to streaming content, parsing <think>/</think> tags
    /// to build styled spans in real time.
    fn append_token_chunk(&mut self, chunk: &str) {
        self.streaming_heartbeat = None;
        self.streaming_content.push_str(chunk);

        // Re-parse the entire streaming content into spans.
        // This is simpler and correct vs. incremental parsing across chunk boundaries.
        self.streaming_spans.clear();
        self.in_think_block = false;

        let normal_style = if self.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::Blue)
        };
        let think_style = if self.no_color {
            Style::default().add_modifier(Modifier::DIM)
        } else {
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::DIM)
        };

        let content = self.streaming_content.clone();
        let mut remaining = content.as_str();

        while !remaining.is_empty() {
            if self.in_think_block {
                if let Some(end_pos) = remaining.find("</think>") {
                    let think_text = &remaining[..end_pos];
                    if !think_text.is_empty() {
                        self.streaming_spans.push(ChatSpan {
                            text: think_text.to_string(),
                            style: think_style,
                        });
                    }
                    remaining = &remaining[(end_pos + 8)..]; // skip "</think>"
                    self.in_think_block = false;
                } else {
                    // Still inside think block, no closing tag yet
                    self.streaming_spans.push(ChatSpan {
                        text: remaining.to_string(),
                        style: think_style,
                    });
                    break;
                }
            } else {
                if let Some(start_pos) = remaining.find("<think>") {
                    let before = &remaining[..start_pos];
                    if !before.is_empty() {
                        self.streaming_spans.push(ChatSpan {
                            text: before.to_string(),
                            style: normal_style,
                        });
                    }
                    remaining = &remaining[(start_pos + 7)..]; // skip "<think>"
                    self.in_think_block = true;
                } else {
                    self.streaming_spans.push(ChatSpan {
                        text: remaining.to_string(),
                        style: normal_style,
                    });
                    break;
                }
            }
        }
    }

    /// Finalize the current streaming content into a ChatEntry with spans.
    fn finalize_streaming(&mut self) {
        if !self.streaming_content.is_empty() {
            // Strip <think>/</think> tags from the content string for plain-text fallback
            let clean_content = self
                .streaming_content
                .replace("<think>", "")
                .replace("</think>", "");

            self.push_chat_entry(
                "assistant",
                clean_content,
                self.streaming_spans.clone(),
                None,
            );
            self.streaming_content.clear();
            self.streaming_spans.clear();
            self.streaming_heartbeat = None;
            self.in_think_block = false;
        }
    }

    fn push_chat_entry(
        &mut self,
        role: impl Into<String>,
        content: String,
        spans: Vec<ChatSpan>,
        tool_id: Option<u64>,
    ) {
        self.chat_history.push(ChatEntry {
            role: role.into(),
            content,
            spans,
            tool_id,
        });
        let message_index = self.chat_history.len().saturating_sub(1);
        self.animations.register_message_fade(message_index);
    }

    fn is_thinking(&self) -> bool {
        self.is_generating && self.streaming_content.is_empty()
    }

    fn theme_colors(&self) -> themes::ThemeColorSet {
        self.current_theme.colors()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "Animated token counter is clamped to non-negative max_tokens for HUD display"
    )]
    #[expect(
        clippy::cast_sign_loss,
        reason = "Animated token counter is clamped to >= 0.0 before casting to usize"
    )]
    #[expect(
        clippy::cast_precision_loss,
        reason = "Display gauge precision loss at 2^24 tokens is acceptable for HUD interpolation"
    )]
    fn animated_tokens_display(&self) -> usize {
        self.animations
            .animated_tokens
            .round()
            .clamp(0.0, self.max_tokens as f32) as usize
    }

    fn on_tick(&mut self, dt: Duration) {
        let throbber = if self.is_thinking() {
            state::ThrobberMode::Active
        } else {
            state::ThrobberMode::Idle
        };
        self.animations.on_tick(throbber, self.current_tokens, dt);
    }

    fn sync_settings_from_app(&mut self) {
        self.settings.model_name = if self.model_name.is_empty() {
            "gpt-oss-20b".to_string()
        } else {
            self.model_name.clone()
        };
        self.settings.exec_mode = if self.exec_mode_label.is_empty() {
            "chat".to_string()
        } else {
            self.exec_mode_label.clone()
        };
        self.settings.token_limit_input = self.max_tokens.to_string();
        self.settings.theme = self.current_theme;
        self.settings.sidebar_visible = self.sidebar_visible;
        self.settings.trust_level = self.settings.permission_tier.to_trust_level();
    }

    fn apply_settings_to_app(&mut self) {
        self.model_name = self.settings.model_name.clone();
        self.exec_mode_label = self.settings.exec_mode.clone();
        if let Ok(limit) = self.settings.token_limit_input.parse::<usize>() {
            self.max_tokens = limit.max(1);
        }
        self.current_theme = self.settings.theme;
        self.sidebar_visible = self.settings.sidebar_visible;
        self.settings.trust_level = self.settings.permission_tier.to_trust_level();
    }

    pub fn toggle_tool_collapsed(&mut self, id: u64) {
        if let Some(pos) = self.collapsed_tools.iter().position(|&x| x == id) {
            self.collapsed_tools.remove(pos);
        } else {
            self.collapsed_tools.push(id);
        }
    }

    pub fn is_tool_collapsed(&self, id: u64) -> bool {
        self.collapsed_tools.contains(&id)
    }
}

// ── Drawing ──────────────────────────────────────────────────────────────────

// ── TUI runner ───────────────────────────────────────────────────────────────

/// Run the TUI event loop. Returns channels for communication with the orchestrator.
///
/// - `layout_mode`: the initial layout mode (Wide or Compact).
/// - `action_rx`: orchestrator reads user actions (Submit / Quit) from this.
/// - `event_tx`: orchestrator sends streaming events (Token, ToolCall, etc.) to this.
pub async fn run_tui(
    layout_mode: api::TuiLayoutMode,
) -> io::Result<(
    mpsc::UnboundedReceiver<TuiAction>,
    mpsc::UnboundedSender<TuiEvent>,
)> {
    let (action_tx, action_rx) = mpsc::unbounded_channel::<TuiAction>();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<TuiEvent>();

    tokio::spawn(async move {
        // Setup terminal
        if let Err(err) = enable_raw_mode() {
            eprintln!("[TUI] Failed to enable raw mode: {err}");
            return;
        }
        let mut stdout = io::stdout();
        if let Err(err) = execute!(stdout, EnterAlternateScreen) {
            eprintln!("[TUI] Failed to enter alternate screen: {err}");
            if let Err(cleanup_err) = disable_raw_mode() {
                eprintln!("[TUI] Failed to disable raw mode: {cleanup_err}");
            }
            return;
        }
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = match Terminal::new(backend) {
            Ok(term) => term,
            Err(err) => {
                eprintln!("[TUI] Failed to create terminal: {err}");
                if let Err(cleanup_err) = disable_raw_mode() {
                    eprintln!("[TUI] Failed to disable raw mode: {cleanup_err}");
                }
                return;
            }
        };

        let mut app = TuiApp::new(layout_mode);
        let (input_tx, mut input_rx) = mpsc::unbounded_channel::<Event>();
        let stop_input = Arc::new(AtomicBool::new(false));
        let stop_input_reader = Arc::clone(&stop_input);

        tokio::task::spawn_blocking(move || {
            while !stop_input_reader.load(Ordering::Relaxed) {
                if event::poll(Duration::from_millis(16)).unwrap_or(false)
                    && let Ok(ev) = event::read()
                    && input_tx.send(ev).is_err()
                {
                    break;
                }
            }
        });

        let mut tick = tokio::time::interval(Duration::from_millis(33));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut last_tick = Instant::now();

        loop {
            // Draw
            if let Err(err) = terminal.draw(|f| draw(f, &mut app)) {
                eprintln!("[TUI] Failed to draw frame: {err}");
                break;
            }

            tokio::select! {
                _ = tick.tick() => {
                    let now = Instant::now();
                    let dt = now.saturating_duration_since(last_tick);
                    last_tick = now;
                    app.on_tick(dt);
                }

                Some(ev) = input_rx.recv() => {
                    match ev {
                        Event::Key(key) => {
                            match handle_key_event(&mut app, key, &action_tx) {
                                LoopAction::Quit => break,
                                LoopAction::OpenEditor => {
                                    use std::fs::File;
                                    use std::io::Write;
                                    use std::process::Command;

                                    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "nano".to_string());
                                    let tmp_dir = std::env::temp_dir();
                                    let file_path = tmp_dir.join(format!("helix_input_{}.md", std::process::id()));

                                    let current_text = if app.multiline_buffer.is_empty() {
                                        app.input.value().to_string()
                                    } else {
                                        let mut lines = app.multiline_buffer.clone();
                                        lines.push(app.input.value().to_string());
                                        lines.join("\n")
                                    };

                                    if let Ok(mut file) = File::create(&file_path)
                                        && let Err(write_err) = file.write_all(current_text.as_bytes())
                                    {
                                        eprintln!("[TUI] Failed to write editor buffer: {write_err}");
                                    }

                                    if let Err(suspend_err) = disable_raw_mode() {
                                        eprintln!("[TUI] Failed to disable raw mode: {suspend_err}");
                                    }
                                    if let Err(leave_err) =
                                        execute!(terminal.backend_mut(), LeaveAlternateScreen)
                                    {
                                        eprintln!("[TUI] Failed to leave alternate screen: {leave_err}");
                                    }
                                    if let Err(editor_err) = Command::new(editor).arg(&file_path).status()
                                    {
                                        eprintln!("[TUI] Failed to launch editor: {editor_err}");
                                    }
                                    if let Err(resume_err) = enable_raw_mode() {
                                        eprintln!("[TUI] Failed to enable raw mode: {resume_err}");
                                    }
                                    if let Err(reenter_err) =
                                        execute!(terminal.backend_mut(), EnterAlternateScreen)
                                    {
                                        eprintln!("[TUI] Failed to enter alternate screen: {reenter_err}");
                                    }
                                    if let Err(clear_err) = terminal.clear() {
                                        eprintln!("[TUI] Failed to clear terminal: {clear_err}");
                                    }

                                    if let Ok(content) = std::fs::read_to_string(&file_path) {
                                        let mut lines: Vec<String> = content.lines().map(String::from).collect();
                                        if lines.is_empty() {
                                            app.multiline_buffer.clear();
                                            app.input.reset();
                                        } else {
                                            let last = lines.pop().unwrap_or_default();
                                            app.multiline_buffer = lines;
                                            app.input = Input::new(last);
                                        }
                                        if let Err(err) = std::fs::remove_file(&file_path) {
                                            eprintln!("[TUI] Failed to remove editor buffer: {err}");
                                        }
                                    }
                                    app.status_text = "Editor closed".to_string();
                                }
                                LoopAction::Continue => {}
                            }
                        }
                        Event::Resize(_, _) => {}
                        _ => {}
                    }
                }

                Some(tui_event) = event_rx.recv() => {
                    match tui_event {
                        TuiEvent::TokenChunk(chunk) => {
                            app.is_generating = true;
                            app.append_token_chunk(&chunk);
                        }
                        TuiEvent::ResponseDone => {
                            app.finalize_streaming();
                            app.is_generating = false;
                            app.streaming_heartbeat = None;
                            app.ttft_start = None;
                            app.ttft_locked = None;
                            app.status_text = "Ready".to_string();
                        }
                        TuiEvent::ToolStart(info) => {
                            app.status_text = format!("🔧 Executing {}...", info.name);
                            let content = format!("Executing `{}`...", info.name);
                            let tool_id = app.tool_timeline.len() as u64;

                            app.push_chat_entry(
                                "tool_start",
                                content.clone(),
                                vec![ChatSpan {
                                    text: content,
                                    style: if app.no_color {
                                        Style::default().add_modifier(Modifier::DIM)
                                    } else {
                                        Style::default().fg(Color::Cyan)
                                    },
                                }],
                                Some(tool_id),
                            );

                            // Add to tool_timeline
                            app.tool_timeline.push(state::ToolTimelineEntry::new(
                                tool_id,
                                info.name.clone(),
                                truncate_preview_preserving_utf8(&info.arguments, 50),
                            ));
                            app.animations.register_tool_running(tool_id);
                        }
                        TuiEvent::ToolResult(result) => {
                            let icon = if result.success { "✓" } else { "✗" };
                            let truncated = truncate_preview_preserving_utf8(&result.output, 200);
                            let content = format!("{} {} → {}", icon, result.name, truncated);
                            app.push_chat_entry(
                                "tool",
                                content.clone(),
                                vec![ChatSpan {
                                    text: content,
                                    style: if app.no_color {
                                        Style::default()
                                    } else {
                                        Style::default().fg(Color::Yellow)
                                    },
                                }],
                                None,
                            );

                            // Update tool_timeline
                            if let Some(entry) = app.tool_timeline.iter_mut().rev().find(|e| {
                                e.name == result.name && e.status == state::ToolTimelineStatus::Running
                            }) {
                                let outcome = if result.success {
                                    state::ToolOutcome::Success
                                } else {
                                    state::ToolOutcome::Failure
                                };
                                entry.mark_finished(outcome);
                                app.animations.register_tool_finished(entry.id, outcome);
                            }
                        }
                        TuiEvent::Status(text) => {
                            app.status_text = text;
                        }
                        TuiEvent::StatusUpdate(text) => {
                            // Only update status text if TTFT hasn't locked yet
                            if app.ttft_locked.is_none() {
                                app.status_text = text;
                            }
                        }
                        TuiEvent::GenerationStarted => {
                            if let Some(start) = app.ttft_start
                                && app.ttft_locked.is_none() {
                                    let duration = start.elapsed();
                                    app.ttft_locked = Some(duration);
                                    let secs = duration.as_secs_f32();
                                    app.status_text = format!("Generating... [TTFT: {:.2}s]", secs);
                                }
                        }
                        TuiEvent::StreamingHeartbeat(text) => {
                            app.is_generating = true;
                            app.streaming_heartbeat = Some(text);
                        }
                        TuiEvent::ContextUpdate(current, max) => {
                            app.current_tokens = current;
                            app.max_tokens = max;
                        }
                        TuiEvent::ClearHistory => {
                            app.chat_history.clear();
                            app.tool_timeline.clear();
                            app.scroll_offset = 0;
                            app.max_scroll_offset = 0;
                            app.animations = state::AnimationState::new();
                        }
                        TuiEvent::SystemMessage(msg) => {
                            app.push_chat_entry(
                                "system",
                                msg.clone(),
                                vec![ChatSpan {
                                    text: msg,
                                    style: if app.no_color {
                                        Style::default()
                                    } else {
                                        Style::default().fg(Color::DarkGray)
                                    },
                                }],
                                None,
                            );
                        }
                        TuiEvent::ThemeChanged(theme) => {
                            app.current_theme = theme;
                            app.settings.theme = theme;
                        }
                        TuiEvent::ContextSnapshot {
                            tokens_used,
                            max_tokens,
                            files: _files,
                            model_name,
                            exec_mode,
                            connection,
                        } => {
                            app.current_tokens = tokens_used;
                            app.max_tokens = max_tokens;
                            app.model_name = model_name;
                            app.exec_mode_label = exec_mode;
                            app.connection_label = connection.to_string();
                            app.sync_settings_from_app();
                        }
                    }
                }
            }
        }

        stop_input.store(true, Ordering::Relaxed);
        // Cleanup terminal
        if let Err(err) = disable_raw_mode() {
            eprintln!("[TUI] Failed to disable raw mode: {err}");
        }
        if let Err(err) = execute!(terminal.backend_mut(), LeaveAlternateScreen) {
            eprintln!("[TUI] Failed to leave alternate screen: {err}");
        }
        if let Err(err) = terminal.show_cursor() {
            eprintln!("[TUI] Failed to show cursor: {err}");
        }
    });

    Ok((action_rx, event_tx))
}

/// Send a TUI action, reporting a closed channel instead of dropping it silently.
fn send_action(tx: &mpsc::UnboundedSender<TuiAction>, action: TuiAction) {
    if tx.send(action).is_err() {
        eprintln!("[TUI] Action channel closed; dropping action.");
    }
}

/// Handle a key event. Returns false if the app should quit.
#[derive(Debug, PartialEq, Eq)]
pub enum LoopAction {
    Continue,
    Quit,
    OpenEditor,
}

fn handle_key_event(
    app: &mut TuiApp,
    key: KeyEvent,
    action_tx: &mpsc::UnboundedSender<TuiAction>,
) -> LoopAction {
    match app.input_mode {
        InputMode::Help => {
            // Any key leaves help mode.
            app.input_mode = InputMode::Normal;
        }
        InputMode::Preview => match key.code {
            KeyCode::Enter => {
                app.input_mode = InputMode::Normal;
                if let Some(text) = app.submit_input() {
                    send_action(action_tx, TuiAction::Submit(text));
                    app.status_text = "Generating...".to_string();
                    app.is_generating = true;
                    app.ttft_start = Some(Instant::now());
                    app.ttft_locked = None;
                }
            }
            KeyCode::Esc => {
                app.input_mode = InputMode::Normal;
            }
            _ => {}
        },
        InputMode::Settings => match key.code {
            KeyCode::Esc => {
                app.input_mode = InputMode::Normal;
                app.settings.active_modal = false;
                send_action(action_tx, TuiAction::CloseSettings);
            }
            KeyCode::Up => {
                app.settings.prev_category();
            }
            KeyCode::Down => {
                app.settings.next_category();
            }
            KeyCode::Left => {
                app.settings.prev_detail();
            }
            KeyCode::Right => {
                app.settings.next_detail();
            }
            KeyCode::Enter => {
                match app.settings.selected_category() {
                    state::SettingsCategory::General => {
                        if app.settings.selected_detail == 1 {
                            app.settings.exec_mode = if app.settings.exec_mode == "chat" {
                                "agentic".to_string()
                            } else {
                                "chat".to_string()
                            };
                        }
                    }
                    state::SettingsCategory::Interface => match app.settings.selected_detail {
                        0 => app.settings.theme = app.settings.theme.next(),
                        1 => app.settings.sidebar_visible = !app.settings.sidebar_visible,
                        _ => {}
                    },
                    state::SettingsCategory::Security => {
                        app.settings.permission_tier = app.settings.permission_tier.next();
                        app.settings.trust_level = app.settings.permission_tier.to_trust_level();
                    }
                }
                app.apply_settings_to_app();
                app.status_text = format!("Updated {}", app.settings.selected_category().title());
            }
            KeyCode::Backspace => {
                if matches!(
                    app.settings.selected_category(),
                    state::SettingsCategory::General
                ) && app.settings.selected_detail == 2
                {
                    app.settings.token_limit_input.pop();
                    if app.settings.token_limit_input.is_empty() {
                        app.settings.token_limit_input = "0".to_string();
                    }
                    app.apply_settings_to_app();
                }
            }
            KeyCode::Char(c) => {
                if matches!(
                    app.settings.selected_category(),
                    state::SettingsCategory::General
                ) {
                    match app.settings.selected_detail {
                        0 => {
                            if !key.modifiers.contains(KeyModifiers::CONTROL) {
                                app.settings.model_name.push(c);
                            }
                        }
                        2 if c.is_ascii_digit() => {
                            if app.settings.token_limit_input == "0" {
                                app.settings.token_limit_input.clear();
                            }
                            app.settings.token_limit_input.push(c);
                            app.apply_settings_to_app();
                            app.status_text =
                                format!("Token limit: {}", app.settings.token_limit_input);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        },
        InputMode::Normal => {
            if app.command_palette.visible && !app.command_palette.commands.is_empty() {
                match key.code {
                    KeyCode::Up => {
                        if app.command_palette.selected_index > 0 {
                            app.command_palette.selected_index -= 1;
                        } else {
                            app.command_palette.selected_index =
                                app.command_palette.commands.len().saturating_sub(1);
                        }
                        return LoopAction::Continue;
                    }
                    KeyCode::Down => {
                        app.command_palette.selected_index = (app.command_palette.selected_index
                            + 1)
                            % app.command_palette.commands.len();
                        return LoopAction::Continue;
                    }
                    KeyCode::Enter => {
                        let cmd = app.command_palette.commands[app.command_palette.selected_index]
                            .clone();
                        send_action(action_tx, TuiAction::SystemCommand(cmd.name));
                        app.input.reset();
                        app.command_palette.visible = false;
                        return LoopAction::Continue;
                    }
                    KeyCode::Esc => {
                        app.command_palette.visible = false;
                        return LoopAction::Continue;
                    }
                    _ => {}
                }
            }
            match key.code {
                // Ctrl+C = interrupt generation or quit
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    if app.is_generating {
                        send_action(action_tx, TuiAction::Interrupt);
                        app.status_text = "Interrupting...".to_string();
                        return LoopAction::Continue; // Don't quit, just interrupt
                    } else {
                        send_action(action_tx, TuiAction::Quit);
                        return LoopAction::Quit;
                    }
                }
                // Ctrl+D = quit
                KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    send_action(action_tx, TuiAction::Quit);
                    return LoopAction::Quit;
                }

                // Ctrl+T = toggle think block visibility
                KeyCode::Char('t') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    app.show_thoughts = !app.show_thoughts;
                    app.status_text = if app.show_thoughts {
                        "Thinking blocks: visible".to_string()
                    } else {
                        "Thinking blocks: hidden".to_string()
                    };
                }

                // Ctrl+B = toggle sidebar
                KeyCode::Char('b') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    app.sidebar_visible = !app.sidebar_visible;
                    app.settings.sidebar_visible = app.sidebar_visible;
                    app.status_text = if app.sidebar_visible {
                        "Sidebar: visible".to_string()
                    } else {
                        "Sidebar: hidden".to_string()
                    };
                }

                // Ctrl+L = switch sidebar tab
                KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    app.sidebar_tab = app.sidebar_tab.toggle();
                    app.status_text = match app.sidebar_tab {
                        state::SidebarTab::ContextFiles => "Sidebar: Context Files".to_string(),
                        state::SidebarTab::ToolTimeline => "Sidebar: Tool Timeline".to_string(),
                    };
                }

                // Ctrl+E = open external editor
                KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return LoopAction::OpenEditor;
                }

                KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    app.sync_settings_from_app();
                    app.settings.active_modal = true;
                    app.input_mode = InputMode::Settings;
                    send_action(action_tx, TuiAction::OpenSettings);
                    app.status_text = "Settings opened".to_string();
                }

                // Alt+Enter = submit (go to preview)
                KeyCode::Enter if key.modifiers.contains(KeyModifiers::ALT) => {
                    let current = app.input.value().to_string();
                    if !current.trim().is_empty() || !app.multiline_buffer.is_empty() {
                        // Check for slash commands — submit directly without preview
                        let full_text = if app.multiline_buffer.is_empty() {
                            current
                        } else {
                            let mut lines = app.multiline_buffer.clone();
                            lines.push(current);
                            lines.join("\n")
                        };

                        let trimmed = full_text.trim();
                        if trimmed == "/quit" || trimmed == "/exit" {
                            send_action(action_tx, TuiAction::Quit);
                            return LoopAction::Quit;
                        } else if trimmed == "/help" {
                            app.input_mode = InputMode::Help;
                            app.input.reset();
                            app.multiline_buffer.clear();
                        } else if trimmed.starts_with('/') {
                            send_action(action_tx, TuiAction::SystemCommand(trimmed.to_string()));
                            app.input.reset();
                            app.multiline_buffer.clear();
                        } else if let Some(text) = app.submit_input() {
                            send_action(action_tx, TuiAction::Submit(text));
                            app.status_text = "Generating...".to_string();
                            app.is_generating = true;
                            app.ttft_start = Some(Instant::now());
                            app.ttft_locked = None;
                        }
                    }
                }

                // Enter = newline (multiline input)
                KeyCode::Enter => {
                    app.add_newline();
                }

                // Escape clears the suggestion without clearing the typed text.
                KeyCode::Esc => {
                    app.suppress_ghost_suggestion = true;
                }

                // Tab or Right = accept ghost suggestion
                KeyCode::Tab | KeyCode::Right => {
                    let current = app.input.value().to_string();
                    if let Some(suggestion) = app.ghost_suggestion() {
                        let completed = format!("{}{}", current, suggestion);
                        app.input = Input::new(completed);
                        app.suppress_ghost_suggestion = false;
                    } else if current.starts_with('/') {
                        if let Some(command) =
                            commands::match_partial(&commands::default_commands(), &current)
                        {
                            app.input = Input::new(command.name);
                            app.suppress_ghost_suggestion = false;
                        }
                    } else if key.code == KeyCode::Right {
                        app.input.handle_event(&Event::Key(key));
                    }
                }

                // Up = scroll chat history if input empty; else history navigation
                KeyCode::Up => {
                    if app.input.value().is_empty() && app.multiline_buffer.is_empty() {
                        app.scroll_offset = app
                            .scroll_offset
                            .saturating_add(1)
                            .min(app.max_scroll_offset);
                    } else if !app.command_history.is_empty() {
                        app.suppress_ghost_suggestion = false;
                        let idx = match app.history_index {
                            Some(0) => 0,
                            Some(i) => i - 1,
                            None => app.command_history.len().saturating_sub(1),
                        };
                        app.history_index = Some(idx);
                        if let Some(cmd) = app.command_history.get(idx) {
                            app.input = Input::new(cmd.clone());
                        }
                    }
                }

                // Down = scroll chat history if input empty; else forward history navigation
                KeyCode::Down => {
                    if app.input.value().is_empty() && app.multiline_buffer.is_empty() {
                        app.scroll_offset = app.scroll_offset.saturating_sub(1);
                    } else if let Some(idx) = app.history_index {
                        app.suppress_ghost_suggestion = false;
                        if idx + 1 < app.command_history.len() {
                            app.history_index = Some(idx + 1);
                            let cmd = app.command_history[idx + 1].clone();
                            app.input = Input::new(cmd);
                        } else {
                            app.history_index = None;
                            app.input.reset();
                        }
                    }
                }

                // Scroll
                KeyCode::PageUp => {
                    app.scroll_offset = app
                        .scroll_offset
                        .saturating_add(5)
                        .min(app.max_scroll_offset);
                }
                KeyCode::PageDown => {
                    app.scroll_offset = app.scroll_offset.saturating_sub(5);
                }

                // All other keys → tui-input handler
                _ => {
                    app.suppress_ghost_suggestion = false;
                    app.input.handle_event(&Event::Key(key));
                    // Reset scroll on typing
                    app.scroll_offset = 0;
                }
            }
        }
    }
    LoopAction::Continue
}

#[cfg(test)]
mod tests {
    use super::{LoopAction, TuiApp, api, handle_key_event, truncate_preview_preserving_utf8};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use tokio::sync::mpsc;
    use tui_input::Input;

    #[test]
    fn truncates_ascii_preview_with_ellipsis() {
        let input = "a".repeat(250);
        let output = truncate_preview_preserving_utf8(&input, 200);
        assert!(output.ends_with("..."));
        assert_eq!(output.chars().count(), 203);
    }

    #[test]
    fn truncates_unicode_preview_without_breaking_char_boundaries() {
        let input = "│".repeat(250);
        let output = truncate_preview_preserving_utf8(&input, 200);
        assert!(output.ends_with("..."));
        assert_eq!(output.chars().count(), 203);
        assert!(output.starts_with("│││"));
    }

    #[test]
    fn leaves_short_preview_unchanged() {
        let input = "short │ output";
        assert_eq!(truncate_preview_preserving_utf8(input, 200), input);
    }

    #[test]
    fn submit_resets_scroll_offset_to_latest() {
        let mut app = TuiApp::new(api::TuiLayoutMode::Wide);
        app.scroll_offset = 7;
        app.input = Input::new("hello".to_string());

        let submitted = app.submit_input();

        assert_eq!(submitted.as_deref(), Some("hello"));
        assert_eq!(app.scroll_offset, 0);
    }

    #[test]
    fn up_scroll_respects_max_scroll_offset() {
        let mut app = TuiApp::new(api::TuiLayoutMode::Wide);
        app.max_scroll_offset = 2;
        app.scroll_offset = 2;
        let (action_tx, _action_rx) = mpsc::unbounded_channel();

        let keep_running = handle_key_event(
            &mut app,
            KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
            &action_tx,
        );

        assert_eq!(keep_running, LoopAction::Continue);
        assert_eq!(app.scroll_offset, 2);
    }

    #[test]
    fn down_scroll_moves_towards_latest_response() {
        let mut app = TuiApp::new(api::TuiLayoutMode::Wide);
        app.max_scroll_offset = 10;
        app.scroll_offset = 3;
        let (action_tx, _action_rx) = mpsc::unbounded_channel();

        let keep_running = handle_key_event(
            &mut app,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            &action_tx,
        );

        assert_eq!(keep_running, LoopAction::Continue);
        assert_eq!(app.scroll_offset, 2);
    }
}
