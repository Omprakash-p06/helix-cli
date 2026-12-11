//! Modal overlays: help, settings, and input preview.

use super::*;
use crate::tui::app::TuiApp;
use crate::tui::state;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

pub(super) fn draw_help_overlay(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let block = Block::default()
        .title(" Help & Slash Commands ")
        .borders(Borders::ALL)
        .style(Style::default().fg(if app.no_color {
            Color::Reset
        } else {
            Color::Cyan
        }));
    let lines = vec![
        Line::from(Span::styled(
            "Keyboard Shortcuts:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from("  Enter         : New line (in input) or submit (in preview)"),
        Line::from("  Alt+Enter     : Submit immediately / Run slash command"),
        Line::from("  Ctrl+C        : Interrupt generation, or quit if idle"),
        Line::from("  Ctrl+D        : Quit"),
        Line::from("  Ctrl+T        : Toggle internal <think> block visibility"),
        Line::from("  Tab           : Accept ghost autocomplete"),
        Line::from("  Up/Down       : Scroll chat (if input empty), else history"),
        Line::from("  PageUp/Down   : Scroll chat history"),
        Line::from(""),
        Line::from(Span::styled(
            "Slash Commands:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from("  /help         : Show this help screen"),
        Line::from("  /clear        : Wipe chat & context history entirely"),
        Line::from("  /resume       : Restore latest autosaved session"),
        Line::from("  /mode status  : Show current execution mode"),
        Line::from("  /mode <name>  : Switch mode (`chat` or `agentic`)"),
        Line::from("  /quit, /exit  : Exit application"),
        Line::from(""),
        Line::from(Span::styled(
            "Press any key to dismiss.",
            Style::default().add_modifier(Modifier::DIM),
        )),
    ];

    let paragraph = Paragraph::new(Text::from(lines))
        .block(block)
        .wrap(Wrap { trim: false });

    // Centered rect
    let popup_area = Rect {
        x: area.width.saturating_sub(60) / 2,
        y: area.height.saturating_sub(20) / 2,
        width: 60.min(area.width),
        height: 20.min(area.height),
    };

    frame.render_widget(Clear, popup_area);
    frame.render_widget(paragraph, popup_area);
}

pub(super) fn draw_settings_modal(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let theme = app.theme_colors();
    let popup = centered_rect(60, 40, area);
    let sections = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(32), Constraint::Percentage(68)])
        .split(popup);

    let category_lines: Vec<Line<'static>> = state::SettingsCategory::all()
        .iter()
        .enumerate()
        .map(|(idx, category)| {
            let style = if idx == app.settings.selected_item {
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.foreground)
            };
            Line::from(Span::styled(format!("  {}", category.title()), style))
        })
        .collect();

    let details: Vec<String> = match app.settings.selected_category() {
        state::SettingsCategory::General => vec![
            format!(
                "{} Model Name: {}",
                if app.settings.selected_detail == 0 {
                    "›"
                } else {
                    " "
                },
                app.settings.model_name
            ),
            format!(
                "{} Execution Mode: {}",
                if app.settings.selected_detail == 1 {
                    "›"
                } else {
                    " "
                },
                app.settings.exec_mode
            ),
            format!(
                "{} Token Limit: {}",
                if app.settings.selected_detail == 2 {
                    "›"
                } else {
                    " "
                },
                app.settings.token_limit_input
            ),
        ],
        state::SettingsCategory::Interface => vec![
            format!(
                "{} Theme: {}",
                if app.settings.selected_detail == 0 {
                    "›"
                } else {
                    " "
                },
                display_theme_name(app.settings.theme)
            ),
            format!(
                "{} Sidebar: {}",
                if app.settings.selected_detail == 1 {
                    "›"
                } else {
                    " "
                },
                if app.settings.sidebar_visible {
                    "Visible"
                } else {
                    "Hidden"
                }
            ),
        ],
        state::SettingsCategory::Security => vec![format!(
            "{} Permission Tier: {}",
            if app.settings.selected_detail == 0 {
                "›"
            } else {
                " "
            },
            app.settings.permission_tier.label()
        )],
    };

    let detail_lines: Vec<Line<'static>> = details
        .into_iter()
        .map(|line| Line::from(Span::styled(line, Style::default().fg(theme.foreground))))
        .chain([
            Line::from(""),
            Line::from(Span::styled(
                "Up/Down: categories  Left/Right: fields",
                Style::default().fg(theme.subtitle),
            )),
            Line::from(Span::styled(
                "Enter: change value  Esc: close",
                Style::default().fg(theme.subtitle),
            )),
        ])
        .collect();

    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(category_lines).block(
            Block::default()
                .title(" Categories ")
                .borders(Borders::ALL)
                .style(Style::default().fg(theme.border_focused)),
        ),
        sections[0],
    );
    frame.render_widget(
        Paragraph::new(detail_lines)
            .block(
                Block::default()
                    .title(" Settings ")
                    .borders(Borders::ALL)
                    .style(Style::default().fg(theme.border)),
            )
            .wrap(Wrap { trim: false }),
        sections[1],
    );
}

pub(super) fn draw_preview_overlay(frame: &mut Frame, _app: &TuiApp, area: Rect) {
    let popup_area = centered_rect(60, 40, area);
    frame.render_widget(Clear, popup_area);

    let preview = Paragraph::new(Text::from(vec![
        Line::from(""),
        Line::from(Span::styled(
            "  Send this message?",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from("  [Enter] Confirm    [Esc] Cancel"),
        Line::from(""),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Command Preview "),
    );

    frame.render_widget(preview, popup_area);
}
