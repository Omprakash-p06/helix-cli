//! Model-server transport helpers shared by the CLI and TUI command handlers.

use crate::{
    ChatMessage, ServerFlavor, config, expose_think_blocks, runtime_profile, utils, watchdog,
};
use reqwest::Client;
use serde_json::{Value, json};
use std::thread;
use std::time::Duration;

pub static TUI_HTTP_CONNECT_FAILS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

pub async fn detect_server_flavor(client: &Client, base_url: &str) -> ServerFlavor {
    let models_url = format!("{}/models", base_url.trim_end_matches('/'));
    let res = match client.get(&models_url).send().await {
        Ok(r) => r,
        Err(_) => return ServerFlavor::Unknown,
    };

    let body = match res.text().await {
        Ok(t) => t.to_lowercase(),
        Err(_) => return ServerFlavor::Unknown,
    };

    if body.contains("kobold") {
        ServerFlavor::KoboldCpp
    } else if body.contains("llama") {
        ServerFlavor::LlamaCpp
    } else {
        ServerFlavor::Unknown
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoAnimation {
    Animated,
    Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    Chat,
    Agentic,
}

impl ExecutionMode {
    pub fn is_chat(self) -> bool {
        matches!(self, Self::Chat)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMode {
    Interactive,
    Eval,
}

impl SessionMode {
    pub fn is_eval(self) -> bool {
        matches!(self, Self::Eval)
    }
}

pub fn print_helix_logo(animation: LogoAnimation) {
    let logo_lines = [
        "██╗  ██╗███████╗██╗     ██╗██╗  ██╗",
        "██║  ██║██╔════╝██║     ██║╚██╗██╔╝",
        "███████║█████╗  ██║     ██║ ╚███╔╝ ",
        "██╔══██║██╔══╝  ██║     ██║ ██╔██╗ ",
        "██║  ██║███████╗███████╗██║██╔╝ ██╗",
        "╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═╝",
    ];

    if animation == LogoAnimation::Animated {
        for line in logo_lines {
            println!("{}", line);
            thread::sleep(Duration::from_millis(20));
        }
    } else {
        for line in logo_lines {
            println!("{}", line);
        }
    }

    println!("Rust-native local AI agent");
}

pub fn format_visible_output(text: &str, mode: ExecutionMode) -> String {
    if mode.is_chat() {
        let cleaned = utils::clean_chat_output(text);
        if cleaned.trim().is_empty() && !text.trim().is_empty() {
            "I could not produce a visible response. Please retry.".to_string()
        } else {
            cleaned
        }
    } else {
        expose_think_blocks(text)
    }
}

pub fn extract_visible_delta_text(delta: &Value, _mode: ExecutionMode) -> Option<(String, bool)> {
    let keys: &[(&str, bool)] = &[
        ("content", false),
        ("reasoning_content", true),
        ("text", false),
        ("response", false),
    ];

    for (key, is_reasoning) in keys {
        if let Some(value) = delta.get(*key).and_then(|v| v.as_str()) {
            return Some((value.to_string(), *is_reasoning));
        }
    }
    None
}

pub fn extract_visible_message_or_choice_text(node: &Value) -> Option<(String, bool)> {
    let keys: &[(&str, bool)] = &[
        ("content", false),
        ("reasoning_content", true),
        ("text", false),
        ("response", false),
    ];

    for (key, is_reasoning) in keys {
        if let Some(value) = node.get(*key).and_then(|v| v.as_str()) {
            return Some((value.to_string(), *is_reasoning));
        }
    }

    None
}

pub fn extract_visible_stream_choice_text(
    choice: &Value,
    mode: ExecutionMode,
) -> Option<(String, bool)> {
    if let Some(delta) = choice.get("delta")
        && let Some(result) = extract_visible_delta_text(delta, mode)
    {
        return Some(result);
    }

    if let Some(result) = extract_visible_message_or_choice_text(choice) {
        return Some(result);
    }

    if let Some(message) = choice.get("message")
        && let Some(result) = extract_visible_message_or_choice_text(message)
    {
        return Some(result);
    }

    None
}

pub fn extract_stream_tool_calls(choice: &Value) -> Option<&Vec<Value>> {
    if let Some(delta_calls) = choice
        .get("delta")
        .and_then(|d| d.get("tool_calls"))
        .and_then(|t| t.as_array())
    {
        return Some(delta_calls);
    }

    if let Some(choice_calls) = choice.get("tool_calls").and_then(|t| t.as_array()) {
        return Some(choice_calls);
    }

    choice
        .get("message")
        .and_then(|m| m.get("tool_calls"))
        .and_then(|t| t.as_array())
}

pub fn should_retry_non_stream_after_stream_error(
    full_content: &str,
    tool_calls_count: usize,
) -> bool {
    full_content.is_empty() && tool_calls_count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationSignal {
    Started,
    NotStarted,
}

pub fn should_replay_final_content(
    generation_signal: GenerationSignal,
    message_content: Option<&str>,
) -> bool {
    generation_signal == GenerationSignal::NotStarted
        && message_content
            .map(|content| !content.is_empty())
            .unwrap_or(false)
}

pub fn should_enable_tool_grammar(mode: ExecutionMode, server_flavor: ServerFlavor) -> bool {
    if mode.is_chat() {
        return false;
    }

    if let Ok(raw) = std::env::var("HELIX_FORCE_TOOL_GRAMMAR") {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => return true,
            "0" | "false" | "no" | "off" => return false,
            _ => {}
        }
    }

    server_flavor == ServerFlavor::KoboldCpp
}

pub fn read_server_stderr_log() -> Option<String> {
    let candidates = [
        "logs/start_server.stderr.log",
        "../logs/start_server.stderr.log",
    ];
    for path in candidates {
        if std::path::Path::new(path).exists()
            && let Ok(content) = std::fs::read_to_string(path)
            && !content.trim().is_empty()
        {
            return Some(content);
        }
    }
    None
}

pub fn latest_oom_excerpt() -> Option<String> {
    let content = read_server_stderr_log()?;
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return None;
    }

    let mut hit_idx: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate().rev() {
        let lower = line.to_lowercase();
        if lower.contains("out of memory")
            || lower.contains("cuda error")
            || lower.contains("failed to allocate")
            || lower.contains("bad allocation")
        {
            hit_idx = Some(idx);
            break;
        }
    }

    let idx = hit_idx?;
    let start = idx.saturating_sub(2);
    let end = std::cmp::min(lines.len(), idx + 3);
    let excerpt = lines[start..end].join("\n");
    if excerpt.trim().is_empty() {
        None
    } else {
        Some(excerpt)
    }
}

pub fn read_gpu_layer_hint() -> String {
    let gpu_layers = std::env::var("GPU_LAYERS").unwrap_or_else(|_| "unset".to_string());

    let fallback_gpu_layers =
        std::env::var("FALLBACK_GPU_LAYERS").unwrap_or_else(|_| "0 (default)".to_string());

    format!(
        "Config values: GPU_LAYERS={}, FALLBACK_GPU_LAYERS={}",
        gpu_layers, fallback_gpu_layers
    )
}

pub fn system_prompt_for_mode(
    exec_mode: &str,
    persona: &str,
    app_config: &config::AppConfig,
) -> String {
    if exec_mode != "agentic" {
        return app_config.chat_system_prompt.clone();
    }

    match persona {
        "coder" => {
            "You are an autonomous code executor. You read and write files using provided tools. You cannot execute terminal commands. State your reasoning in one sentence before each tool call. Do not greet the user. Do not introduce yourself. Be concise."
                .to_string()
        }
        "researcher" => {
            "You are an autonomous read-only system explorer. You read files and gather system stats using provided tools. You cannot modify files or execute commands. State your reasoning in one sentence before each tool call. Do not greet the user. Do not introduce yourself. Be concise."
                .to_string()
        }
        _ => app_config.agentic_system_prompt.clone(),
    }
}

pub fn sync_system_prompt_message(messages: &mut Vec<ChatMessage>, system_prompt: &str) {
    if matches!(messages.first(), Some(msg) if msg.role == "system") {
        messages.remove(0);
    }

    if !system_prompt.is_empty() {
        messages.insert(
            0,
            ChatMessage {
                role: "system".to_string(),
                content: Some(system_prompt.to_string()),
                tool_calls: None,
                tool_call_id: None,
                name: None,
            },
        );
    }
}

pub fn chat_max_tokens() -> usize {
    std::env::var("HELIX_CHAT_MAX_TOKENS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1024)
}

pub async fn send_with_retry(
    client: &Client,
    url: &str,
    request_body: &Value,
    max_attempts: usize,
) -> Result<reqwest::Response, reqwest::Error> {
    let attempts = std::cmp::max(1, max_attempts);
    let retry_delay_ms = std::env::var("HELIX_HTTP_RETRY_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1000);

    let mut attempt = 1;
    loop {
        match client.post(url).json(request_body).send().await {
            Ok(response) => return Ok(response),
            Err(err) => {
                let retryable = is_transient_http_error(&err);
                if attempt < attempts && retryable {
                    tokio::time::sleep(Duration::from_millis(retry_delay_ms)).await;
                    attempt += 1;
                    continue;
                }
                return Err(err);
            }
        }
    }
}

pub fn is_transient_http_error(err: &reqwest::Error) -> bool {
    if err.is_connect() || err.is_timeout() {
        return true;
    }

    let msg = err.to_string().to_lowercase();
    msg.contains("connection reset")
        || msg.contains("connection closed")
        || msg.contains("broken pipe")
        || msg.contains("operation timed out")
        || msg.contains("incomplete message")
}

pub async fn is_model_server_reachable(client: &Client, base_url: &str) -> bool {
    let models_url = format!("{}/models", base_url.trim_end_matches('/'));
    match tokio::time::timeout(Duration::from_secs(2), client.get(&models_url).send()).await {
        Ok(Ok(resp)) => resp.status().is_success(),
        _ => false,
    }
}

pub async fn probe_model_chat_ready(client: &Client, app_config: &config::AppConfig) -> bool {
    let chat_url = format!(
        "{}/chat/completions",
        app_config.base_url.trim_end_matches('/')
    );

    let probe_body = json!({
        "model": app_config.model_name,
        "messages": [{"role": "user", "content": "ping"}],
        "max_tokens": 1,
        "stream": false,
        "temperature": 0.0
    });

    match tokio::time::timeout(
        Duration::from_secs(20),
        client.post(&chat_url).json(&probe_body).send(),
    )
    .await
    {
        Ok(Ok(resp)) => resp.status().is_success(),
        _ => false,
    }
}

pub fn open_log_file(path: &str) -> Option<std::fs::File> {
    if let Some(parent) = std::path::Path::new(path).parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        eprintln!("[Logs] Could not create {}: {err}", parent.display());
    }

    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}

pub async fn maybe_boot_model_server(
    client: &Client,
    app_config: &config::AppConfig,
    watchdog: &mut watchdog::Watchdog,
    _profile: &runtime_profile::RuntimeProfile,
) -> bool {
    if probe_model_chat_ready(client, app_config).await {
        watchdog.on_success();
        return true;
    }

    if !watchdog.can_restart() {
        let (state, msg) = watchdog.on_failure();
        println!("[Watchdog] {} - Status: {:?}", msg, state);
        return false;
    }

    let (state, msg) = watchdog.on_failure();
    println!("[Watchdog] {} - Status: {:?}", msg, state);

    let orchestration =
        crate::runtime::magnitude::default_profile(&app_config.model_name, app_config.context_size);
    if crate::runtime::magnitude::ensure_magnitude_running(&app_config.model_name, &orchestration)
        .await
        .is_err()
    {
        return false;
    }

    let backoff = watchdog.next_backoff();
    if backoff > Duration::from_secs(0) {
        println!("[Watchdog] Recovery backoff: {:?}...", backoff);
        tokio::time::sleep(backoff).await;
    }

    let startup_timeout_s = std::env::var("HELIX_SERVER_STARTUP_TIMEOUT_S")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(180);

    let polls = std::cmp::max(1, startup_timeout_s);
    for _ in 0..polls {
        tokio::time::sleep(Duration::from_secs(1)).await;

        if !is_model_server_reachable(client, &app_config.base_url).await {
            continue;
        }

        if probe_model_chat_ready(client, app_config).await {
            return true;
        }
    }

    false
}

pub async fn send_with_forced_retry(
    client: &Client,
    url: &str,
    request_body: &Value,
    max_attempts: usize,
) -> Result<reqwest::Response, reqwest::Error> {
    let attempts = std::cmp::max(1, max_attempts);
    let retry_delay_ms = std::env::var("HELIX_HTTP_RETRY_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1000);

    let mut attempt = 1;
    loop {
        match client.post(url).json(request_body).send().await {
            Ok(response) => return Ok(response),
            Err(err) => {
                if attempt < attempts {
                    tokio::time::sleep(Duration::from_millis(retry_delay_ms)).await;
                    attempt += 1;
                    continue;
                }
                return Err(err);
            }
        }
    }
}

pub async fn send_with_recovery(
    client: &Client,
    url: &str,
    request_body: &Value,
    app_config: &config::AppConfig,
    watchdog: &mut watchdog::Watchdog,
    profile: &runtime_profile::RuntimeProfile,
) -> Result<reqwest::Response, reqwest::Error> {
    match send_with_retry(client, url, request_body, 3).await {
        Ok(response) => {
            watchdog.on_success();
            Ok(response)
        }
        Err(err) => {
            if is_transient_http_error(&err)
                && maybe_boot_model_server(client, app_config, watchdog, profile).await
            {
                let recovery_attempts = std::env::var("HELIX_RECOVERY_RETRY_ATTEMPTS")
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(45);
                return send_with_forced_retry(client, url, request_body, recovery_attempts).await;
            }
            Err(err)
        }
    }
}
