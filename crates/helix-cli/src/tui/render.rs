use super::*;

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

/// Render the sidebar with context files and session info.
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
