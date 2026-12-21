//! Session drivers: the TUI action loop and the plain terminal REPL.

use std::collections::HashMap;

use helix_core::stream::{SseEvent, SseParser};
use helix_core::{ChatMessage, ServerFlavor, critic_message};
use rustyline::error::ReadlineError;
use serde_json::{Value, json};

use super::format::{
    StreamStatus, compose_assistant_turn, finalize_tool_calls, merge_tool_call_delta,
    parse_sse_choice, recover_non_stream,
};
use super::tool_dispatch::{RouteOutcome, execute_tool_calls, route_input, run_tui_turn};
use super::{
    TurnContext, flush_stdout, handle_system_command, send_context_snapshot, send_event,
    user_message,
};
use crate::app::App;
use crate::tui::api::ConnectionState;
use crate::tui::{self, TuiEvent};
use crate::{input, tui as tui_module};
use helix_core::runtime::client::{
    ExecutionMode, LogoAnimation, SessionMode, chat_max_tokens, print_helix_logo,
    read_gpu_layer_hint, send_with_recovery, should_retry_non_stream_after_stream_error,
    sync_system_prompt_message,
};

/// Run the ratatui TUI until the user quits.
pub async fn run_tui(
    app: &mut App,
    layout_mode: tui::api::TuiLayoutMode,
    mut initial_prompt: Option<String>,
    session_mode: SessionMode,
) -> anyhow::Result<()> {
    let mut messages = Vec::new();
    sync_system_prompt_message(&mut messages, &app.system_prompt);
    let (mut action_rx, event_tx) = tui_module::run_tui(layout_mode).await?;
    let connection = if app.server_flavor == ServerFlavor::Unknown {
        ConnectionState::Connecting
    } else {
        ConnectionState::Connected
    };

    let current_tokens = app.token_counter.count_message_tokens(&messages).await;
    send_event(
        &event_tx,
        TuiEvent::ContextUpdate(current_tokens, app.app_config.context_size),
    )
    .await;
    send_context_snapshot(app, &event_tx, current_tokens, &connection).await;
    send_event(
        &event_tx,
        TuiEvent::SystemMessage(format!(
            "[Mode] {} mode active. Use `/mode chat` or `/mode agentic`.",
            app.exec_mode
        )),
    )
    .await;

    if let Some(prompt) = initial_prompt.take() {
        messages.push(user_message(prompt));
        let mut ctx = TurnContext::new(app);
        run_tui_turn(&mut ctx, &mut messages, &mut action_rx, &event_tx).await;

        if session_mode.is_eval() {
            return Ok(());
        }
    }

    loop {
        match action_rx.recv().await {
            Some(tui::TuiAction::Submit(user_input)) => {
                match route_input(app, &user_input).await {
                    RouteOutcome::Deterministic { tool_name, output } => {
                        send_event(
                            &event_tx,
                            TuiEvent::SystemMessage(format!(
                                "[Routing] Executing deterministic tool '{tool_name}'..."
                            )),
                        )
                        .await;
                        send_event(&event_tx, TuiEvent::SystemMessage(output)).await;
                        continue;
                    }
                    RouteOutcome::Offline { reason } => {
                        send_event(
                            &event_tx,
                            TuiEvent::SystemMessage(format!(
                                "[Tool-Only Mode] {reason} (model offline)."
                            )),
                        )
                        .await;
                        continue;
                    }
                    RouteOutcome::Model => {}
                }

                messages.push(user_message(user_input));
                let mut ctx = TurnContext::new(app);
                run_tui_turn(&mut ctx, &mut messages, &mut action_rx, &event_tx).await;
            }
            Some(tui::TuiAction::Quit) | None => break,
            Some(tui::TuiAction::Interrupt) => {}
            Some(tui::TuiAction::SystemCommand(command)) => {
                handle_system_command(app, &mut messages, &command, &event_tx, &connection).await;
            }
            Some(_) => {}
        }
    }

    Ok(())
}

/// Run the plain readline-based chat loop.
pub async fn run_terminal(
    app: &mut App,
    mut initial_prompt: Option<String>,
    session_mode: SessionMode,
) -> anyhow::Result<()> {
    let mut messages = Vec::new();
    sync_system_prompt_message(&mut messages, &app.system_prompt);

    let mut rl = if !session_mode.is_eval() {
        print_helix_logo(LogoAnimation::Animated);
        println!();
        println!("\n=======================================================");
        println!("Helix Rust Agent Orchestrator running.");
        println!("Type 'quit' or 'exit' to gracefully stop.");
        println!("Paste multi-line text freely. Press Enter on an empty line to submit.");
        println!("=======================================================\n");
        Some(input::create_editor()?)
    } else {
        None
    };

    loop {
        let user_input = if let Some(prompt) = initial_prompt.take() {
            prompt
        } else {
            if session_mode.is_eval() {
                break;
            }
            let Some(editor) = rl.as_mut() else {
                break;
            };
            match editor.readline("> ") {
                Ok(line) => {
                    let trimmed = line.trim().to_string();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if trimmed.eq_ignore_ascii_case("quit") || trimmed.eq_ignore_ascii_case("exit")
                    {
                        input::save_history(editor);
                        break;
                    }
                    trimmed
                }
                Err(ReadlineError::Interrupted) => continue,
                Err(ReadlineError::Eof) => {
                    input::save_history(editor);
                    break;
                }
                Err(err) => {
                    println!("[Input Error] {err}");
                    continue;
                }
            }
        };

        match route_input(app, &user_input).await {
            RouteOutcome::Deterministic { tool_name, output } => {
                println!(
                    "\u{001b}[36m[Routing] Executing deterministic tool '{tool_name}' directly...\u{001b}[0m"
                );
                println!("{output}");
                continue;
            }
            RouteOutcome::Offline { reason } => {
                println!("\u{001b}[33m[Tool-Only Mode] {reason} (model offline).\u{001b}[0m");
                println!(
                    "[Fallback] Use deterministic slash-commands (/diagnose, /status, /tools) or start the model backend."
                );
                continue;
            }
            RouteOutcome::Model => {}
        }

        messages.push(user_message(user_input));
        let mut ctx = TurnContext::new(app);
        run_terminal_turn(&mut ctx, &mut messages, session_mode).await;
    }

    if let Some(ref mut editor) = rl {
        input::save_history(editor);
    }

    Ok(())
}

/// Apply one streamed SSE payload in terminal mode, echoing visible text.
fn apply_terminal_data(
    data: &str,
    mode: ExecutionMode,
    full_content: &mut String,
    tool_calls_map: &mut HashMap<usize, Value>,
) {
    let Some((text, _kind, deltas)) = parse_sse_choice(data, mode) else {
        return;
    };
    if !text.is_empty() {
        if !mode.is_chat() {
            print!("{text}");
            flush_stdout();
        }
        full_content.push_str(&text);
    }
    for delta in deltas {
        merge_tool_call_delta(tool_calls_map, &delta);
    }
}

/// Execute model rounds for one terminal prompt until the model stops calling tools.
async fn run_terminal_turn(
    ctx: &mut TurnContext<'_>,
    messages: &mut Vec<ChatMessage>,
    session_mode: SessionMode,
) {
    let base_temperature: f64 = if ctx.server_flavor == ServerFlavor::KoboldCpp {
        0.05
    } else {
        0.1
    };
    let mut temperature_override = base_temperature;
    let mut round_trip_counter = 0;

    loop {
        if round_trip_counter >= 20 {
            println!("\n[Rust Orchestrator] Safety exit: exceeded 20 action rounds.");
            break;
        }
        round_trip_counter += 1;
        if session_mode.is_eval() {
            println!("\n\u{001b}[2m[Round {round_trip_counter}/20]\u{001b}[0m");
        }

        let current_tokens = ctx.token_counter.count_message_tokens(messages).await;
        if let Some(compacted) = helix_core::context::compaction::compact_conversation_if_needed(
            messages,
            ctx.client,
            ctx.url,
            &ctx.app_config.model_name,
            ctx.app_config.context_size,
            current_tokens,
        )
        .await
        {
            println!("[Memory Alert] Compaction complete. History condensed.");
            *messages = compacted;
        }

        let mut request_body = json!({
            "model": ctx.app_config.model_name,
            "messages": &messages,
            "tools": ctx.tools_payload,
            "temperature": temperature_override,
            "max_tokens": if ctx.exec_mode.is_chat() { chat_max_tokens() } else { std::cmp::min(ctx.app_config.context_size, 8192) },
            "stream": true
        });

        if ctx.exec_mode.is_chat()
            && let Some(obj) = request_body.as_object_mut()
        {
            obj.insert(
                "chat_template_kwargs".to_string(),
                json!({ "enable_thinking": false }),
            );
        }

        if !ctx.exec_mode.is_chat()
            && !ctx.generated_grammar.is_empty()
            && let Some(obj) = request_body.as_object_mut()
        {
            obj.insert("grammar".to_string(), json!(ctx.generated_grammar));
        }

        let res = match send_with_recovery(
            ctx.client,
            ctx.url,
            &request_body,
            ctx.app_config,
            ctx.watchdog,
            ctx.profile,
        )
        .await
        {
            Ok(response) => response,
            Err(err) => {
                println!("[Rust] HTTP Error: {err}");
                println!(
                    "[Rust] Model server unreachable at {}. Run `helix doctor` to diagnose the local runtime.",
                    ctx.app_config.base_url
                );
                println!("[Rust] {}", read_gpu_layer_hint());
                break;
            }
        };

        use futures_util::stream::StreamExt;

        let mode = ctx.exec_mode;
        let mut full_content = String::new();
        let mut tool_calls_map: HashMap<usize, Value> = HashMap::new();
        let mut stream = res.bytes_stream();
        let mut sse_parser = SseParser::new();
        let mut had_stream_error = false;
        println!();

        while let Some(chunk_res) = stream.next().await {
            match chunk_res {
                Ok(bytes) => {
                    for event in sse_parser.push_bytes(&bytes) {
                        if let SseEvent::Data(data) = event {
                            apply_terminal_data(
                                &data,
                                mode,
                                &mut full_content,
                                &mut tool_calls_map,
                            );
                        }
                    }
                }
                Err(err) => {
                    had_stream_error = true;
                    if should_retry_non_stream_after_stream_error(
                        &full_content,
                        tool_calls_map.len(),
                    ) {
                        println!("\n[Rust] Stream error: {err}");
                        if let Some((content, tool_calls)) =
                            recover_non_stream(ctx.client, ctx.url, &request_body).await
                        {
                            full_content.push_str(&content);
                            for (idx, tc) in tool_calls.into_iter().enumerate() {
                                tool_calls_map.insert(idx, tc);
                            }
                        }
                    }
                    break;
                }
            }
        }

        for event in sse_parser.finish() {
            if let SseEvent::Data(data) = event {
                apply_terminal_data(&data, mode, &mut full_content, &mut tool_calls_map);
            }
        }
        println!();

        // A backend that ignores `stream: true` answers with one JSON body, which
        // produces no SSE events. Recover with a non-stream call instead of
        // rendering an empty turn.
        if full_content.is_empty()
            && tool_calls_map.is_empty()
            && !had_stream_error
            && let Some((content, tool_calls)) =
                recover_non_stream(ctx.client, ctx.url, &request_body).await
        {
            full_content.push_str(&content);
            for (idx, tool_call) in tool_calls.into_iter().enumerate() {
                tool_calls_map.insert(idx, tool_call);
            }
        }

        let final_tool_calls = finalize_tool_calls(&tool_calls_map);
        let status = if had_stream_error {
            StreamStatus::Errored
        } else {
            StreamStatus::Complete
        };
        let turn = compose_assistant_turn(&full_content, status, final_tool_calls, mode);

        // Chat mode suppresses live token printing, so the finished turn has to be
        // written once here; agentic mode already streamed it.
        if mode.is_chat()
            && let Some(content) = turn.content.as_deref().filter(|text| !text.is_empty())
        {
            print!("{content}");
            flush_stdout();
        }

        let tool_calls = turn.tool_calls.clone();
        if tool_calls.is_none() {
            temperature_override = base_temperature;
        }
        messages.push(turn.into_history_message());

        let Some(tool_calls) = tool_calls else {
            break;
        };
        if tool_calls.is_empty() {
            break;
        }

        let results = execute_tool_calls(ctx, &tool_calls, "terminal").await;
        let mut critic_injections: Vec<ChatMessage> = Vec::new();
        for (id, tool_result, func_name) in results {
            if session_mode.is_eval() {
                println!("➜ Tool: {func_name}");
            }

            if !tool_result.success && func_name == "run_terminal_command" {
                println!("[Critic] Command failed — injecting retry directive.");
                critic_injections.push(critic_message(
                    "The previous command failed. Analyze the error output above carefully. Correct your approach and retry now. Do NOT repeat the same command."
                ));
                temperature_override = if ctx.server_flavor == ServerFlavor::KoboldCpp {
                    0.2
                } else {
                    0.3
                };
            }

            if tool_result.success && func_name == "write_file" {
                println!("[Critic] WriteFile succeeded — injecting verify-back directive.");
                critic_injections.push(critic_message(
                    "File was written. You MUST now verify it is correct: use the read_file tool to read back the file you just wrote before continuing to the next step."
                ));
            }

            messages.push(ChatMessage {
                role: "tool".to_string(),
                content: Some(tool_result.output),
                tool_calls: None,
                tool_call_id: Some(id),
                name: Some(func_name),
            });
        }
        messages.extend(critic_injections);
    }
}
