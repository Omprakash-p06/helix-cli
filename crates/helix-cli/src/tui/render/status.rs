//! Status bar rendering.

use crate::tui::app::TuiApp;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::Span,
    widgets::Paragraph,
};

pub(super) fn draw_status_bar(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let theme = app.theme_colors();
    // Build left segment: model | mode | status
    let model_part = if !app.model_name.is_empty() {
        format!("model: {} | ", app.model_name)
    } else {
        String::new()
    };
    let mode_part = if !app.exec_mode_label.is_empty() {
        format!("{} mode | ", app.exec_mode_label)
    } else {
        String::new()
    };
    let thinking_prefix = if app.is_thinking() {
        format!("{} ", app.animations.throbber_state.current_frame())
    } else {
        String::new()
    };
    let left = format!(
        " {}{}{}{} ",
        model_part, mode_part, thinking_prefix, app.status_text
    );

    // Build right segment: [current/max tok] | connection
    let right = format!(
        " [{}/{} tok] | {} ",
        app.animated_tokens_display(),
        app.max_tokens,
        app.connection_label
    );

    let bar_width = area.width as usize;
    let padding = bar_width.saturating_sub(left.len() + right.len());

    let bar_text = format!("{}{}{}", left, " ".repeat(padding), right);

    let style = if app.no_color {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default().fg(theme.foreground).bg(theme.background)
    };

    let status = Paragraph::new(Span::styled(bar_text, style));
    frame.render_widget(status, area);
}
