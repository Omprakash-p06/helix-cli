//! Frame composition for the TUI shell.

mod conversation;
mod overlays;
mod sidebar;
mod status;

use conversation::draw_chat_area;
use overlays::{draw_help_overlay, draw_preview_overlay, draw_settings_modal};
use sidebar::draw_sidebar;
use status::draw_status_bar;

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use crate::tui::app::{InputMode, TuiApp};
use crate::tui::state;
use crate::tui::{ChatSpan, commands};

pub(super) fn draw(frame: &mut Frame, app: &mut TuiApp) {
    let size = frame.area();
    // Update command palette state based on current input
    let input_val = app.input.value();
    if input_val.starts_with('/') {
        app.command_palette.visible = true;
        app.command_palette.filter = input_val.to_string();
        app.command_palette.commands =
            commands::filter_commands(&commands::default_commands(), &app.command_palette.filter);
        if app.command_palette.selected_index >= app.command_palette.commands.len() {
            app.command_palette.selected_index = 0;
        }
    } else {
        app.command_palette.visible = false;
    }

    // Calculate dynamic input height
    let input_width_est = size.width.saturating_sub(4).max(1);
    let mut input_lines: u16 = 0;
    for line in &app.multiline_buffer {
        let len = u16::try_from(line.len()).unwrap_or(u16::MAX);
        input_lines = input_lines.saturating_add(1 + len / input_width_est);
    }
    let cur_len = u16::try_from(app.input.value().len()).unwrap_or(u16::MAX);
    input_lines = input_lines.saturating_add(1 + cur_len / input_width_est);
    let dynamic_input_height = input_lines.saturating_add(2).clamp(3, 10);

    // Vertical layout: [content area] [input area] [status bar]
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),                       // content area (chat + optional sidebar)
            Constraint::Length(dynamic_input_height), // input area
            Constraint::Length(1),                    // status bar
        ])
        .split(size);

    // Top row: conversation + optional sidebar
    if app.sidebar_visible && size.width > 60 {
        let sidebar_pct = app.layout_mode.sidebar_percent();
        let main_pct = 100 - sidebar_pct;
        let horizontal = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(main_pct),
                Constraint::Percentage(sidebar_pct),
            ])
            .split(chunks[0]);

        draw_chat_area(frame, app, horizontal[0]);
        draw_sidebar(frame, app, horizontal[1]);
    } else {
        draw_chat_area(frame, app, chunks[0]);
    }

    draw_input_area(frame, app, chunks[1]);
    draw_status_bar(frame, app, chunks[2]);

    // Draw preview overlay if in preview mode
    if app.input_mode == InputMode::Preview {
        draw_preview_overlay(frame, app, size);
    } else if app.input_mode == InputMode::Help {
        draw_help_overlay(frame, app, size);
    } else if app.input_mode == InputMode::Settings {
        draw_settings_modal(frame, app, size);
    }
}

pub(super) fn is_think_span(chat_span: &ChatSpan) -> bool {
    chat_span.style.add_modifier == Modifier::DIM || (chat_span.style.fg == Some(Color::DarkGray))
}

pub(super) fn apply_animation_style(
    style: Style,
    opacity: f32,
    color_pref: state::ColorPreference,
) -> Style {
    if opacity >= 0.99 {
        return style;
    }

    let mut animated = style;
    if opacity < 0.67 {
        animated = animated.add_modifier(Modifier::DIM);
    }
    if color_pref == state::ColorPreference::Colored {
        animated = animated.fg(if opacity < 0.34 {
            Color::DarkGray
        } else {
            style.fg.unwrap_or(Color::Gray)
        });
    }
    animated
}

pub(super) fn display_theme_name(theme: state::ThemeName) -> &'static str {
    match theme {
        state::ThemeName::Dark => "Dark",
        state::ThemeName::Light => "Light",
        state::ThemeName::Nord => "Nord",
        state::ThemeName::Gruvbox => "Gruvbox",
        state::ThemeName::Custom => "Custom",
    }
}

pub(super) fn push_multiline_plain_entry(
    lines: &mut Vec<Line<'static>>,
    prefix: &str,
    prefix_style: Style,
    content: &str,
) {
    let clean_content = content.trim_start_matches(['\r', '\n']);
    let continuation_prefix = " ".repeat(prefix.chars().count());
    let mut segments = clean_content.split('\n');

    if let Some(first_segment) = segments.next() {
        lines.push(Line::from(Span::styled(
            format!("{}{}", prefix, first_segment),
            prefix_style,
        )));
    } else {
        lines.push(Line::from(Span::styled(prefix.to_string(), prefix_style)));
    }

    for segment in segments {
        lines.push(Line::from(Span::styled(
            format!("{}{}", continuation_prefix, segment),
            prefix_style,
        )));
    }
}

pub(super) fn push_multiline_spans_entry(
    lines: &mut Vec<Line<'static>>,
    prefix: &str,
    prefix_style: Style,
    spans: &[ChatSpan],
    thought_visibility: state::ThoughtVisibility,
) {
    let continuation_prefix = " ".repeat(prefix.chars().count());
    let mut current_spans: Vec<Span<'static>> =
        vec![Span::styled(prefix.to_string(), prefix_style)];
    let mut has_visible_content = false;

    let mut is_first_visible_text = true;

    for chat_span in spans {
        if thought_visibility == state::ThoughtVisibility::Hide && is_think_span(chat_span) {
            continue;
        }

        let mut text_val = chat_span.text.as_str();
        if is_first_visible_text {
            text_val = text_val.trim_start_matches(['\r', '\n']);
            if text_val.is_empty() {
                continue;
            }
            is_first_visible_text = false;
        }

        let mut remaining = text_val;
        loop {
            if let Some(newline_idx) = remaining.find('\n') {
                let segment = &remaining[..newline_idx];
                if !segment.is_empty() {
                    current_spans.push(Span::styled(segment.to_string(), chat_span.style));
                    has_visible_content = true;
                }
                lines.push(Line::from(std::mem::take(&mut current_spans)));
                current_spans.push(Span::raw(continuation_prefix.clone()));
                remaining = &remaining[(newline_idx + 1)..];
            } else {
                if !remaining.is_empty() {
                    current_spans.push(Span::styled(remaining.to_string(), chat_span.style));
                    has_visible_content = true;
                }
                break;
            }
        }
    }

    if has_visible_content {
        lines.push(Line::from(current_spans));
    }
}

pub(super) fn draw_input_area(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let input_text = app.input.value();
    let theme = app.theme_colors();
    let multiline_indicator = if !app.multiline_buffer.is_empty() {
        format!("[{}+] ", app.multiline_buffer.len())
    } else {
        String::new()
    };

    let mut spans = vec![
        Span::styled(
            format!("{}> ", multiline_indicator),
            if app.no_color {
                Style::default()
            } else {
                Style::default().fg(theme.user_message)
            },
        ),
        Span::raw(input_text),
    ];

    // Ghost autocomplete
    if let Some(suggestion) = app.ghost_suggestion() {
        spans.push(Span::styled(
            suggestion,
            if app.no_color {
                Style::default().add_modifier(Modifier::DIM)
            } else {
                Style::default().fg(Color::DarkGray)
            },
        ));
    }

    let animated_tokens = app.animated_tokens_display();
    let filled = if app.max_tokens > 0 {
        let capped = animated_tokens.min(app.max_tokens);
        ((capped.saturating_mul(10).saturating_add(app.max_tokens / 2)) / app.max_tokens).min(10)
    } else {
        0
    };
    let empty = 10usize.saturating_sub(filled);
    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(empty));
    let hud = format!(" [{}/{} tok] {} ", animated_tokens, app.max_tokens, bar);

    let input_widget = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::ALL)
            .title_top(
                Line::from(" Input (Enter=nl, Alt+Enter=sub, Ctrl+E=editor) ")
                    .alignment(Alignment::Left),
            )
            .title_top(Line::from(hud).alignment(Alignment::Right)),
    );

    frame.render_widget(input_widget, area);

    // Cursor position
    let indicator_len = u16::try_from(multiline_indicator.len()).unwrap_or(u16::MAX);
    let cursor_offset = u16::try_from(app.input.visual_cursor()).unwrap_or(u16::MAX);
    let cursor_x = area
        .x
        .saturating_add(1)
        .saturating_add(indicator_len)
        .saturating_add(2)
        .saturating_add(cursor_offset);
    let cursor_y = area.y + 1;
    frame.set_cursor_position((cursor_x, cursor_y));
}

pub(super) fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

pub(super) fn truncate_preview_preserving_utf8(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}...", &input[..idx]),
        None => input.to_string(),
    }
}
