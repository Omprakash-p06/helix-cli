//! TUI application state and its presentation-independent behavior.

use std::time::{Duration, Instant};

use ratatui::style::{Color, Modifier, Style};
use tui_input::Input;

use crate::tui::{SLASH_COMMANDS, api, commands, state, themes};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum InputMode {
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
    pub(super) input: Input,
    pub(super) input_mode: InputMode,
    pub(super) multiline_buffer: Vec<String>,
    pub(super) chat_history: Vec<ChatEntry>,
    /// Current streaming content (accumulated tokens).
    pub(super) streaming_content: String,
    /// Pre-parsed spans for the current streaming content.
    pub(super) streaming_spans: Vec<ChatSpan>,
    /// Whether we are currently inside a <think> block.
    pub(super) in_think_block: bool,
    // Optional heartbeat line shown when generation has no visible token chunk yet.
    pub(super) streaming_heartbeat: Option<String>,
    /// Whether the model is currently generating.
    pub(super) is_generating: bool,
    /// Toggle visibility of thinking blocks (Ctrl+T).
    pub(super) show_thoughts: bool,
    pub(super) scroll_offset: u16,
    pub(super) max_scroll_offset: u16,
    pub(super) status_text: String,
    pub(super) no_color: bool,
    pub(super) command_history: Vec<String>,
    pub(super) history_index: Option<usize>,
    pub(super) ttft_start: Option<Instant>,
    pub(super) ttft_locked: Option<Duration>,
    pub cwd: String,
    pub current_tokens: usize,
    pub max_tokens: usize,
    pub(super) animations: state::AnimationState,
    // ── Phase 19/26 additions ──
    pub(super) layout_mode: api::TuiLayoutMode,
    pub(super) sidebar_visible: bool,
    pub(super) sidebar_tab: state::SidebarTab,
    pub(super) tool_timeline: Vec<state::ToolTimelineEntry>,
    pub(super) collapsed_tools: Vec<u64>,
    pub(super) model_name: String,
    pub(super) exec_mode_label: String,
    pub(super) connection_label: String,
    pub(super) current_theme: state::ThemeName,
    pub(super) settings: state::SettingsState,
    // Helix state tracking
    pub(super) last_helix_command: Option<String>,
    pub(super) suppress_ghost_suggestion: bool,
    pub(super) command_palette: state::CommandPaletteState,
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

    pub(super) fn get_formatted_cwd() -> String {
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
    pub(super) fn ghost_suggestion(&self) -> Option<String> {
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

    pub(super) fn submit_input(&mut self) -> Option<String> {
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

    pub(super) fn add_newline(&mut self) {
        self.multiline_buffer.push(self.input.value().to_string());
        self.input.reset();
    }

    /// Append a token chunk to streaming content, parsing <think>/</think> tags
    /// to build styled spans in real time.
    pub(super) fn append_token_chunk(&mut self, chunk: &str) {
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
    pub(super) fn finalize_streaming(&mut self) {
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

    pub(super) fn push_chat_entry(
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

    pub(super) fn is_thinking(&self) -> bool {
        self.is_generating && self.streaming_content.is_empty()
    }

    pub(super) fn theme_colors(&self) -> themes::ThemeColorSet {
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
    pub(super) fn animated_tokens_display(&self) -> usize {
        self.animations
            .animated_tokens
            .round()
            .clamp(0.0, self.max_tokens as f32) as usize
    }

    pub(super) fn on_tick(&mut self, dt: Duration) {
        let throbber = if self.is_thinking() {
            state::ThrobberMode::Active
        } else {
            state::ThrobberMode::Idle
        };
        self.animations.on_tick(throbber, self.current_tokens, dt);
    }

    pub(super) fn sync_settings_from_app(&mut self) {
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

    pub(super) fn apply_settings_to_app(&mut self) {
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
