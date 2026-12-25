//! Lifecycle management for `magnitude serve` on `127.0.0.1:10100`.

use crate::network::CheckedRequest;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};
use eventsource_stream::Eventsource;
use futures_util::stream::StreamExt;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::llamacpp::LlamaServer;
use super::probe::{ToolCalling, verify_tool_calling};
use super::sidecar::{
    MAGNITUDE_BIN, detect_existing_endpoint, discover_sidecar_model, resolve_runtime_binary,
};
use crate::model_hub::spec_reader::{OrchestrationProfile, ToolCallFormat};

/// Default headless runtime endpoint.
pub const MAGNITUDE_ENDPOINT: &str = "http://127.0.0.1:10100";
/// Endpoint override for tests and remote workstations.
pub const RUNTIME_URL_ENV: &str = "HELIX_RUNTIME_URL";
/// Readiness deadline when spawning a new runtime process.
pub const STARTUP_TIMEOUT_ENV: &str = "HELIX_MAGNITUDE_STARTUP_TIMEOUT_S";

/// One parsed event from a streamed chat completion.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatStreamEvent {
    Content(String),
    Reasoning(String),
    ToolCall(Value),
    Done,
}

/// Build a minimal spec when the HF profile is unavailable.
pub fn default_profile(model: &str, context_size: usize) -> OrchestrationProfile {
    OrchestrationProfile {
        repo_id: model.to_string(),
        max_context: context_size,
        is_moe: false,
        tool_format: ToolCallFormat::None,
        temperature: 0.6,
        top_p: 0.95,
    }
}

/// Handle to a Magnitude process (managed or externally started).
#[derive(Debug)]
pub struct MagnitudeRuntime {
    endpoint: String,
    client: reqwest::Client,
    child: Option<Child>,
}

impl MagnitudeRuntime {
    /// Create a handle for the configured (or default) endpoint.
    pub fn new() -> Self {
        let endpoint =
            std::env::var(RUNTIME_URL_ENV).unwrap_or_else(|_| MAGNITUDE_ENDPOINT.to_string());
        Self::with_endpoint(endpoint)
    }

    /// Create a handle for an explicit endpoint.
    pub fn with_endpoint(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into().trim_end_matches('/').to_string(),
            client: reqwest::Client::new(),
            child: None,
        }
    }

    /// Configured endpoint.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// True when `/v1/models` answers successfully.
    pub async fn is_healthy(&self) -> bool {
        health_check(&self.client, &self.endpoint).await
    }

    /// Spawn `magnitude serve --model <model>` when nothing is listening.
    pub async fn ensure_running(&mut self, model: &str) -> Result<()> {
        anyhow::ensure!(!crate::network::offline(), "Offline tool-only mode");
        if self.is_healthy().await {
            return Ok(());
        }

        let child = Command::new(resolve_runtime_binary(MAGNITUDE_BIN))
            .args(["serve", "--model", model])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("failed to spawn `magnitude serve`; is Magnitude installed?")?;
        self.child = Some(child);

        let timeout_s = std::env::var(STARTUP_TIMEOUT_ENV)
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(180);
        for _ in 0..timeout_s.max(1) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if self.is_healthy().await {
                return Ok(());
            }
        }

        anyhow::bail!(
            "Magnitude did not become healthy at {} within {timeout_s}s",
            self.endpoint
        )
    }

    /// Stop a runtime process this handle spawned.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if let Err(err) = child.kill() {
                eprintln!("[Runtime] Failed to stop Magnitude: {err}");
                return;
            }
            if let Err(err) = child.wait() {
                eprintln!("[Runtime] Failed to reap Magnitude: {err}");
            }
        }
    }

    /// Stream a chat completion, yielding content, reasoning, and tool deltas.
    pub async fn stream_chat(
        &self,
        request: &Value,
        cancel: CancellationToken,
    ) -> Result<Vec<ChatStreamEvent>> {
        let mut events = Vec::new();
        self.stream_into(request, cancel, |event| {
            events.push(event);
            std::future::ready(true)
        })
        .await?;
        Ok(events)
    }

    /// Deliver SSE events as they arrive, applying backpressure from the consumer.
    pub async fn stream_into<F, Fut>(
        &self,
        request: &Value,
        cancel: CancellationToken,
        mut emit: F,
    ) -> Result<()>
    where
        F: FnMut(ChatStreamEvent) -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        let url = format!("{}/v1/chat/completions", self.endpoint);
        let response = tokio::select! {
            _=cancel.cancelled()=>{emit(ChatStreamEvent::Done).await;return Ok(())},
            r=self.client.post(url).json(request).send_checked()=>r?.error_for_status()?,
        };
        let mut stream = response.bytes_stream().eventsource();
        let mut batch = Vec::new();
        loop {
            let event = tokio::select! {
                _=cancel.cancelled()=>break,
                event=stream.next()=>event.transpose()?,
            };
            let Some(event) = event else { break };
            if event.data.trim() == "[DONE]" {
                break;
            }
            parse_stream_event(&event.data, &mut batch);
            for event in batch.drain(..) {
                if !emit(event).await {
                    return Ok(());
                }
            }
        }
        emit(ChatStreamEvent::Done).await;
        Ok(())
    }
}

impl Default for MagnitudeRuntime {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_stream_event(data: &str, events: &mut Vec<ChatStreamEvent>) {
    let Ok(payload) = serde_json::from_str::<Value>(data) else {
        return;
    };
    let Some(choice) = payload
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
    else {
        return;
    };

    if let Some(delta) = choice.get("delta") {
        if let Some(content) = delta.get("content").and_then(Value::as_str)
            && !content.is_empty()
        {
            events.push(ChatStreamEvent::Content(content.to_string()));
        }
        if let Some(reasoning) = delta.get("reasoning_content").and_then(Value::as_str)
            && !reasoning.is_empty()
        {
            events.push(ChatStreamEvent::Reasoning(reasoning.to_string()));
        }
        if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for tool_call in tool_calls {
                events.push(ChatStreamEvent::ToolCall(tool_call.clone()));
            }
        }
    }
}

async fn health_check(client: &reqwest::Client, endpoint: &str) -> bool {
    let url = format!("{endpoint}/v1/models");
    match tokio::time::timeout(Duration::from_secs(2), client.get(url).send_checked()).await {
        Ok(Ok(response)) => response.status().is_success(),
        _ => false,
    }
}

/// Fallback `llama-server`: the env-configured model, or the first GGUF
/// previously downloaded into the sidecar models directory.
fn llama_fallback() -> Option<LlamaServer> {
    LlamaServer::from_env().or_else(|| discover_sidecar_model().map(LlamaServer::with_model_path))
}

/// Ensure a runtime is reachable for `model`, spawning Magnitude or falling
/// back to a managed `llama-server` when the model needs it.
pub async fn ensure_magnitude_running(
    model: &str,
    profile: &OrchestrationProfile,
) -> Result<String> {
    anyhow::ensure!(!crate::network::offline(), "Offline tool-only mode");
    // Reuse anything already serving locally (Magnitude, Ollama, LM Studio,
    // or a hand-started llama-server) instead of spawning a second runtime.
    if let Some(endpoint) = detect_existing_endpoint().await {
        return Ok(endpoint);
    }

    let mut runtime = MagnitudeRuntime::new();
    if runtime.is_healthy().await {
        return Ok(runtime.endpoint().to_string());
    }

    match runtime.ensure_running(model).await {
        Ok(()) => {
            let endpoint = runtime.endpoint().to_string();
            runtime.stop();
            match verify_tool_calling(&endpoint, model).await {
                Ok(report) if report.tool_calling == ToolCalling::Degraded => {
                    eprintln!(
                        "[Runtime] Tool-calling probe degraded for {model}: {}",
                        report.detail.unwrap_or_default()
                    );
                    if let Some(fallback) = llama_fallback() {
                        let mut fallback = fallback;
                        if fallback.ensure_running().await.is_ok() {
                            return Ok(fallback.endpoint().to_string());
                        }
                    }
                }
                Ok(_) => {}
                Err(err) => eprintln!("[Runtime] Probe failed: {err}"),
            }
            let _ = profile;
            Ok(endpoint)
        }
        Err(err) => {
            if let Some(mut fallback) = llama_fallback() {
                fallback
                    .ensure_running()
                    .await
                    .context("Magnitude failed and llama-server fallback did not start")?;
                return Ok(fallback.endpoint().to_string());
            }
            Err(err)
        }
    }
}
