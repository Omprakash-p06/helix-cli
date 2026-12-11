//! Keyboard handling for the TUI shell.

use std::time::Instant;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc;
use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;

use crate::tui::app::{InputMode, TuiApp};
use crate::tui::{TuiAction, commands, state};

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

pub(super) fn handle_key_event(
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
    use super::{LoopAction, handle_key_event};
    use crate::tui::api;
    use crate::tui::app::TuiApp;
    use crate::tui::render::truncate_preview_preserving_utf8;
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
