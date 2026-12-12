//! Sidebar rendering (context files and tool timeline).

use crate::tui::app::TuiApp;
use crate::tui::state;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Paragraph, Wrap},
};

pub(super) fn draw_sidebar(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let theme = app.theme_colors();

    let header_style = if app.no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(theme.title)
            .add_modifier(Modifier::BOLD)
    };
    let body_style = if app.no_color {
        Style::default()
    } else {
        Style::default().fg(theme.foreground)
    };

    // Sidebar Tabs
    let tab_text = match app.sidebar_tab {
        state::SidebarTab::ContextFiles => " [Files]  Timeline ",
        state::SidebarTab::ToolTimeline => "  Files  [Timeline] ",
    };
    lines.push(Line::from(Span::styled(tab_text, header_style)));
    lines.push(Line::from(""));

    match app.sidebar_tab {
        state::SidebarTab::ContextFiles => {
            // Section: Session Info
            lines.push(Line::from(Span::styled("📊 Session", header_style)));
            if !app.model_name.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("  model: {}", app.model_name),
                    body_style,
                )));
            }
            if !app.exec_mode_label.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("  mode: {}", app.exec_mode_label),
                    body_style,
                )));
            }
            lines.push(Line::from(Span::styled(
                format!("  {}", app.connection_label),
                body_style,
            )));
            lines.push(Line::from(""));

            // Section: Token Usage
            lines.push(Line::from(Span::styled("📈 Tokens", header_style)));
            let animated_tokens = app.animated_tokens_display();
            let filled = if app.max_tokens > 0 {
                let capped = animated_tokens.min(app.max_tokens);
                ((capped.saturating_mul(10).saturating_add(app.max_tokens / 2)) / app.max_tokens)
                    .min(10)
            } else {
                0
            };
            let empty = 10usize.saturating_sub(filled);
            let bar = format!("{}{}", "█".repeat(filled), "░".repeat(empty));
            lines.push(Line::from(Span::styled(
                format!("  [{}/{}]", animated_tokens, app.max_tokens),
                body_style,
            )));
            lines.push(Line::from(Span::styled(format!("  {}", bar), body_style)));
            lines.push(Line::from(""));
        }
        state::SidebarTab::ToolTimeline => {
            lines.push(Line::from(Span::styled("🔧 Tool Timeline", header_style)));
            if app.tool_timeline.is_empty() {
                lines.push(Line::from(Span::styled("  (no tools run)", body_style)));
            } else {
                for entry in app.tool_timeline.iter().rev().take(15) {
                    let (icon, base_color) = match entry.status {
                        state::ToolTimelineStatus::Running => ("⚙", Color::Cyan),
                        state::ToolTimelineStatus::Completed => ("✓", Color::Green),
                        state::ToolTimelineStatus::Failed => ("✗", Color::Red),
                    };
                    let effect = app.animations.tool_effect(entry.id);
                    let color = effect
                        .and_then(|effect| effect.flash_color())
                        .or_else(|| entry.active_flash_color())
                        .unwrap_or_else(|| {
                            if entry.status == state::ToolTimelineStatus::Running
                                && effect.map(|effect| effect.pulse_intensity()).unwrap_or(0.0)
                                    > 0.5
                            {
                                Color::Yellow
                            } else {
                                base_color
                            }
                        });
                    let icon_style = if effect.map(|effect| effect.flash_intensity()).unwrap_or(0.0)
                        > 0.0
                        || entry.status == state::ToolTimelineStatus::Running
                            && effect.map(|effect| effect.pulse_intensity()).unwrap_or(0.0) > 0.5
                    {
                        Style::default().fg(color).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(color)
                    };
                    let duration = entry
                        .duration_ms
                        .map(|d| format!(" ({}ms)", d))
                        .unwrap_or_default();
                    lines.push(Line::from(vec![
                        Span::styled(format!("  {} ", icon), icon_style),
                        Span::styled(entry.name.clone(), body_style),
                        Span::styled(
                            if entry.args_preview.is_empty() {
                                String::new()
                            } else {
                                format!(" {}", entry.args_preview)
                            },
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::styled(duration, Style::default().fg(Color::DarkGray)),
                    ]));
                }
            }
            lines.push(Line::from(""));
        }
    }

    // Section: Keyboard Shortcuts
    lines.push(Line::from(Span::styled("⌨ Keys", header_style)));
    lines.push(Line::from(Span::styled("  Ctrl+B sidebar", body_style)));
    lines.push(Line::from(Span::styled("  Ctrl+L switch tab", body_style)));
    lines.push(Line::from(Span::styled("  Alt+⏎  submit", body_style)));

    let sidebar = Paragraph::new(Text::from(lines))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Context ")
                .style(Style::default().fg(if app.no_color {
                    Color::Reset
                } else {
                    theme.border
                })),
        )
        .wrap(Wrap { trim: false });

    frame.render_widget(sidebar, area);
}
