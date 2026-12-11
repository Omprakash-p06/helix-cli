//! Validates tool-registry discovery payloads and the web handler contracts
//! through `agent_rs`'s public API. These checks used to `include!` private
//! source files, which duplicated the library's unit tests in a second binary.

use axum::extract::State;
use helix_cli::server::{AppState, context_handler, status_handler, tools_handler};
use helix_core::agent_core::tool_runtime::ToolRuntime;
use helix_core::config::AppConfig;
use helix_core::security::policy::PermissionTier;
use helix_core::types::ServerFlavor;
use reqwest::Client;
use serde_json::json;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

fn env_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn sample_state() -> AppState {
    AppState {
        client: Client::new(),
        tool_runtime: Arc::new(ToolRuntime::new(None, None)),
        app_config: AppConfig {
            base_url: "http://127.0.0.1:8080/v1".to_string(),
            model_name: "demo-model".to_string(),
            context_size: 8192,
            require_confirmation: true,
            dangerous_commands: vec!["rm".to_string()],
            exec_mode: "agentic".to_string(),
            chat_system_prompt: "chat prompt".to_string(),
            agentic_system_prompt: "agentic prompt".to_string(),
            tool_permission_tier: "workspace_write".to_string(),
            audit_enabled: true,
            audit_db_path: "logs/audit.db".to_string(),
            sandbox_interpreters: true,
            permission_tier: PermissionTier::WorkspaceWrite,
            backend_capabilities: Default::default(),
        },
        generated_grammar: String::new(),
        tools_payload: json!([]),
        server_flavor: ServerFlavor::LlamaCpp,
        audit_store: None,
        tool_registry: Arc::new(helix_core::tools::create_default_registry()),
        token_counter: Arc::new(helix_core::tokens::TokenCounter::new(
            "http://127.0.0.1:8080/v1",
        )),
        routing_classifier: Arc::new(
            helix_core::agent_core::routing::classifier::RoutingClassifier::new(),
        ),
        hardware_capabilities:
            helix_core::agent_core::routing::HardwareCapabilities::from_environment(8.0, false, 8),
    }
}

#[test]
fn registry_exposes_all_builtins_and_persona_filters_payloads() {
    let registry = helix_core::tools::create_default_registry();
    let names: HashSet<String> = registry
        .list_tools()
        .into_iter()
        .map(|tool| tool.name())
        .collect();

    let expected = HashSet::from([
        "run_terminal_command".to_string(),
        "read_file".to_string(),
        "write_file".to_string(),
        "append_file".to_string(),
        "list_directory".to_string(),
        "get_system_stats".to_string(),
        "search_codebase".to_string(),
        "list_processes".to_string(),
        "get_service_status".to_string(),
        "search_system_files".to_string(),
        "get_system_logs".to_string(),
        "service_repair".to_string(),
        "package_repair".to_string(),
        "permission_repair".to_string(),
    ]);

    assert_eq!(names, expected);

    let os_assistant_payload = registry.build_tools_payload("os_assistant", true);
    let os_tools = os_assistant_payload.as_array().expect("payload array");
    assert_eq!(os_tools.len(), 14);
    assert!(
        os_tools
            .iter()
            .any(|tool| tool["function"]["name"] == "run_terminal_command")
    );
    assert!(
        os_tools
            .iter()
            .any(|tool| tool["function"]["name"] == "search_codebase")
    );

    let coder_payload = registry.build_tools_payload("coder", true);
    let coder_tools = coder_payload.as_array().expect("payload array");
    assert_eq!(coder_tools.len(), 10);
    assert!(
        !coder_tools
            .iter()
            .any(|tool| tool["function"]["name"] == "run_terminal_command")
    );
    assert!(
        coder_tools
            .iter()
            .any(|tool| tool["function"]["name"] == "write_file")
    );
}

#[tokio::test]
async fn status_and_context_endpoints_return_expected_contracts() {
    let state = sample_state();

    let status = status_handler(State(state.clone())).await;
    assert_eq!(status.0.status, "ok");
    assert_eq!(status.0.version, "0.1.0");
    assert_eq!(status.0.model, "demo-model");
    assert_eq!(status.0.server_flavor, "LlamaCpp");

    let context = context_handler().await;
    assert!(!context.0.workspace_root.is_empty());
    assert!(!context.0.git_branch.is_empty());
}

#[tokio::test]
#[expect(
    unsafe_code,
    reason = "Integration test mutates AGENT_PERSONA under an async Mutex guard"
)]
async fn tools_handler_matches_registry_discovery_payload() {
    let _guard = env_lock().lock().await;
    // SAFETY: the env lock above serialises this process-global mutation, and
    // the variable is removed before the test returns.
    unsafe {
        std::env::set_var("AGENT_PERSONA", "os_assistant");
    }

    let state = sample_state();
    let actual = tools_handler(State(state.clone())).await.0;
    let expected = state
        .tool_registry
        .build_tools_payload("os_assistant", true);
    assert_eq!(actual, expected);

    // SAFETY: see the set_var call above.
    unsafe {
        std::env::remove_var("AGENT_PERSONA");
    }
}
