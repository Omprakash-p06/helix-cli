//! Chat command handlers: the ratatui TUI loop and the plain terminal REPL.

mod format;
pub mod output_hygiene;
mod session_loop;
mod tool_dispatch;

pub use output_hygiene::ShowThinking;
pub use session_loop::{run_terminal, run_tui};

use std::io::Write;
use std::sync::Arc;

use helix_core::agent_core::tool_runtime::{ToolRequest, ToolRuntime};
use helix_core::security::policy::PolicyContext;
use helix_core::{ChatMessage, audit, config, runtime_profile, tokens, tools, watchdog};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::mpsc::Sender;

use crate::app::App;
use crate::tui::TuiEvent;
use crate::tui::api::ConnectionState;
use helix_core::runtime::client::{
    ExecutionMode, sync_system_prompt_message, system_prompt_for_mode,
};

/// Bundles everything one model turn needs so the streaming loops stay readable.
pub(crate) struct TurnContext<'a> {
    pub client: &'a Client,
    pub url: &'a str,
    pub app_config: &'a config::AppConfig,
    pub tools_payload: &'a Value,
    pub generated_grammar: &'a str,
    pub exec_mode: ExecutionMode,
    pub server_flavor: helix_core::ServerFlavor,
    pub watchdog: &'a mut watchdog::Watchdog,
    pub profile: &'a runtime_profile::RuntimeProfile,
    pub audit_store: Option<Arc<audit::AuditStore>>,
    pub registry: Arc<tools::ToolRegistry>,
    pub tool_runtime: Arc<ToolRuntime>,
    pub token_counter: Arc<tokens::TokenCounter>,
}

impl<'a> TurnContext<'a> {
    fn request(&self, messages: &[helix_core::ChatMessage], temperature: f64) -> Value {
        helix_core::context::prompt::Completion {
            model: &self.app_config.model_name,
            tools: self.tools_payload,
            grammar: self.generated_grammar,
            mode: self.exec_mode,
            context: self.app_config.context_size,
        }
        .request(messages, temperature)
    }

    /// Borrow the live application state for one model turn.
    pub(crate) fn new(app: &'a mut App) -> Self {
        let exec_mode = app.execution_mode();
        Self {
            client: &app.client,
            url: &app.url,
            app_config: &app.app_config,
            tools_payload: &app.tools_payload,
            generated_grammar: &app.generated_grammar,
            exec_mode,
            server_flavor: app.server_flavor,
            watchdog: &mut app.watchdog,
            profile: &app.runtime_profile,
            audit_store: app.audit_store.clone(),
            registry: std::sync::Arc::clone(&app.registry),
            tool_runtime: std::sync::Arc::clone(&app.tool_runtime),
            token_counter: std::sync::Arc::clone(&app.token_counter),
        }
    }
}

/// Send a TUI event without silently discarding a closed-channel error.
pub(crate) async fn send_event(tx: &Sender<TuiEvent>, event: TuiEvent) {
    if tx.send(event).await.is_err() {
        eprintln!("[TUI] Event channel closed; dropping event.");
    }
}

/// Flush stdout, reporting I/O failures instead of ignoring them.
pub(crate) fn flush_stdout() {
    if let Err(err) = std::io::stdout().flush() {
        eprintln!("[stdout] Failed to flush: {err}");
    }
}

/// Build a user-role chat message.
pub(crate) fn user_message(text: String) -> ChatMessage {
    ChatMessage {
        role: "user".to_string(),
        content: Some(text),
        tool_calls: None,
        tool_call_id: None,
        name: None,
    }
}

/// Push the full HUD snapshot the TUI stores for the sidebar and status bar.
pub(crate) async fn send_context_snapshot(
    app: &App,
    tx: &Sender<TuiEvent>,
    tokens_used: usize,
    connection: &ConnectionState,
) {
    send_event(
        tx,
        TuiEvent::ContextSnapshot {
            tokens_used,
            max_tokens: app.app_config.context_size,
            files: Vec::new(),
            model_name: app.app_config.model_name.clone(),
            exec_mode: app.exec_mode.clone(),
            connection: connection.clone(),
        },
    )
    .await;
}

/// Reset conversation history while preserving the system prompt.
pub(crate) fn clear_messages(messages: &mut Vec<ChatMessage>) {
    if matches!(messages.first(), Some(msg) if msg.role == "system") {
        messages.truncate(1);
    } else {
        messages.clear();
    }
}
/// Dispatch a slash command issued from the TUI.
pub(crate) async fn handle_system_command(
    app: &mut App,
    messages: &mut Vec<ChatMessage>,
    command: &str,
    event_tx: &Sender<TuiEvent>,
    connection: &ConnectionState,
) {
    let command = command.trim();

    if command == "/clear" {
        clear_messages(messages);
        send_event(event_tx, TuiEvent::ClearHistory).await;
        send_event(
            event_tx,
            TuiEvent::SystemMessage("[Context Cleared]".to_string()),
        )
        .await;
        let current_tokens = app.token_counter.count_message_tokens(messages).await;
        send_event(
            event_tx,
            TuiEvent::ContextUpdate(current_tokens, app.app_config.context_size),
        )
        .await;
        send_context_snapshot(app, event_tx, current_tokens, connection).await;
    } else if command.starts_with("/mode") {
        handle_mode_command(app, messages, command, event_tx, connection).await;
    } else if command.starts_with("/diagnose") {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(
                "[Diagnostics] Running cross-platform OS & system health checks...".to_string(),
            ),
        )
        .await;
        let req = ToolRequest {
            call_id: "diag-slash-cmd".to_string(),
            name: "get_system_stats".to_string(),
            arguments: json!({}),
            confidence: 1.0,
        };
        let (_, res, _) = app
            .tool_runtime
            .execute(
                req,
                app.app_config.dangerous_commands.clone(),
                app.app_config.confirmation_policy(),
                PolicyContext::default(),
                app.audit_store.clone(),
                "tui-session".to_string(),
                std::sync::Arc::clone(&app.registry),
                None,
            )
            .await;
        send_event(
            event_tx,
            TuiEvent::SystemMessage(format!("[Diagnostics Result]\n{}", res.output)),
        )
        .await;
    } else if command.starts_with("/status") {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(format!(
                "[Helix Status]\nModel: {}\nBase URL: {}\nContext Size: {} tokens\nExec Mode: {}\nAudit Logging: {}\nSandbox Interpreters: {}",
                app.app_config.model_name,
                app.app_config.base_url,
                app.app_config.context_size,
                app.exec_mode,
                app.app_config.audit_enabled,
                app.app_config.sandbox_interpreters,
            )),
        ).await;
    } else if command.starts_with("/context") {
        let parts: Vec<&str> = command.split_whitespace().collect();
        let subcmd = parts.get(1).copied().unwrap_or("inspect");
        if subcmd == "skeleton" {
            let query = helix_core::context::ContextQuery {
                query: String::new(),
                token_budget: 4000,
                depth: 0,
                budget_tier: helix_core::context::ContextBudgetTier::LocalStandard,
            };
            match app.ctx_engine.build_context(&query) {
                Ok(ctx) => {
                    send_event(
                        event_tx,
                        TuiEvent::SystemMessage(format!("[Context Skeleton]\n{ctx}")),
                    )
                    .await;
                }
                Err(err) => {
                    send_event(
                        event_tx,
                        TuiEvent::SystemMessage(format!("[Context Error] {err}")),
                    )
                    .await;
                }
            }
        } else {
            send_event(
                event_tx,
                TuiEvent::SystemMessage(
                    "[Context Engine]\nIndexed Symbols in SQLite cache: active\nDurable Session Memory: active\nUsage: /context skeleton | /context inspect".to_string(),
                ),
            ).await;
        }
    } else if command.starts_with("/history") {
        let resume_text = if let Some(mem) = &app.ctx_engine.memory {
            mem.resume_session("tui-session")
        } else {
            "[Durable Memory] Memory engine not initialized.".to_string()
        };
        send_event(
            event_tx,
            TuiEvent::SystemMessage(format!("[Durable Session Memory]\n{resume_text}")),
        )
        .await;
    } else if command.starts_with("/research") {
        let parts: Vec<&str> = command.split_whitespace().collect();
        let query = if parts.len() > 1 {
            parts[1..].join(" ")
        } else {
            "rust latest best practices".to_string()
        };
        send_event(
            event_tx,
            TuiEvent::SystemMessage(format!(
                "[Web Research] Gathering external intelligence for: '{query}'..."
            )),
        )
        .await;
        if let Some(brief) = app
            .ctx_engine
            .enrich_with_research(&query, "tui-session")
            .await
        {
            send_event(
                event_tx,
                TuiEvent::SystemMessage(format!(
                    "[Research Brief]\n{}\nCitations: {}",
                    brief.to_context_string(),
                    brief.citations.len()
                )),
            )
            .await;
        } else {
            send_event(
                event_tx,
                TuiEvent::SystemMessage(
                    "[Web Research] No fresh external sources required or pipeline returned empty."
                        .to_string(),
                ),
            )
            .await;
        }
    } else if command.starts_with("/repair") {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(
                "[Repair Guide] Available diagnostic tools: get_system_stats, list_processes, view_system_logs, check_path_permission.\nRun /diagnose first to inspect root causes.".to_string(),
            ),
        ).await;
    } else {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(format!("[Unknown command] {command}")),
        )
        .await;
    }
}

/// Switch between chat and agentic execution modes.
async fn handle_mode_command(
    app: &mut App,
    messages: &mut Vec<ChatMessage>,
    command: &str,
    event_tx: &Sender<TuiEvent>,
    connection: &ConnectionState,
) {
    let parts: Vec<&str> = command.split_whitespace().collect();

    if parts.len() == 1 || (parts.len() == 2 && parts[1].eq_ignore_ascii_case("status")) {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(format!(
                "[Mode] Current mode: {}. Use `/mode chat` or `/mode agentic`.",
                app.exec_mode
            )),
        )
        .await;
        return;
    }

    if parts.len() != 2 {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(
                "[Mode] Usage: /mode chat | /mode agentic | /mode status".to_string(),
            ),
        )
        .await;
        return;
    }

    let requested_mode = parts[1].to_lowercase();
    if requested_mode != "chat" && requested_mode != "agentic" {
        send_event(
            event_tx,
            TuiEvent::SystemMessage("[Mode] Unknown mode. Use `chat` or `agentic`.".to_string()),
        )
        .await;
        return;
    }

    if requested_mode == app.exec_mode {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(format!("[Mode] Already in {} mode.", app.exec_mode)),
        )
        .await;
        return;
    }

    app.exec_mode = requested_mode;
    app.is_chat_mode = app.exec_mode == "chat";
    let tools_payload = if app.is_chat_mode {
        json!([])
    } else {
        app.registry.build_tools_payload(
            &app.persona,
            if app.strict_tools {
                helix_core::tools::SchemaMode::Strict
            } else {
                helix_core::tools::SchemaMode::Standard
            },
        )
    };
    app.tools_payload = tools_payload;
    let spec = helix_core::context::prompt::cached_profile(&app.app_config.model_name);
    helix_core::context::prompt::constrain_tools(&mut app.tools_payload, spec.as_ref());

    app.generated_grammar = helix_core::context::prompt::tool_grammar(
        app.execution_mode(),
        app.server_flavor,
        &app.tools_payload,
        spec.as_ref(),
    );
    if !app.is_chat_mode && app.generated_grammar.is_empty() {
        send_event(
            event_tx,
            TuiEvent::SystemMessage(
                "[Mode] Tool grammar is disabled for this backend; using native tool-calling. Set HELIX_FORCE_TOOL_GRAMMAR=1 to force grammar.".to_string(),
            ),
        ).await;
    }

    app.system_prompt = helix_core::context::prompt::system(
        &system_prompt_for_mode(&app.exec_mode, &app.persona, &app.app_config),
        &app.ctx_engine.build_repo_skeleton(5000),
    );
    sync_system_prompt_message(messages, &app.system_prompt);
    let current_tokens = app.token_counter.count_message_tokens(messages).await;
    send_event(
        event_tx,
        TuiEvent::ContextUpdate(current_tokens, app.app_config.context_size),
    )
    .await;
    send_context_snapshot(app, event_tx, current_tokens, connection).await;
    send_event(
        event_tx,
        TuiEvent::SystemMessage(format!("[Mode] Switched to {} mode.", app.exec_mode)),
    )
    .await;
}
