//! Tool execution, slash-command handling, and the TUI streaming turn loop.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use helix_core::agent_core::routing::{ModelCapabilities, RoutingDecision};
use helix_core::agent_core::tool_runtime::{ToolRequest, ToolResult, ToolRuntime};
use helix_core::security::policy::{PolicyContext, TrustLevel};
use helix_core::stream::{SseEvent, SseParser};
use helix_core::{ChatMessage, ServerFlavor, critic_message, tools};
use serde_json::{Value, json};
use tokio::sync::mpsc::{Receiver, Sender};

use super::format::{
    DeltaKind, ReasoningTracker, StreamStatus, compose_assistant_turn, finalize_tool_calls,
    merge_tool_call_delta, parse_choice, parse_tool_arguments, recover_non_stream,
};
use super::{TurnContext, send_event};
use crate::app::App;
use crate::tui::{self, ToolResultInfo, TuiEvent};
use helix_core::runtime::client::{
    GenerationSignal, TUI_HTTP_CONNECT_FAILS, chat_max_tokens, is_model_server_reachable,
    latest_oom_excerpt, read_gpu_layer_hint, send_with_recovery, should_replay_final_content,
    should_retry_non_stream_after_stream_error,
};

/// Outcome of the deterministic routing pre-check.
pub(crate) enum RouteOutcome {
    /// A tool ran directly, without contacting the model.
    Deterministic { tool_name: String, output: String },
    /// The model is offline and the input needs one.
    Offline { reason: String },
    /// The request should be sent to the model.
    Model,
}

/// Classify an input and, when deterministic, execute its tool immediately.
pub(crate) async fn route_input(app: &mut App, input: &str) -> RouteOutcome {
    let is_online = is_model_server_reachable(&app.client, &app.app_config.base_url).await;
    let model_capabilities = ModelCapabilities::from_backend(
        &app.app_config.backend_capabilities,
        if is_online {
            helix_core::agent_core::routing::Availability::Online
        } else {
            helix_core::agent_core::routing::Availability::Offline
        },
    );
    let decision =
        app.routing_classifier
            .classify(input, &app.hardware_capabilities, &model_capabilities);

    match decision {
        RoutingDecision::Deterministic { tool_name, args } => {
            let output = match app.registry.get(&tool_name) {
                Some(tool) => {
                    let policy_ctx = PolicyContext::default();
                    tool.execute(
                        args,
                        &app.app_config.dangerous_commands,
                        app.app_config.confirmation_policy(),
                        &policy_ctx,
                    )
                    .output
                }
                None => format!("[Routing] Unknown deterministic tool '{tool_name}'."),
            };
            RouteOutcome::Deterministic { tool_name, output }
        }
        RoutingDecision::ToolOnlyFallback { reason, .. } => RouteOutcome::Offline { reason },
        _ => RouteOutcome::Model,
    }
}

/// Execute every tool call of one assistant turn concurrently.
pub(crate) async fn execute_tool_calls(
    ctx: &TurnContext<'_>,
    tool_calls: &[Value],
    session_id: &str,
) -> Vec<(String, ToolResult, String)> {
    let tasks: Vec<_> = tool_calls
        .iter()
        .enumerate()
        .map(|(idx, tc)| {
            let id = tc["id"].as_str().unwrap_or("").to_string();
            let func_name = tc["function"]["name"].as_str().unwrap_or("").to_string();
            let parsed_args = parse_tool_arguments(&tc["function"]["arguments"]);
            let req = ToolRequest {
                call_id: id,
                name: func_name,
                arguments: parsed_args,
                confidence: 1.0,
            };

            let dangerous = ctx.app_config.dangerous_commands.clone();
            let require_confirm = ctx.app_config.confirmation_policy();
            let policy_context = PolicyContext {
                permission_tier: ctx.app_config.permission_tier,
                trust_level: TrustLevel::from_permission_tier(ctx.app_config.permission_tier),
                exec_mode: ctx.app_config.exec_mode.clone(),
                workspace_root: tools::get_allowed_dir(),
                sandbox_interpreters: ctx.app_config.sandbox_interpreters,
            };
            let audit_store = ctx.audit_store.clone();
            let registry = std::sync::Arc::clone(&ctx.registry);
            let runtime: std::sync::Arc<ToolRuntime> = std::sync::Arc::clone(&ctx.tool_runtime);
            let session = session_id.to_string();

            async move {
                (
                    idx,
                    runtime
                        .execute(
                            req,
                            dangerous,
                            require_confirm,
                            policy_context,
                            audit_store,
                            session,
                            registry,
                            None,
                        )
                        .await,
                )
            }
        })
        .collect();

    let mut results = join_all(tasks).await;
    results.sort_by_key(|(idx, _)| *idx);
    results.into_iter().map(|(_, result)| result).collect()
}

/// Streaming state for a single TUI generation.
struct TurnStreamState {
    content: String,
    tool_calls: HashMap<usize, Value>,
    generation_started: bool,
    reasoning: ReasoningTracker,
    last_heartbeat: Instant,
    had_stream_error: bool,
}

impl TurnStreamState {
    fn new() -> Self {
        Self {
            content: String::new(),
            tool_calls: HashMap::new(),
            generation_started: false,
            reasoning: ReasoningTracker::default(),
            last_heartbeat: Instant::now(),
            had_stream_error: false,
        }
    }

    /// Apply one streamed choice, emitting token and status events.
    async fn apply_choice(
        &mut self,
        choice: &Value,
        mode: helix_core::runtime::client::ExecutionMode,
        event_tx: &Sender<TuiEvent>,
    ) {
        if let Some((text, kind, deltas)) = parse_choice(choice, mode) {
            let is_reasoning = kind == DeltaKind::Reasoning;
            if !text.is_empty() || is_reasoning {
                if !self.generation_started {
                    self.generation_started = true;
                    send_event(event_tx, TuiEvent::GenerationStarted).await;
                }
                if let Some(marker) = self.reasoning.observe(kind) {
                    self.content.push_str(marker);
                    send_event(event_tx, TuiEvent::TokenChunk(marker.to_string())).await;
                    send_event(
                        event_tx,
                        TuiEvent::StatusUpdate(
                            if is_reasoning {
                                "Thinking..."
                            } else {
                                "Generating..."
                            }
                            .to_string(),
                        ),
                    )
                    .await;
                }
                self.content.push_str(&text);
                send_event(event_tx, TuiEvent::TokenChunk(text)).await;
                self.last_heartbeat = Instant::now();
            }
            for delta in deltas {
                merge_tool_call_delta(&mut self.tool_calls, &delta);
            }
        }
    }
}

/// Run one assistant turn in the TUI, streaming tokens and executing tool calls.
pub(crate) async fn run_tui_turn(
    ctx: &mut TurnContext<'_>,
    messages: &mut Vec<ChatMessage>,
    action_rx: &mut Receiver<tui::TuiAction>,
    event_tx: &Sender<TuiEvent>,
) {
    let base_temperature: f64 = if ctx.server_flavor == ServerFlavor::KoboldCpp {
        0.05
    } else {
        0.1
    };
    let mut temperature_override = base_temperature;

    for _round in 0..20 {
        let current_tokens = ctx.token_counter.count_message_tokens(messages).await;
        send_event(
            event_tx,
            TuiEvent::ContextUpdate(current_tokens, ctx.app_config.context_size),
        )
        .await;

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
            send_event(
                event_tx,
                TuiEvent::SystemMessage(
                    "[Memory Alert] Compaction complete. History condensed.".to_string(),
                ),
            )
            .await;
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

        send_event(event_tx, TuiEvent::Status("Generating...".to_string())).await;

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
            Ok(response) => {
                TUI_HTTP_CONNECT_FAILS.store(0, std::sync::atomic::Ordering::Relaxed);
                response
            }
            Err(err) => {
                let fails =
                    TUI_HTTP_CONNECT_FAILS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                send_event(
                    event_tx,
                    TuiEvent::SystemMessage(format!("[HTTP Error] {err}")),
                )
                .await;
                send_event(
                    event_tx,
                    TuiEvent::SystemMessage(format!(
                        "[Hint] Model server unreachable at {}. Run `helix doctor` to diagnose the local runtime.",
                        ctx.app_config.base_url
                    )),
                ).await;
                send_event(
                    event_tx,
                    TuiEvent::SystemMessage(format!("[Hint] {}", read_gpu_layer_hint())),
                )
                .await;
                if fails >= 2
                    && let Some(oom_excerpt) = latest_oom_excerpt()
                {
                    send_event(
                        event_tx,
                        TuiEvent::SystemMessage(format!(
                            "[Diagnostics] Recent model-server OOM evidence:\n{oom_excerpt}"
                        )),
                    )
                    .await;
                }
                break;
            }
        };

        use futures_util::stream::StreamExt;

        let mode = ctx.exec_mode;
        let mut state = TurnStreamState::new();
        let mut stream = res.bytes_stream();
        let mut sse_parser = SseParser::new();
        let mut heartbeat_interval = tokio::time::interval(Duration::from_millis(300));
        heartbeat_interval.tick().await;

        loop {
            tokio::select! {
                action_opt = action_rx.recv() => {
                    match action_opt {
                        Some(tui::TuiAction::Interrupt) | Some(tui::TuiAction::Quit) => {
                            send_event(
                                event_tx,
                                TuiEvent::SystemMessage("[Generation Interrupted]".to_string()),
                            ).await;
                            break;
                        }
                        _ => {}
                    }
                }
                chunk_opt = stream.next() => {
                    match chunk_opt {
                        Some(Ok(bytes)) => {
                            for event in sse_parser.push_bytes(&bytes) {
                                if let SseEvent::Data(data) = event
                                    && let Ok(json) = serde_json::from_str::<Value>(&data)
                                    && let Some(choice) = json
                                        .get("choices")
                                        .and_then(Value::as_array)
                                        .and_then(|choices| choices.first())
                                {
                                    state.apply_choice(choice, mode, event_tx).await;
                                }
                            }
                        }
                        Some(Err(err)) => {
                            state.had_stream_error = true;
                            if should_retry_non_stream_after_stream_error(
                                &state.content,
                                state.tool_calls.len(),
                            ) {
                                send_event(
                                    event_tx,
                                    TuiEvent::SystemMessage(format!("[Stream error] {err}")),
                                ).await;
                                send_event(
                                    event_tx,
                                    TuiEvent::SystemMessage(
                                        "[Recovery] Retrying without stream...".to_string(),
                                    ),
                                ).await;
                                if let Some((content, tool_calls)) =
                                    recover_non_stream(ctx.client, ctx.url, &request_body).await
                                {
                                    if !content.is_empty() {
                                        state.content.push_str(&content);
                                        send_event(event_tx, TuiEvent::TokenChunk(content)).await;
                                    }
                                    for (idx, tc) in tool_calls.into_iter().enumerate() {
                                        state.tool_calls.insert(idx, tc);
                                    }
                                }
                            }
                            break;
                        }
                        None => {
                            for event in sse_parser.finish() {
                                if let SseEvent::Data(data) = event
                                    && let Ok(json) = serde_json::from_str::<Value>(&data)
                                    && let Some(choice) = json
                                        .get("choices")
                                        .and_then(Value::as_array)
                                        .and_then(|choices| choices.first())
                                {
                                    state.apply_choice(choice, mode, event_tx).await;
                                }
                            }
                            break;
                        }
                    }
                }
                _ = heartbeat_interval.tick() => {
                    if state.last_heartbeat.elapsed() >= Duration::from_millis(300) {
                        send_event(
                            event_tx,
                            TuiEvent::StreamingHeartbeat(
                                "Model is still working...".to_string(),
                            ),
                        ).await;
                        state.last_heartbeat = Instant::now();
                    }
                }
            }
        }

        let final_tool_calls = finalize_tool_calls(&state.tool_calls);
        let status = if state.had_stream_error {
            StreamStatus::Errored
        } else {
            StreamStatus::Complete
        };
        let turn = compose_assistant_turn(&state.content, status, final_tool_calls, mode);

        let gen_signal = if state.generation_started {
            GenerationSignal::Started
        } else {
            GenerationSignal::NotStarted
        };
        if should_replay_final_content(gen_signal, turn.content.as_deref()) {
            send_event(event_tx, TuiEvent::GenerationStarted).await;
            send_event(
                event_tx,
                TuiEvent::TokenChunk(turn.content.clone().unwrap_or_default()),
            )
            .await;
        }

        send_event(event_tx, TuiEvent::ResponseDone).await;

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
            send_event(
                event_tx,
                TuiEvent::ToolResult(ToolResultInfo {
                    name: func_name.clone(),
                    output: tool_result.output.clone(),
                    success: tool_result.success,
                }),
            )
            .await;

            if !tool_result.success && func_name == "run_terminal_command" {
                critic_injections.push(critic_message(
                    "The previous command failed. Analyze the error output carefully. Correct your approach and retry now.",
                ));
                temperature_override = if ctx.server_flavor == ServerFlavor::KoboldCpp {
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
    }
}
