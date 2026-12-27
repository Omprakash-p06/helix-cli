//! Application wiring: initialise shared services, then dispatch a command.

use std::sync::Arc;

use helix_core::agent_core::diagnostics::reasoning::DiagnosticEngine;
use helix_core::agent_core::routing::HardwareCapabilities;
use helix_core::agent_core::routing::classifier::RoutingClassifier;
use helix_core::agent_core::tool_runtime::ToolRuntime;
use helix_core::{ServerFlavor, audit, config, runtime_profile, tokens, tools, watchdog};
use reqwest::Client;
use serde_json::{Value, json};

use crate::cli::{self, Cli};
use crate::commands;
use helix_core::runtime::client::{
    ExecutionMode, SessionMode, detect_server_flavor, system_prompt_for_mode,
};

/// Long-lived services shared by every command handler.
#[derive(Debug)]
pub struct App {
    pub client: Client,
    pub app_config: config::AppConfig,
    pub registry: Arc<tools::ToolRegistry>,
    pub audit_store: Option<Arc<audit::AuditStore>>,
    pub tool_runtime: Arc<ToolRuntime>,
    pub diagnostic_engine: Arc<tokio::sync::Mutex<DiagnosticEngine>>,
    pub token_counter: Arc<tokens::TokenCounter>,
    pub routing_classifier: Arc<RoutingClassifier>,
    pub hardware_capabilities: HardwareCapabilities,
    pub watchdog: watchdog::Watchdog,
    pub runtime_profile: runtime_profile::RuntimeProfile,
    pub ctx_engine: helix_core::context::ContextEngine,
    pub persona: String,
    pub exec_mode: String,
    pub is_chat_mode: bool,
    pub server_flavor: ServerFlavor,
    pub strict_tools: bool,
    pub tools_payload: Value,
    pub generated_grammar: String,
    pub system_prompt: String,
    pub url: String,
}

impl App {
    pub fn execution_mode(&self) -> ExecutionMode {
        if self.is_chat_mode {
            ExecutionMode::Chat
        } else {
            ExecutionMode::Agentic
        }
    }

    async fn init() -> anyhow::Result<Self> {
        eprintln!("Loading configuration...");
        let mut app_config = config::AppConfig::load().map_err(anyhow::Error::msg)?;
        let client = Client::builder().user_agent("HelixAgent/0.1.0").build()?;

        let runtime = helix_core::runtime::magnitude::RuntimeLease::configured_oktin().await;
        if let Some(runtime) = &runtime {
            app_config.base_url = format!("{}/v1", runtime.endpoint());
        }
        let probed_caps = config::probe_backend_capabilities(&app_config, &client).await;
        app_config.backend_capabilities = probed_caps;
        eprintln!(
            "[Runtime] Backend capabilities probed: model={}, function_calling={}, context_window={}",
            app_config.backend_capabilities.model_id,
            app_config.backend_capabilities.function_calling,
            app_config.backend_capabilities.context_window,
        );

        let governor = helix_core::model_hub::governor::HardwareGovernor::probe();
        let cpu_cores = governor.hardware.cpu_cores;
        let is_cpu_only = !governor.plan().gpu
            || std::env::var("HELIX_GPU_LAYERS")
                .ok()
                .and_then(|v| v.parse::<i32>().ok())
                .map(|v| v == 0)
                .unwrap_or(false);

        let acceleration = if is_cpu_only {
            runtime_profile::Acceleration::CpuOnly
        } else {
            runtime_profile::Acceleration::GpuAssisted
        };
        let runtime_profile = runtime_profile::select_runtime_profile(acceleration, cpu_cores);
        eprintln!(
            "[Runtime] Selected profile: {} ({} CPU cores detected)",
            runtime_profile.as_str(),
            cpu_cores
        );

        let mut watchdog = watchdog::Watchdog::new(3, 300);
        watchdog.runtime = runtime;

        let registry = Arc::new(tools::create_default_registry());

        let audit_store = if app_config.audit_enabled {
            match audit::AuditStore::new(&app_config.audit_db_path) {
                Ok(store) => Some(Arc::new(store)),
                Err(e) => {
                    eprintln!("[Audit Warning] Failed to initialize audit store: {}", e);
                    None
                }
            }
        } else {
            None
        };

        let permission_requester: Option<Arc<dyn helix_core::types::PermissionRequester>> =
            if app_config.exec_mode != "server" {
                Some(Arc::new(crate::tui::approval::TerminalPermissionRequester))
            } else {
                None
            };
        let snapshot_manager = Arc::new(
            helix_core::agent_core::repair::snapshots::SnapshotManager::new(".helix/backups"),
        );
        let safety_loop = Arc::new(helix_core::agent_core::repair::workflow::SafetyLoop::new(
            snapshot_manager,
        ));
        let tool_runtime = Arc::new(ToolRuntime::new(permission_requester, Some(safety_loop)));

        let diagnostic_engine = Arc::new(tokio::sync::Mutex::new(
            helix_core::agent_core::diagnostics::reasoning::DiagnosticEngine::new(
                audit_store.clone(),
            ),
        ));

        let token_counter = Arc::new(tokens::TokenCounter::new(&app_config.base_url));
        let routing_classifier = Arc::new(RoutingClassifier::new());
        let mut hardware_capabilities = HardwareCapabilities::from_runtime_profile(
            &runtime_profile,
            if is_cpu_only {
                0.0
            } else {
                governor.headroom().vram_gb
            },
            acceleration,
            cpu_cores,
        );

        hardware_capabilities.ram_gb = governor.available_ram_gb;
        let workspace_root = tools::get_allowed_dir();
        let helix_dir = workspace_root.join(".helix");
        let context_db_path = helix_dir.join("helix_context.db");
        eprintln!(
            "\n[Context] Initializing symbol index... (incremental — only changed files re-indexed)"
        );
        let mut ctx_engine =
            helix_core::context::ContextEngine::new(&context_db_path, &workspace_root)?;
        let ctx_stats = ctx_engine.initialize().unwrap_or_else(|e| {
            eprintln!(
                "  [!] Context engine initialization failed: {} — continuing without index",
                e
            );
            helix_core::context::IndexStats::default()
        });
        eprintln!(
            "  [✓] Index complete: {} files indexed, {} skipped, {} symbols found",
            ctx_stats.indexed, ctx_stats.skipped, ctx_stats.symbols_found
        );

        let repo_skeleton = ctx_engine.build_repo_skeleton(5_000);

        let dot_dir = ctx_engine
            .db_path
            .parent()
            .map(|dir| dir.join("graphs"))
            .unwrap_or_else(|| std::path::PathBuf::from(".helix/graphs"));
        if let Some(idx) = &ctx_engine.indexer {
            let dot = idx.export_dot_graph();
            let dot_path = dot_dir.join(format!(
                "architecture_{}.dot",
                chrono::Local::now().format("%Y-%m-%d")
            ));
            let written = async {
                tokio::fs::create_dir_all(&dot_dir).await?;
                tokio::fs::write(&dot_path, &dot).await
            }
            .await;
            match written {
                Ok(()) => eprintln!(
                    "  [✓] Architecture graph exported to {}",
                    dot_path.display()
                ),
                Err(err) => eprintln!("  [!] Failed to export architecture graph: {err}"),
            }
        }

        let persona = std::env::var("AGENT_PERSONA").unwrap_or_else(|_| "os_assistant".to_string());
        let exec_mode = app_config.exec_mode.clone();
        let is_chat_mode = exec_mode == "chat";
        let url = format!(
            "{}/chat/completions",
            app_config.base_url.trim_end_matches('/')
        );
        let server_flavor = detect_server_flavor(&client, &app_config.base_url).await;
        let strict_tools = server_flavor != ServerFlavor::KoboldCpp;
        let mut tools_payload = if is_chat_mode {
            json!([])
        } else {
            registry.build_tools_payload(
                &persona,
                if strict_tools {
                    helix_core::tools::SchemaMode::Strict
                } else {
                    helix_core::tools::SchemaMode::Standard
                },
            )
        };
        let spec = helix_core::context::prompt::cached_profile(&app_config.model_name);
        helix_core::context::prompt::constrain_tools(&mut tools_payload, spec.as_ref());
        if server_flavor == ServerFlavor::KoboldCpp {
            eprintln!(
                "[Runtime] Detected KoboldCPP endpoint. Stripping 'strict' tags for schema compatibility, but enforcing native GBNF grammar for 100% accuracy."
            );
        }

        let exec_mode_kind = if is_chat_mode {
            ExecutionMode::Chat
        } else {
            ExecutionMode::Agentic
        };
        let generated_grammar = helix_core::context::prompt::tool_grammar(
            exec_mode_kind,
            server_flavor,
            &tools_payload,
            spec.as_ref(),
        );
        if !is_chat_mode && generated_grammar.is_empty() {
            eprintln!(
                "[Runtime] Tool grammar disabled for this backend; using native tool-calling."
            );
        }

        let system_prompt = helix_core::context::prompt::system(
            &system_prompt_for_mode(&exec_mode, &persona, &app_config),
            &repo_skeleton,
        );

        Ok(Self {
            client,
            app_config,
            registry,
            audit_store,
            tool_runtime,
            diagnostic_engine,
            token_counter,
            routing_classifier,
            hardware_capabilities,
            watchdog,
            runtime_profile,
            ctx_engine,
            persona,
            exec_mode,
            is_chat_mode,
            server_flavor,
            strict_tools,
            tools_payload,
            generated_grammar,
            system_prompt,
            url,
        })
    }
}

pub async fn run(cli: Cli) -> anyhow::Result<()> {
    if let Some(command) = cli.command {
        match command {
            cli::Command::Models(args) => {
                commands::models::run(args).await?;
                return Ok(());
            }
            cli::Command::Runtime(args) => {
                commands::runtime::run(args).await?;
                return Ok(());
            }
            cli::Command::Daemon(args) => {
                commands::daemon::run(args).await?;
                return Ok(());
            }
            cli::Command::McpServe(args) => {
                commands::mcp::run(args).await?;
                return Ok(());
            }
            cli::Command::Review(args) => {
                let exit_code = commands::review::run(args).await?;
                if exit_code != 0 {
                    std::process::exit(exit_code);
                }
                return Ok(());
            }
            cli::Command::Doctor(args) => {
                let exit_code = commands::doctor::run(args).await?;
                if exit_code != 0 {
                    std::process::exit(exit_code);
                }
                return Ok(());
            }
        }
    }

    let mut app = App::init().await?;
    let ui_mode = std::env::var("HELIX_UI_MODE").unwrap_or_else(|_| "terminal".to_string());

    if cli.audit_query {
        match &app.audit_store {
            Some(store) => commands::audit::run(store)?,
            None => println!("[!] Audit logging is disabled in current configuration."),
        }
        return Ok(());
    }

    let initial_prompt = cli.prompt.clone();
    let session_mode = if initial_prompt.is_some() {
        SessionMode::Eval
    } else {
        SessionMode::Interactive
    };

    let show_thinking = if cli.show_thinking {
        commands::chat::ShowThinking::Show
    } else {
        commands::chat::ShowThinking::Collapsed
    };
    if ui_mode == "tui" {
        commands::chat::run_tui(&mut app, cli.layout_mode(), initial_prompt, session_mode).await?;
    } else {
        commands::chat::run_terminal(&mut app, initial_prompt, session_mode, show_thinking).await?;
    }

    Ok(())
}
