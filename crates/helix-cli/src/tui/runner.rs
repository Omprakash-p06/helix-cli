//! TUI terminal setup, frame loop, and shutdown handling.

use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use crossterm::{
    event::{self, Event},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    style::{Color, Modifier, Style},
};
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;
use tui_input::Input;

use crate::tui::api;
use crate::tui::app::TuiApp;
use crate::tui::keys::{LoopAction, handle_key_event};
use crate::tui::render::{draw, truncate_preview_preserving_utf8};
use crate::tui::state;
use crate::tui::{ChatSpan, TuiAction, TuiEvent};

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
