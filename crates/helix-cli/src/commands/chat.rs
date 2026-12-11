//! Chat command handlers: the ratatui TUI loop and the plain terminal REPL.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use helix_core::agent_core::tool_runtime::{ToolLifecycle, ToolRequest, ToolRuntime};
use helix_core::security::policy::PolicyContext;
use helix_core::{
    ChatMessage, ServerFlavor, audit, config, critic_message, runtime_profile, stream, tokens,
    tools, watchdog,
};
use reqwest::Client;
use rustyline::error::ReadlineError;
use serde_json::{Value, json};

use crate::app::App;
use crate::runtime_client::{
    ExecutionMode, GenerationSignal, LogoAnimation, SessionMode, TUI_HTTP_CONNECT_FAILS,
    chat_max_tokens, extract_stream_tool_calls, extract_visible_stream_choice_text,
    format_visible_output, is_model_server_reachable, latest_oom_excerpt, print_helix_logo,
    read_gpu_layer_hint, send_with_recovery, should_enable_tool_grammar,
    should_replay_final_content, should_retry_non_stream_after_stream_error,
    sync_system_prompt_message, system_prompt_for_mode,
};
use crate::{input, tui};

pub async fn run_tui(
    app: &mut App,
    layout_mode: tui::api::TuiLayoutMode,
    mut initial_prompt: Option<String>,
    session_mode: SessionMode,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut messages = vec![];
    sync_system_prompt_message(&mut messages, &app.system_prompt);
    let (mut action_rx, event_tx) = tui::run_tui(layout_mode).await?;
    let tui_connection_state = if app.server_flavor == ServerFlavor::Unknown {
        tui::api::ConnectionState::Connecting
    } else {
        tui::api::ConnectionState::Connected
    };

    // Initialize HUD context
    let current_tokens = app.token_counter.count_message_tokens(&messages).await;
    let _ = event_tx.send(tui::TuiEvent::ContextUpdate(
        current_tokens,
        app.app_config.context_size,
    ));
    let _ = event_tx.send(tui::TuiEvent::ContextSnapshot {
        tokens_used: current_tokens,
        max_tokens: app.app_config.context_size,
        files: Vec::new(),
        model_name: app.app_config.model_name.clone(),
        exec_mode: app.exec_mode.clone(),
        connection: tui_connection_state.clone(),
    });
    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
        "[Mode] {} mode active. Use `/mode chat` or `/mode agentic`.",
        app.exec_mode
    )));

    // If there's an initial prompt, send it immediately
    if let Some(prompt) = initial_prompt.take() {
        messages.push(ChatMessage {
            role: "user".to_string(),
            content: Some(prompt),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        });

        // Process the initial prompt through the LLM loop
        run_llm_loop_tui(
            &app.client,
            &app.url,
            &app.app_config,
            &mut messages,
            &app.tools_payload,
            &app.generated_grammar,
            app.execution_mode(),
            app.server_flavor,
            &mut action_rx,
            &event_tx,
            &mut app.watchdog,
            &app.runtime_profile,
            app.audit_store.clone(),
            app.registry.clone(),
            app.diagnostic_engine.clone(),
            app.tool_runtime.clone(),
            app.token_counter.clone(),
        )
        .await;

        if session_mode.is_eval() {
            return Ok(());
        }
    }

    // Main TUI event loop: wait for user actions
    loop {
        match action_rx.recv().await {
            Some(tui::TuiAction::Submit(user_input)) => {
                let is_online =
                    is_model_server_reachable(&app.client, &app.app_config.base_url).await;
                let model_capabilities =
                    helix_core::agent_core::routing::ModelCapabilities::from_backend(
                        &app.app_config.backend_capabilities,
                        is_online,
                    );
                let routing_decision = app.routing_classifier.classify(
                    &user_input,
                    &app.hardware_capabilities,
                    &model_capabilities,
                );
                match routing_decision {
                    helix_core::agent_core::routing::RoutingDecision::Deterministic {
                        tool_name,
                        args,
                    } => {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                            "[Routing] Executing deterministic tool '{}'...",
                            tool_name
                        )));
                        if let Some(tool) = app.registry.get(&tool_name) {
                            let policy_ctx = helix_core::security::policy::PolicyContext::default();
                            let res = tool.execute(
                                args,
                                &app.app_config.dangerous_commands,
                                app.app_config.require_confirmation,
                                &policy_ctx,
                            );
                            let _ = event_tx.send(tui::TuiEvent::SystemMessage(res.output));
                        }
                        continue;
                    }
                    helix_core::agent_core::routing::RoutingDecision::ToolOnlyFallback {
                        reason,
                        ..
                    } => {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                            "[Tool-Only Mode] {} (model offline).",
                            reason
                        )));
                        continue;
                    }
                    _ => {}
                }

                messages.push(ChatMessage {
                    role: "user".to_string(),
                    content: Some(user_input),
                    tool_calls: None,
                    tool_call_id: None,
                    name: None,
                });

                run_llm_loop_tui(
                    &app.client,
                    &app.url,
                    &app.app_config,
                    &mut messages,
                    &app.tools_payload,
                    &app.generated_grammar,
                    app.execution_mode(),
                    app.server_flavor,
                    &mut action_rx,
                    &event_tx,
                    &mut app.watchdog,
                    &app.runtime_profile,
                    app.audit_store.clone(),
                    app.registry.clone(),
                    app.diagnostic_engine.clone(),
                    app.tool_runtime.clone(),
                    app.token_counter.clone(),
                )
                .await;
            }
            Some(tui::TuiAction::Quit) | None => {
                break;
            }
            Some(tui::TuiAction::Interrupt) => {
                // Ignore stray interrupts when idle
            }
            Some(tui::TuiAction::SystemCommand(cmd)) => {
                let c = cmd.trim();
                if c == "/clear" {
                    if matches!(messages.first(), Some(msg) if msg.role == "system") {
                        messages.truncate(1);
                    } else {
                        messages.clear();
                    }
                    let _ = event_tx.send(tui::TuiEvent::ClearHistory);
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                        "[Context Cleared]".to_string(),
                    ));
                    let current_tokens = app.token_counter.count_message_tokens(&messages).await;
                    let _ = event_tx.send(tui::TuiEvent::ContextUpdate(
                        current_tokens,
                        app.app_config.context_size,
                    ));
                    let _ = event_tx.send(tui::TuiEvent::ContextSnapshot {
                        tokens_used: current_tokens,
                        max_tokens: app.app_config.context_size,
                        files: Vec::new(),
                        model_name: app.app_config.model_name.clone(),
                        exec_mode: app.exec_mode.clone(),
                        connection: tui_connection_state.clone(),
                    });
                } else if c.starts_with("/mode") {
                    let parts: Vec<&str> = c.split_whitespace().collect();

                    if parts.len() == 1
                        || (parts.len() == 2 && parts[1].eq_ignore_ascii_case("status"))
                    {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                            "[Mode] Current mode: {}. Use `/mode chat` or `/mode agentic`.",
                            app.exec_mode
                        )));
                        continue;
                    }

                    if parts.len() != 2 {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                            "[Mode] Usage: /mode chat | /mode agentic | /mode status".to_string(),
                        ));
                        continue;
                    }

                    let requested_mode = parts[1].to_lowercase();
                    if requested_mode != "chat" && requested_mode != "agentic" {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                            "[Mode] Unknown mode. Use `chat` or `agentic`.".to_string(),
                        ));
                        continue;
                    }

                    if requested_mode == app.exec_mode {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                            "[Mode] Already in {} mode.",
                            app.exec_mode
                        )));
                        continue;
                    }

                    app.exec_mode = requested_mode;
                    app.is_chat_mode = app.exec_mode == "chat";
                    app.tools_payload = if app.is_chat_mode {
                        json!([])
                    } else {
                        app.registry
                            .build_tools_payload(&app.persona, app.strict_tools)
                    };

                    let grammar_enabled =
                        should_enable_tool_grammar(app.execution_mode(), app.server_flavor);
                    app.generated_grammar = if grammar_enabled {
                        tools::generate_tool_grammar(&app.tools_payload)
                    } else {
                        String::new()
                    };
                    if !app.is_chat_mode && !grammar_enabled {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                                "[Mode] Tool grammar is disabled for this backend; using native tool-calling. Set HELIX_FORCE_TOOL_GRAMMAR=1 to force grammar.".to_string(),
                            ));
                    }

                    app.system_prompt =
                        system_prompt_for_mode(&app.exec_mode, &app.persona, &app.app_config);
                    sync_system_prompt_message(&mut messages, &app.system_prompt);
                    let current_tokens = app.token_counter.count_message_tokens(&messages).await;
                    let _ = event_tx.send(tui::TuiEvent::ContextUpdate(
                        current_tokens,
                        app.app_config.context_size,
                    ));
                    let _ = event_tx.send(tui::TuiEvent::ContextSnapshot {
                        tokens_used: current_tokens,
                        max_tokens: app.app_config.context_size,
                        files: Vec::new(),
                        model_name: app.app_config.model_name.clone(),
                        exec_mode: app.exec_mode.clone(),
                        connection: tui_connection_state.clone(),
                    });
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                        "[Mode] Switched to {} mode.",
                        app.exec_mode
                    )));
                } else if c.starts_with("/diagnose") {
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                        "[Diagnostics] Running cross-platform OS & system health checks..."
                            .to_string(),
                    ));
                    let req = ToolRequest {
                        call_id: "diag-slash-cmd".to_string(),
                        name: "get_system_stats".to_string(),
                        arguments: serde_json::json!({}),
                        confidence: 1.0,
                    };
                    let (_, res, _) = app
                        .tool_runtime
                        .execute(
                            req,
                            app.app_config.dangerous_commands.clone(),
                            app.app_config.require_confirmation,
                            PolicyContext::default(),
                            app.audit_store.clone(),
                            "tui-session".to_string(),
                            app.registry.clone(),
                            None,
                        )
                        .await;
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                        "[Diagnostics Result]\n{}",
                        res.output
                    )));
                } else if c.starts_with("/status") {
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                            "[Helix Status]\nModel: {}\nBase URL: {}\nContext Size: {} tokens\nExec Mode: {}\nAudit Logging: {}\nSandbox Interpreters: {}",
                            app.app_config.model_name,
                            app.app_config.base_url,
                            app.app_config.context_size,
                            app.exec_mode,
                            app.app_config.audit_enabled,
                            app.app_config.sandbox_interpreters,
                        )));
                } else if c.starts_with("/context") {
                    let parts: Vec<&str> = c.split_whitespace().collect();
                    let subcmd = parts.get(1).copied().unwrap_or("inspect");
                    if subcmd == "skeleton" {
                        let query = helix_core::context::ContextQuery {
                            query: "".to_string(),
                            token_budget: 4000,
                            depth: 0,
                            budget_tier: helix_core::context::ContextBudgetTier::LocalStandard,
                        };
                        match app.ctx_engine.build_context(&query) {
                            Ok(ctx) => {
                                let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                                    "[Context Skeleton]\n{}",
                                    ctx
                                )));
                            }
                            Err(e) => {
                                let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                                    "[Context Error] {}",
                                    e
                                )));
                            }
                        }
                    } else {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                                "[Context Engine]\nIndexed Symbols in SQLite cache: active\nDurable Session Memory: active\nUsage: /context skeleton | /context inspect".to_string()
                            ));
                    }
                } else if c.starts_with("/history") {
                    let resume_text = if let Some(mem) = &app.ctx_engine.memory {
                        mem.resume_session("tui-session")
                    } else {
                        "[Durable Memory] Memory engine not initialized.".to_string()
                    };
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                        "[Durable Session Memory]\n{}",
                        resume_text
                    )));
                } else if c.starts_with("/research") {
                    let parts: Vec<&str> = c.split_whitespace().collect();
                    let query = if parts.len() > 1 {
                        parts[1..].join(" ")
                    } else {
                        "rust latest best practices".to_string()
                    };
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                        "[Web Research] Gathering external intelligence for: '{}'...",
                        query
                    )));
                    if let Some(brief) = app
                        .ctx_engine
                        .enrich_with_research(&query, "tui-session")
                        .await
                    {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                            "[Research Brief]\n{}\nCitations: {}",
                            brief.to_context_string(),
                            brief.citations.len()
                        )));
                    } else {
                        let _ = event_tx.send(tui::TuiEvent::SystemMessage("[Web Research] No fresh external sources required or pipeline returned empty.".to_string()));
                    }
                } else if c.starts_with("/repair") {
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                            "[Repair Guide] Available diagnostic tools: get_system_stats, list_processes, view_system_logs, check_path_permission.\nRun /diagnose first to inspect root causes.".to_string()
                        ));
                } else {
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                        "[Unknown command] {}",
                        c
                    )));
                }
            }
            Some(_) => {
                // Additional UI-local actions are handled by the TUI loop.
            }
        }
    }

    Ok(())
}

pub async fn run_terminal(
    app: &mut App,
    mut initial_prompt: Option<String>,
    session_mode: SessionMode,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut messages = vec![];
    sync_system_prompt_message(&mut messages, &app.system_prompt);
    // Initialize rich terminal editor (skipped in eval mode)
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
                Err(ReadlineError::Interrupted) => {
                    continue;
                }
                Err(ReadlineError::Eof) => {
                    input::save_history(editor);
                    break;
                }
                Err(err) => {
                    println!("[Input Error] {}", err);
                    continue;
                }
            }
        };

        let is_online = is_model_server_reachable(&app.client, &app.app_config.base_url).await;
        let model_capabilities = helix_core::agent_core::routing::ModelCapabilities::from_backend(
            &app.app_config.backend_capabilities,
            is_online,
        );
        let routing_decision = app.routing_classifier.classify(
            &user_input,
            &app.hardware_capabilities,
            &model_capabilities,
        );
        match routing_decision {
            helix_core::agent_core::routing::RoutingDecision::Deterministic { tool_name, args } => {
                println!(
                    "\u{001b}[36m[Routing] Executing deterministic tool '{}' directly...\u{001b}[0m",
                    tool_name
                );
                if let Some(tool) = app.registry.get(&tool_name) {
                    let policy_ctx = helix_core::security::policy::PolicyContext::default();
                    let res = tool.execute(
                        args,
                        &app.app_config.dangerous_commands,
                        app.app_config.require_confirmation,
                        &policy_ctx,
                    );
                    println!("{}", res.output);
                }
                continue;
            }
            helix_core::agent_core::routing::RoutingDecision::ToolOnlyFallback {
                reason, ..
            } => {
                println!(
                    "\u{001b}[33m[Tool-Only Mode] {} (model offline).\u{001b}[0m",
                    reason
                );
                println!(
                    "[Fallback] Use deterministic slash-commands (/diagnose, /status, /tools) or start the model backend."
                );
                continue;
            }
            _ => {}
        }

        messages.push(ChatMessage {
            role: "user".to_string(),
            content: Some(user_input),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        });

        let mut round_trip_counter = 0;
        let base_temperature: f64 = if app.server_flavor == ServerFlavor::KoboldCpp {
            0.05
        } else {
            0.1
        };
        let mut temperature_override: f64 = base_temperature;

        loop {
            if round_trip_counter >= 20 {
                println!("\n[Rust Orchestrator] Safety exit: exceeded 20 action rounds.");
                break;
            }
            round_trip_counter += 1;
            if session_mode.is_eval() {
                println!("\n\u{001b}[2m[Round {}/20]\u{001b}[0m", round_trip_counter);
            }

            let current_tokens = app.token_counter.count_message_tokens(&messages).await;
            if let Some(compacted) =
                helix_core::context::compaction::compact_conversation_if_needed(
                    &messages,
                    &app.client,
                    &app.url,
                    &app.app_config.model_name,
                    app.app_config.context_size,
                    current_tokens,
                )
                .await
            {
                println!("[Memory Alert] Compaction complete. History condensed.");
                messages = compacted;
            }

            let mut request_body = json!({
                "model": app.app_config.model_name,
                "messages": &messages,
                "tools": app.tools_payload,
                "temperature": temperature_override,
                "max_tokens": if app.is_chat_mode { chat_max_tokens() } else { std::cmp::min(app.app_config.context_size, 8192) },
                "stream": true
            });

            if app.is_chat_mode
                && let Some(obj) = request_body.as_object_mut()
            {
                obj.insert(
                    "chat_template_kwargs".to_string(),
                    json!({ "enable_thinking": false }),
                );
            }

            if !app.is_chat_mode
                && !app.generated_grammar.is_empty()
                && let Some(obj) = request_body.as_object_mut()
            {
                obj.insert("grammar".to_string(), json!(app.generated_grammar));
            }

            let res = match send_with_recovery(
                &app.client,
                &app.url,
                &request_body,
                &app.app_config,
                &mut app.watchdog,
                &app.runtime_profile,
            )
            .await
            {
                Ok(r) => r,
                Err(e) => {
                    println!("[Rust] HTTP Error: {}", e);
                    println!(
                        "[Rust] Model server unreachable at {}. Start with `python start.py` or `python scripts/start_server.py`. If logs show CUDA OOM, reduce GPU layers in scripts/config.py.",
                        app.app_config.base_url
                    );
                    println!("[Rust] {}", read_gpu_layer_hint());
                    break;
                }
            };

            use futures_util::stream::StreamExt;
            use std::io::Write;

            let mut full_content = String::new();
            let mut tool_calls_map: std::collections::HashMap<usize, Value> =
                std::collections::HashMap::new();

            let mut stream = res.bytes_stream();
            let mut sse_parser = stream::SseParser::new();
            let mut had_stream_error = false;
            println!();

            while let Some(chunk_res) = stream.next().await {
                match chunk_res {
                    Ok(bytes) => {
                        for event in sse_parser.push_bytes(&bytes) {
                            if let stream::SseEvent::Data(data) = event
                                && let Ok(json) = serde_json::from_str::<Value>(&data)
                                && let Some(choices) =
                                    json.get("choices").and_then(|c| c.as_array())
                                && let Some(choice) = choices.first()
                            {
                                if let Some((content, _)) =
                                    extract_visible_stream_choice_text(choice, app.execution_mode())
                                {
                                    if !app.is_chat_mode {
                                        print!("{}", content);
                                        let _ = std::io::stdout().flush();
                                    }
                                    full_content.push_str(&content);
                                }
                                if let Some(tcs) = extract_stream_tool_calls(choice) {
                                    for tc in tcs {
                                        if let Some(index) =
                                            tc.get("index").and_then(|i| i.as_u64())
                                            && let Ok(idx) = usize::try_from(index)
                                        {
                                            let entry =
                                                tool_calls_map.entry(idx).or_insert(json!({
                                                    "id": "",
                                                    "type": "function",
                                                    "function": { "name": "", "arguments": "" }
                                                }));
                                            if let Some(id) =
                                                tc.get("id").and_then(|id| id.as_str())
                                            {
                                                entry["id"] = json!(id);
                                            }
                                            if let Some(func) = tc.get("function") {
                                                if let Some(name) =
                                                    func.get("name").and_then(|n| n.as_str())
                                                {
                                                    let current = entry["function"]["name"]
                                                        .as_str()
                                                        .unwrap_or("");
                                                    entry["function"]["name"] =
                                                        json!(format!("{}{}", current, name));
                                                }
                                                if let Some(args) =
                                                    func.get("arguments").and_then(|a| a.as_str())
                                                {
                                                    let current = entry["function"]["arguments"]
                                                        .as_str()
                                                        .unwrap_or("");
                                                    entry["function"]["arguments"] =
                                                        json!(format!("{}{}", current, args));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        had_stream_error = true;
                        if should_retry_non_stream_after_stream_error(
                            &full_content,
                            tool_calls_map.len(),
                        ) {
                            println!("\n[Rust] Stream error: {}", e);
                            let mut fallback_body = request_body.clone();
                            fallback_body["stream"] = json!(false);
                            if let Ok(fallback_res) =
                                app.client.post(&app.url).json(&fallback_body).send().await
                                && let Ok(fallback_text) = fallback_res.text().await
                            {
                                let mut parsed_any = false;
                                if let Ok(parsed) = serde_json::from_str::<Value>(&fallback_text)
                                    && let Some(choice) = parsed
                                        .get("choices")
                                        .and_then(|v| v.as_array())
                                        .and_then(|arr| arr.first())
                                {
                                    if let Some(content) = choice
                                        .get("message")
                                        .and_then(|m| m.get("content"))
                                        .and_then(|c| c.as_str())
                                    {
                                        full_content.push_str(content);
                                        parsed_any = true;
                                    } else if let Some(content) =
                                        choice.get("text").and_then(|c| c.as_str())
                                    {
                                        full_content.push_str(content);
                                        parsed_any = true;
                                    }
                                    if let Some(tcs) = choice
                                        .get("message")
                                        .and_then(|m| m.get("tool_calls"))
                                        .and_then(|tc| tc.as_array())
                                    {
                                        for (idx, tc) in tcs.iter().enumerate() {
                                            tool_calls_map.insert(idx, tc.clone());
                                        }
                                        parsed_any = true;
                                    }
                                }
                                if !parsed_any && !fallback_text.trim().is_empty() {
                                    full_content.push_str(&fallback_text);
                                }
                            }
                        }
                        break;
                    }
                }
            }

            for event in sse_parser.finish() {
                if let stream::SseEvent::Data(data) = event
                    && let Ok(json) = serde_json::from_str::<Value>(&data)
                    && let Some(choices) = json.get("choices").and_then(|c| c.as_array())
                    && let Some(choice) = choices.first()
                {
                    if let Some((content, _)) =
                        extract_visible_stream_choice_text(choice, app.execution_mode())
                    {
                        if !app.is_chat_mode {
                            print!("{}", content);
                            let _ = std::io::stdout().flush();
                        }
                        full_content.push_str(&content);
                    }
                    if let Some(tcs) = extract_stream_tool_calls(choice) {
                        for tc in tcs {
                            if let Some(index) = tc.get("index").and_then(|i| i.as_u64())
                                && let Ok(idx) = usize::try_from(index)
                            {
                                let entry = tool_calls_map.entry(idx).or_insert(json!({
                                    "id": "",
                                    "type": "function",
                                    "function": { "name": "", "arguments": "" }
                                }));
                                if let Some(id) = tc.get("id").and_then(|id| id.as_str()) {
                                    entry["id"] = json!(id);
                                }
                                if let Some(func) = tc.get("function") {
                                    if let Some(name) = func.get("name").and_then(|n| n.as_str()) {
                                        let current =
                                            entry["function"]["name"].as_str().unwrap_or("");
                                        entry["function"]["name"] =
                                            json!(format!("{}{}", current, name));
                                    }
                                    if let Some(args) =
                                        func.get("arguments").and_then(|a| a.as_str())
                                    {
                                        let current =
                                            entry["function"]["arguments"].as_str().unwrap_or("");
                                        entry["function"]["arguments"] =
                                            json!(format!("{}{}", current, args));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            println!();

            let mut final_tool_calls = Vec::new();
            let mut indices: Vec<usize> = tool_calls_map.keys().copied().collect();
            indices.sort();
            for idx in indices {
                final_tool_calls.push(tool_calls_map[&idx].clone());
            }

            let message_content = if full_content.is_empty() {
                if final_tool_calls.is_empty() {
                    if had_stream_error {
                        Some("I hit a stream decoding error and non-stream recovery returned no visible output. Please retry.".to_string())
                    } else {
                        Some("I could not produce a visible response. Please retry.".to_string())
                    }
                } else {
                    None
                }
            } else {
                let visible = format_visible_output(&full_content, app.execution_mode());
                if app.is_chat_mode && !visible.is_empty() {
                    print!("{}", visible);
                    let _ = std::io::stdout().flush();
                }
                Some(visible)
            };

            if full_content.is_empty()
                && let Some(fallback_msg) = &message_content
            {
                print!("{}", fallback_msg);
                let _ = std::io::stdout().flush();
            }
            let message_tool_calls: Option<Vec<Value>> = if final_tool_calls.is_empty() {
                None
            } else {
                Some(final_tool_calls)
            };

            if message_tool_calls.is_none() {
                temperature_override = base_temperature;
            }

            let mut history_message = ChatMessage {
                role: "assistant".to_string(),
                content: message_content.clone(),
                tool_calls: message_tool_calls.clone(),
                tool_call_id: None,
                name: None,
            };

            if history_message.tool_calls.is_some() {
                history_message.tool_calls = None;
                if history_message.content.is_none() {
                    history_message.content = Some("[assistant executed tool calls]".to_string());
                }
            }

            messages.push(history_message);

            if let Some(tool_calls) = &message_tool_calls {
                if tool_calls.is_empty() {
                    break;
                }

                // Execute all tools concurrently via join_all (TOOL-01, TOOL-04)
                // Track original index for result ordering (D-04)
                let tasks: Vec<_> = tool_calls
                    .iter()
                    .enumerate()
                    .map(|(idx, tc)| {
                        let id = tc["id"].as_str().unwrap_or("").to_string();
                        let func_name = tc["function"]["name"].as_str().unwrap_or("").to_string();
                        let args_value = &tc["function"]["arguments"];
                        let parsed_args = if let Some(raw_str) = args_value.as_str() {
                            serde_json::from_str::<Value>(raw_str).unwrap_or(json!({}))
                        } else if args_value.is_object() {
                            args_value.clone()
                        } else {
                            json!({})
                        };

                        let req = ToolRequest {
                            call_id: id,
                            name: func_name,
                            arguments: parsed_args,
                            confidence: 1.0,
                        };

                        let dangerous = app.app_config.dangerous_commands.clone();
                        let require_confirm = app.app_config.require_confirmation;
                        let policy_context = PolicyContext {
                            permission_tier: app.app_config.permission_tier,
                            trust_level:
                                helix_core::security::policy::TrustLevel::from_permission_tier(
                                    app.app_config.permission_tier,
                                ),
                            exec_mode: app.app_config.exec_mode.clone(),
                            workspace_root: tools::get_allowed_dir(),
                            sandbox_interpreters: app.app_config.sandbox_interpreters,
                        };
                        let audit_store_owned = app.audit_store.clone();
                        let registry_owned = app.registry.clone();
                        let tool_runtime_owned = app.tool_runtime.clone();
                        async move {
                            (
                                idx,
                                tool_runtime_owned
                                    .execute(
                                        req,
                                        dangerous,
                                        require_confirm,
                                        policy_context,
                                        audit_store_owned,
                                        "terminal".to_string(),
                                        registry_owned,
                                        None,
                                    )
                                    .await,
                            )
                        }
                    })
                    .collect();

                let mut results = join_all(tasks).await;

                // Sort by original index to maintain call order (D-04)
                results.sort_by_key(|(idx, _)| *idx);

                // Process results in original order, no TUI events in terminal mode
                let mut critic_injections: Vec<ChatMessage> = Vec::new();
                for (_original_idx, (id, tool_result, func_name)) in results.into_iter() {
                    if session_mode.is_eval() {
                        println!("➜ Tool: {}", func_name);
                    }

                    // Handle critic injections for failed tools
                    if !tool_result.success && func_name == "run_terminal_command" {
                        println!("[Critic] Command failed — injecting retry directive.");
                        critic_injections.push(critic_message(
                            "The previous command failed. Analyze the error output above carefully. Correct your approach and retry now. Do NOT repeat the same command."
                        ));
                        temperature_override = if app.server_flavor == ServerFlavor::KoboldCpp {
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

                    // Inject ChatMessage with role "tool" (TOOL-03)
                    messages.push(ChatMessage {
                        role: "tool".to_string(),
                        content: Some(tool_result.output),
                        tool_calls: None,
                        tool_call_id: Some(id),
                        name: Some(func_name),
                    });
                }
                messages.extend(critic_injections);
            } else {
                break;
            }
        }
    }

    // Persist history on clean exit
    if let Some(ref mut editor) = rl {
        input::save_history(editor);
    }

    Ok(())
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// TUI LLM Loop: Streams tokens to the TUI with 30ms batched flushing
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[expect(
    clippy::too_many_arguments,
    reason = "TUI streaming loop passes turn state, channels, and shared services directly"
)]
async fn run_llm_loop_tui(
    client: &Client,
    url: &str,
    app_config: &config::AppConfig,
    messages: &mut Vec<ChatMessage>,
    tools_payload: &Value,
    generated_grammar: &str,
    exec_mode: ExecutionMode,
    server_flavor: ServerFlavor,
    action_rx: &mut tokio::sync::mpsc::UnboundedReceiver<tui::TuiAction>,
    event_tx: &tokio::sync::mpsc::UnboundedSender<tui::TuiEvent>,
    watchdog: &mut watchdog::Watchdog,
    profile: &runtime_profile::RuntimeProfile,
    audit_store: Option<Arc<audit::AuditStore>>,
    registry: Arc<tools::ToolRegistry>,
    _diagnostic_engine: Arc<
        tokio::sync::Mutex<helix_core::agent_core::diagnostics::reasoning::DiagnosticEngine>,
    >,
    tool_runtime: Arc<ToolRuntime>,
    token_counter: Arc<tokens::TokenCounter>,
) {
    let base_temperature: f64 = if server_flavor == ServerFlavor::KoboldCpp {
        0.05
    } else {
        0.1
    };
    let mut temperature_override: f64 = base_temperature;

    for round in 0..20 {
        if round >= 20 {
            let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                "[Safety exit] Exceeded 20 action rounds.".to_string(),
            ));
            break;
        }

        let current_tokens = token_counter.count_message_tokens(messages).await;
        let _ = event_tx.send(tui::TuiEvent::ContextUpdate(
            current_tokens,
            app_config.context_size,
        ));

        // Context compaction check
        if let Some(compacted) = helix_core::context::compaction::compact_conversation_if_needed(
            messages,
            client,
            url,
            &app_config.model_name,
            app_config.context_size,
            current_tokens,
        )
        .await
        {
            let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                "[Memory Alert] Compaction complete. History condensed.".to_string(),
            ));
            *messages = compacted;
        }

        // Build request
        let mut request_body = json!({
            "model": app_config.model_name,
            "messages": &messages,
            "tools": tools_payload,
            "temperature": temperature_override,
            "max_tokens": if exec_mode.is_chat() { chat_max_tokens() } else { std::cmp::min(app_config.context_size, 8192) },
            "stream": true
        });

        if exec_mode.is_chat()
            && let Some(obj) = request_body.as_object_mut()
        {
            obj.insert(
                "chat_template_kwargs".to_string(),
                json!({ "enable_thinking": false }),
            );
        }

        if !exec_mode.is_chat()
            && !generated_grammar.is_empty()
            && let Some(obj) = request_body.as_object_mut()
        {
            obj.insert("grammar".to_string(), json!(generated_grammar));
        }

        let _ = event_tx.send(tui::TuiEvent::Status("Generating...".to_string()));

        let res = match send_with_recovery(
            client,
            url,
            &request_body,
            app_config,
            watchdog,
            profile,
        )
        .await
        {
            Ok(r) => {
                TUI_HTTP_CONNECT_FAILS.store(0, std::sync::atomic::Ordering::Relaxed);
                r
            }
            Err(e) => {
                let fails =
                    TUI_HTTP_CONNECT_FAILS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!("[HTTP Error] {}", e)));
                let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!("[Hint] Model server unreachable at {}. Start with `python start.py` or `python scripts/start_server.py`. If logs show CUDA OOM, reduce GPU layers in scripts/config.py.", app_config.base_url)));
                let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                    "[Hint] {}",
                    read_gpu_layer_hint()
                )));
                if fails >= 2
                    && let Some(oom_excerpt) = latest_oom_excerpt()
                {
                    let _ = event_tx.send(tui::TuiEvent::SystemMessage(format!(
                        "[Diagnostics] Recent model-server OOM evidence:\n{}",
                        oom_excerpt
                    )));
                }
                break;
            }
        };

        use futures_util::stream::StreamExt;

        let mut full_content = String::new();
        let mut tool_calls_map: std::collections::HashMap<usize, Value> =
            std::collections::HashMap::new();
        let mut stream = res.bytes_stream();
        let mut sse_parser = stream::SseParser::new();
        let mut had_stream_error = false;
        let mut generation_started_sent = false;
        let mut in_reasoning_block = false;
        let mut last_heartbeat = std::time::Instant::now();

        // Heartbeat interval for TUI feedback (no longer batching tokens)
        let mut heartbeat_interval = tokio::time::interval(Duration::from_millis(300));
        heartbeat_interval.tick().await; // consume the immediate first tick

        loop {
            tokio::select! {
                // Check for user interrupts
                action_opt = action_rx.recv() => {
                    match action_opt {
                        Some(tui::TuiAction::Interrupt) | Some(tui::TuiAction::Quit) => {
                            let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                                "[Generation Interrupted]".to_string()
                            ));
                            break; // Stop listening to stream
                        }
                        _ => {}
                    }
                }
                chunk_opt = stream.next() => {
                    match chunk_opt {
                        Some(Ok(bytes)) => {
                            for event in sse_parser.push_bytes(&bytes) {
                                if let stream::SseEvent::Data(data) = event
                                    && let Ok(json) = serde_json::from_str::<Value>(&data)
                                        && let Some(choices) = json.get("choices").and_then(|c| c.as_array())
                                            && let Some(choice) = choices.first() {
                                                if let Some((content, is_reasoning)) =
                                                    extract_visible_stream_choice_text(choice, exec_mode)
                                                {
                                                    if !generation_started_sent {
                                                        generation_started_sent = true;
                                                        let _ = event_tx.send(tui::TuiEvent::GenerationStarted);
                                                    }

                                                    if is_reasoning && !in_reasoning_block {
                                                        in_reasoning_block = true;
                                                        full_content.push_str("<think>");
                                                        let _ = event_tx.send(tui::TuiEvent::TokenChunk("<think>".to_string()));
                                                        let _ = event_tx.send(tui::TuiEvent::StatusUpdate("Thinking...".to_string()));
                                                    } else if !is_reasoning && in_reasoning_block {
                                                        in_reasoning_block = false;
                                                        full_content.push_str("</think>\n\n");
                                                        let _ = event_tx.send(tui::TuiEvent::TokenChunk("</think>\n\n".to_string()));
                                                        let _ = event_tx.send(tui::TuiEvent::StatusUpdate("Generating...".to_string()));
                                                    }

                                                    full_content.push_str(&content);
                                                    let _ = event_tx.send(tui::TuiEvent::TokenChunk(content));
                                                    last_heartbeat = std::time::Instant::now();
                                                }
                                                if let Some(tcs) = extract_stream_tool_calls(choice) {
                                                    for tc in tcs {
                                                        if let Some(index) = tc.get("index").and_then(|i| i.as_u64())
                                                            && let Ok(idx) = usize::try_from(index)
                                                        {
                                                            let entry = tool_calls_map.entry(idx).or_insert(json!({
                                                                "id": "",
                                                                "type": "function",
                                                                "function": { "name": "", "arguments": "" }
                                                            }));
                                                            if let Some(id) = tc.get("id").and_then(|id| id.as_str()) {
                                                                entry["id"] = json!(id);
                                                            }
                                                            if let Some(func) = tc.get("function") {
                                                                if let Some(name) = func.get("name").and_then(|n| n.as_str()) {
                                                                    let current = entry["function"]["name"].as_str().unwrap_or("");
                                                                    entry["function"]["name"] = json!(format!("{}{}", current, name));
                                                                }
                                                                if let Some(args) = func.get("arguments").and_then(|a| a.as_str()) {
                                                                    let current = entry["function"]["arguments"].as_str().unwrap_or("");
                                                                    entry["function"]["arguments"] = json!(format!("{}{}", current, args));
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                            }
                        }
                        Some(Err(e)) => {
                            had_stream_error = true;
                            if should_retry_non_stream_after_stream_error(
                                &full_content,
                                tool_calls_map.len(),
                            ) {
                                let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                                    format!("[Stream error] {}", e)
                                ));
                                let _ = event_tx.send(tui::TuiEvent::SystemMessage(
                                    "[Recovery] Retrying without stream...".to_string()
                                ));
                                let mut fallback_body = request_body.clone();
                                fallback_body["stream"] = json!(false);
                                if let Ok(fallback_res) = client.post(url).json(&fallback_body).send().await
                                    && let Ok(fallback_text) = fallback_res.text().await {
                                        let mut parsed_any = false;
                                        if let Ok(parsed) = serde_json::from_str::<Value>(&fallback_text)
                                            && let Some(choice) = parsed
                                                .get("choices")
                                                .and_then(|v| v.as_array())
                                                .and_then(|arr| arr.first())
                                            {
                                                if let Some(content) = choice
                                                    .get("message")
                                                    .and_then(|m| m.get("content"))
                                                    .and_then(|c| c.as_str())
                                                {
                                                    full_content.push_str(content);
                                                    let _ = event_tx.send(tui::TuiEvent::TokenChunk(content.to_string()));
                                                    parsed_any = true;
                                                } else if let Some(content) = choice
                                                    .get("text")
                                                    .and_then(|c| c.as_str())
                                                {
                                                    full_content.push_str(content);
                                                    let _ = event_tx.send(tui::TuiEvent::TokenChunk(content.to_string()));
                                                    parsed_any = true;
                                                }
                                                if let Some(tcs) = choice
                                                    .get("message")
                                                    .and_then(|m| m.get("tool_calls"))
                                                    .and_then(|tc| tc.as_array())
                                                {
                                                    for (idx, tc) in tcs.iter().enumerate() {
                                                        tool_calls_map.insert(idx, tc.clone());
                                                    }
                                                    parsed_any = true;
                                                }
                                            }
                                        if !parsed_any && !fallback_text.trim().is_empty() {
                                            full_content.push_str(&fallback_text);
                                            let _ = event_tx.send(tui::TuiEvent::TokenChunk(fallback_text));
                                        }
                                    }
                            }
                            break;
                        }
                        None => {
                            for event in sse_parser.finish() {
                                if let stream::SseEvent::Data(data) = event
                                    && let Ok(json) = serde_json::from_str::<Value>(&data)
                                        && let Some(choices) = json.get("choices").and_then(|c| c.as_array())
                                            && let Some(choice) = choices.first() {
                                                if let Some((content, is_reasoning)) =
                                                    extract_visible_stream_choice_text(choice, exec_mode)
                                                {
                                                    if !generation_started_sent {
                                                        generation_started_sent = true;
                                                        let _ = event_tx.send(tui::TuiEvent::GenerationStarted);
                                                    }

                                                    if is_reasoning && !in_reasoning_block {
                                                        in_reasoning_block = true;
                                                        full_content.push_str("<think>");
                                                        let _ = event_tx.send(tui::TuiEvent::TokenChunk("<think>".to_string()));
                                                        let _ = event_tx.send(tui::TuiEvent::StatusUpdate("Thinking...".to_string()));
                                                    } else if !is_reasoning && in_reasoning_block {
                                                        in_reasoning_block = false;
                                                        full_content.push_str("</think>\n\n");
                                                        let _ = event_tx.send(tui::TuiEvent::TokenChunk("</think>\n\n".to_string()));
                                                        let _ = event_tx.send(tui::TuiEvent::StatusUpdate("Generating...".to_string()));
                                                    }

                                                    full_content.push_str(&content);
                                                    let _ = event_tx.send(tui::TuiEvent::TokenChunk(content));
                                                }
                                                if let Some(tcs) = extract_stream_tool_calls(choice) {
                                                    for tc in tcs {
                                                        if let Some(index) = tc.get("index").and_then(|i| i.as_u64())
                                                            && let Ok(idx) = usize::try_from(index)
                                                        {
                                                            let entry = tool_calls_map.entry(idx).or_insert(json!({
                                                                "id": "",
                                                                "type": "function",
                                                                "function": { "name": "", "arguments": "" }
                                                            }));
                                                            if let Some(id) = tc.get("id").and_then(|id| id.as_str()) {
                                                                entry["id"] = json!(id);
                                                            }
                                                            if let Some(func) = tc.get("function") {
                                                                if let Some(name) = func.get("name").and_then(|n| n.as_str()) {
                                                                    let current = entry["function"]["name"].as_str().unwrap_or("");
                                                                    entry["function"]["name"] = json!(format!("{}{}", current, name));
                                                                }
                                                                if let Some(args) = func.get("arguments").and_then(|a| a.as_str()) {
                                                                    let current = entry["function"]["arguments"].as_str().unwrap_or("");
                                                                    entry["function"]["arguments"] = json!(format!("{}{}", current, args));
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                            }

                            // Stream ended
                            break;
                        }
                    }
                }
                _ = heartbeat_interval.tick() => {
                    // Heartbeat timer fired — provide feedback if no tokens seen recently
                    if last_heartbeat.elapsed() >= Duration::from_millis(300) {
                        let _ = event_tx.send(tui::TuiEvent::StreamingHeartbeat(
                            "Model is still working...".to_string()
                        ));
                        last_heartbeat = std::time::Instant::now();
                    }
                }
            }
        }

        // Assemble tool calls
        let mut final_tool_calls = Vec::new();
        let mut indices: Vec<usize> = tool_calls_map.keys().copied().collect();
        indices.sort();
        for idx in indices {
            final_tool_calls.push(tool_calls_map[&idx].clone());
        }

        let message_content = if full_content.is_empty() {
            if final_tool_calls.is_empty() {
                if had_stream_error {
                    Some("I hit a stream decoding error and non-stream recovery returned no visible output. Please retry.".to_string())
                } else {
                    Some("I could not produce a visible response. Please retry.".to_string())
                }
            } else {
                None
            }
        } else {
            Some(format_visible_output(&full_content, exec_mode))
        };

        let gen_signal = if generation_started_sent {
            GenerationSignal::Started
        } else {
            GenerationSignal::NotStarted
        };
        if should_replay_final_content(gen_signal, message_content.as_deref()) {
            let _ = event_tx.send(tui::TuiEvent::GenerationStarted);
            let _ = event_tx.send(tui::TuiEvent::TokenChunk(
                message_content.clone().unwrap_or_default(),
            ));
        }

        let message_tool_calls: Option<Vec<Value>> = if final_tool_calls.is_empty() {
            None
        } else {
            Some(final_tool_calls)
        };

        if message_tool_calls.is_none() {
            temperature_override = base_temperature;
        }

        // Signal response done to TUI
        let _ = event_tx.send(tui::TuiEvent::ResponseDone);

        let mut history_message = ChatMessage {
            role: "assistant".to_string(),
            content: message_content.clone(),
            tool_calls: message_tool_calls.clone(),
            tool_call_id: None,
            name: None,
        };

        if history_message.tool_calls.is_some() {
            history_message.tool_calls = None;
            if history_message.content.is_none() {
                history_message.content = Some("[assistant executed tool calls]".to_string());
            }
        }

        messages.push(history_message);

        // Execute tool calls - async non-blocking (TOOL-01, TOOL-02, TOOL-03, TOOL-04)
        if let Some(tool_calls) = &message_tool_calls {
            if tool_calls.is_empty() {
                break;
            }

            // Execute all tools concurrently via join_all (TOOL-04)
            // Track original index for result ordering (D-04)
            let tasks: Vec<_> = tool_calls
                .iter()
                .enumerate()
                .map(|(idx, tc)| {
                    let id = tc["id"].as_str().unwrap_or("").to_string();
                    let func_name = tc["function"]["name"].as_str().unwrap_or("").to_string();
                    let args_value = &tc["function"]["arguments"];
                    let parsed_args = if let Some(raw_str) = args_value.as_str() {
                        serde_json::from_str::<Value>(raw_str).unwrap_or(json!({}))
                    } else if args_value.is_object() {
                        args_value.clone()
                    } else {
                        json!({})
                    };

                    let req = ToolRequest {
                        call_id: id,
                        name: func_name.clone(),
                        arguments: parsed_args,
                        confidence: 1.0,
                    };

                    let dangerous = app_config.dangerous_commands.clone();
                    let require_confirm = app_config.require_confirmation;
                    let policy_context = PolicyContext {
                        permission_tier: app_config.permission_tier,
                        trust_level: helix_core::security::policy::TrustLevel::from_permission_tier(
                            app_config.permission_tier,
                        ),
                        exec_mode: app_config.exec_mode.clone(),
                        workspace_root: tools::get_allowed_dir(),
                        sandbox_interpreters: app_config.sandbox_interpreters,
                    };
                    let audit_store_owned = audit_store.clone();
                    let registry_owned = registry.clone();

                    let (_event_tx_inner, mut event_rx_inner) =
                        tokio::sync::mpsc::unbounded_channel::<ToolLifecycle>();
                    let event_tx_outer = event_tx.clone();
                    let func_name_for_spawn = func_name;

                    // Forward lifecycle events to TUI
                    tokio::spawn(async move {
                        while let Some(ev) = event_rx_inner.recv().await {
                            match ev {
                                ToolLifecycle::Start { name, id } => {
                                    let _ = event_tx_outer.send(tui::TuiEvent::ToolStart(
                                        tui::ToolInfo {
                                            name,
                                            arguments: id, // Fallback as arguments aren't in Start yet
                                        },
                                    ));
                                }
                                ToolLifecycle::Status { id: _, message: _ } => {
                                    // Status updates can be ignored or handled if UI supports them
                                }
                                ToolLifecycle::Result {
                                    id: _,
                                    success,
                                    output_summary,
                                } => {
                                    let _ = event_tx_outer.send(tui::TuiEvent::ToolResult(
                                        tui::ToolResultInfo {
                                            name: func_name_for_spawn.clone(),
                                            output: output_summary,
                                            success,
                                        },
                                    ));
                                }
                            }
                        }
                    });

                    let tool_runtime_owned = tool_runtime.clone();

                    async move {
                        (
                            idx,
                            tool_runtime_owned
                                .execute(
                                    req,
                                    dangerous,
                                    require_confirm,
                                    policy_context,
                                    audit_store_owned,
                                    "terminal".to_string(),
                                    registry_owned,
                                    None, // We handle TUI events manually above for now to preserve arguments
                                )
                                .await,
                        )
                    }
                })
                .collect();

            let mut results = join_all(tasks).await;
            results.sort_by_key(|(idx, _)| *idx);

            let mut critic_injections: Vec<ChatMessage> = Vec::new();
            for (_original_idx, (id, tool_result, func_name)) in results.into_iter() {
                let _ = event_tx.send(tui::TuiEvent::ToolResult(tui::ToolResultInfo {
                    name: func_name.clone(),
                    output: tool_result.output.clone(),
                    success: tool_result.success,
                }));

                if !tool_result.success && func_name == "run_terminal_command" {
                    critic_injections.push(critic_message(
                        "The previous command failed. Analyze the error output carefully. Correct your approach and retry now."
                    ));
                    temperature_override = if server_flavor == ServerFlavor::KoboldCpp {
                        0.2
                    } else {
                        0.3
                    };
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
        } else {
            break;
        }
    }
}
