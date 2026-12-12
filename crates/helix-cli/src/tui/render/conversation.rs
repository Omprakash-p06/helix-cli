//! Conversation transcript rendering.

use super::*;
use crate::tui::ChatSpan;
use crate::tui::app::TuiApp;
use crate::tui::state;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Paragraph, Wrap},
};

pub(super) fn draw_chat_area(frame: &mut Frame, app: &mut TuiApp, area: Rect) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let theme = app.theme_colors();

    // Welcome banner (first time)
    if app.chat_history.is_empty() && !app.is_generating {
        let banner_style = if app.no_color {
            Style::default()
        } else {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        };
        lines.push(Line::from(Span::styled(
            "██╗  ██╗███████╗██╗     ██╗██╗  ██╗",
            banner_style,
        )));
        lines.push(Line::from(Span::styled(
            "██║  ██║██╔════╝██║     ██║╚██╗██╔╝",
            banner_style,
        )));
        lines.push(Line::from(Span::styled(
            "███████║█████╗  ██║     ██║ ╚███╔╝ ",
            banner_style,
        )));
        lines.push(Line::from(Span::styled(
            "██╔══██║██╔══╝  ██║     ██║ ██╔██╗ ",
            banner_style,
        )));
        lines.push(Line::from(Span::styled(
            "██║  ██║███████╗███████╗██║██╔╝ ██╗",
            banner_style,
        )));
        lines.push(Line::from(Span::styled(
            "╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═╝",
            banner_style,
        )));
        lines.push(Line::from(""));
        let subtitle_style = if app.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::DarkGray)
        };
        lines.push(Line::from(Span::styled(
            "Py + Rust Hybrid Agent Stack",
            subtitle_style,
        )));
        lines.push(Line::from(Span::styled(
            "Type a prompt to begin. Enter = newline, Alt+Enter = submit.",
            subtitle_style,
        )));
        lines.push(Line::from(""));
    }

    // Chat history
    for (index, entry) in app.chat_history.iter().enumerate() {
        let opacity = app.animations.message_opacity(index);
        let (prefix, prefix_style) = match entry.role.as_str() {
            "user" => {
                let s = if app.no_color {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(theme.user_message)
                        .add_modifier(Modifier::BOLD)
                };
                ("▶ You: ", s)
            }
            "assistant" => {
                let s = if app.no_color {
                    Style::default()
                } else {
                    Style::default().fg(theme.assistant_message)
                };
                ("◆ Helix: ", s)
            }
            "tool" => {
                let s = if app.no_color {
                    Style::default()
                } else {
                    Style::default().fg(theme.tool_message)
                };
                ("⚙ Tool: ", s)
            }
            "tool_start" => {
                let s = if app.no_color {
                    Style::default().add_modifier(Modifier::DIM)
                } else {
                    Style::default().fg(theme.info)
                };
                ("🔧 ", s)
            }
            "system" => {
                let s = if app.no_color {
                    Style::default()
                } else {
                    Style::default().fg(theme.system_message)
                };
                ("ℹ ", s)
            }
            _ => ("  ", Style::default()),
        };
        let color_pref = if app.no_color {
            state::ColorPreference::NoColor
        } else {
            state::ColorPreference::Colored
        };
        let thought_visibility = if app.show_thoughts {
            state::ThoughtVisibility::Show
        } else {
            state::ThoughtVisibility::Hide
        };
        let prefix_style = apply_animation_style(prefix_style, opacity, color_pref);

        // Handle collapsed tool blocks
        if let Some(tid) = entry.tool_id
            && app.is_tool_collapsed(tid)
        {
            lines.push(Line::from(vec![
                Span::styled(prefix, prefix_style),
                Span::styled(
                    format!("{} [collapsed]", entry.content),
                    apply_animation_style(
                        Style::default().add_modifier(Modifier::DIM),
                        opacity,
                        color_pref,
                    ),
                ),
            ]));
            lines.push(Line::from(""));
            continue;
        }

        // Use spans if available (for assistant entries with think blocks)
        if !entry.spans.is_empty() && entry.role == "assistant" {
            let spans: Vec<ChatSpan> = entry
                .spans
                .iter()
                .cloned()
                .map(|mut span| {
                    span.style = apply_animation_style(span.style, opacity, color_pref);
                    span
                })
                .collect();
            push_multiline_spans_entry(
                &mut lines,
                prefix,
                prefix_style,
                &spans,
                thought_visibility,
            );
        } else {
            push_multiline_plain_entry(&mut lines, prefix, prefix_style, &entry.content);
        }
        lines.push(Line::from(""));
    }

    // Streaming content with live span rendering
    if app.is_generating && !app.streaming_content.is_empty() {
        if !app.streaming_spans.is_empty() {
            let prefix_style = if app.no_color {
                Style::default()
            } else {
                Style::default().fg(theme.assistant_message)
            };
            let thought_visibility = if app.show_thoughts {
                state::ThoughtVisibility::Show
            } else {
                state::ThoughtVisibility::Hide
            };
            push_multiline_spans_entry(
                &mut lines,
                "◆ Helix: ",
                prefix_style,
                &app.streaming_spans,
                thought_visibility,
            );
        } else {
            let style = if app.no_color {
                Style::default()
            } else {
                Style::default().fg(theme.assistant_message)
            };
            push_multiline_plain_entry(&mut lines, "◆ Helix: ", style, &app.streaming_content);
        }
        let indicator = if app.no_color {
            Style::default()
        } else {
            Style::default().fg(Color::DarkGray)
        };
        lines.push(Line::from(Span::styled("  ▍generating...", indicator)));
    } else if app.is_thinking() {
        let spinner_style = if app.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        };
        let message = app.streaming_heartbeat.as_deref().unwrap_or("Thinking...");
        lines.push(Line::from(vec![
            Span::styled("◆ Helix: ", Style::default().fg(theme.assistant_message)),
            Span::styled(
                format!("{} ", app.animations.throbber_state.current_frame()),
                spinner_style,
            ),
            Span::styled(
                message.to_string(),
                if app.no_color {
                    Style::default().add_modifier(Modifier::DIM)
                } else {
                    Style::default()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::DIM)
                },
            ),
        ]));
    } else if app.is_generating
        && let Some(heartbeat) = &app.streaming_heartbeat
    {
        let style = if app.no_color {
            Style::default().add_modifier(Modifier::DIM)
        } else {
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::DIM)
        };
        lines.push(Line::from(Span::styled(
            format!("◆ Helix: {}", heartbeat),
            style,
        )));
    }

    let total_lines = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let visible = area.height.saturating_sub(2);
    let scroll = total_lines.saturating_sub(visible);
    app.max_scroll_offset = scroll;
    if app.scroll_offset > app.max_scroll_offset {
        app.scroll_offset = app.max_scroll_offset;
    }

    let chat = Paragraph::new(Text::from(lines))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" Helix Agent • ⌂ {} ", app.cwd)),
        )
        .wrap(Wrap { trim: false })
        .scroll((scroll.saturating_sub(app.scroll_offset), 0));

    frame.render_widget(chat, area);
}
