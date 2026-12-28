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
use super::oktin::Oktin;
use super::sidecar::{
    MAGNITUDE_BIN, detect_existing_endpoint, discover_sidecar_model, find_runtime_binary,
    resolve_runtime_binary,
};
use crate::model_hub::offload::{
    BackendPreference, MagnitudeAvailability, ModelSpec, OffloadConfig, compute_offload_plan,
};
use crate::model_hub::profiler::{HardwareProfile, detect_storage_class};
use crate::model_hub::spec_reader::{OrchestrationProfile, ToolCallFormat};

/// Select the preferred runtime backend (`Magnitude` for 3-tier SSD streaming when installed,
/// otherwise `LlamaCpp` fallback with `-cmoe -lm dio`).
pub fn select_tier_backend(
    hw: &HardwareProfile,
    model: &ModelSpec,
    cfg: &OffloadConfig,
) -> BackendPreference {
    let availability = if find_runtime_binary(MAGNITUDE_BIN).is_some() {
        MagnitudeAvailability::Installed
    } else {
        MagnitudeAvailability::NotInstalled
    };
    compute_offload_plan(hw, model, cfg, detect_storage_class(), availability).active_backend
}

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
        super::sidecar::first_ready(&[&self.endpoint])
            .await
            .is_some()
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
            if let Some(child) = self.child.as_mut()
                && let Some(status) = child.try_wait()?
            {
                anyhow::bail!("Magnitude exited: {status}")
            }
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
        let is_json = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.contains("application/json"));
        let mut batch = Vec::new();
        if is_json {
            parse_chat_payload(&response.text().await?, &mut batch);
            for ev in batch.drain(..) {
                if !emit(ev).await {
                    return Ok(());
                }
            }
            emit(ChatStreamEvent::Done).await;
            return Ok(());
        }
        let mut stream = response.bytes_stream().eventsource();
        loop {
            let event = tokio::select! {
                _=cancel.cancelled()=>break,
                event=stream.next()=>event.transpose()?,
            };
            let Some(event) = event else { break };
            if event.data.trim() == "[DONE]" {
                break;
            }
            parse_chat_payload(&event.data, &mut batch);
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

/// Parse an OpenAI-compatible SSE chunk (`choices[0].delta`) or non-streaming completion
/// (`choices[0].message`), routing `reasoning_content` / `reasoning` to [`ChatStreamEvent::Reasoning`].
pub fn parse_chat_payload(data: &str, events: &mut Vec<ChatStreamEvent>) {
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

    if let Some(obj) = choice.get("delta").or_else(|| choice.get("message")) {
        if let Some(reasoning) = obj
            .get("reasoning_content")
            .or_else(|| obj.get("reasoning"))
            .and_then(Value::as_str)
            && !reasoning.is_empty()
        {
            events.push(ChatStreamEvent::Reasoning(reasoning.to_string()));
        }
        if let Some(content) = obj.get("content").and_then(Value::as_str)
            && !content.is_empty()
        {
            events.push(ChatStreamEvent::Content(content.to_string()));
        }
        if let Some(tool_calls) = obj.get("tool_calls").and_then(Value::as_array) {
            for tool_call in tool_calls {
                events.push(ChatStreamEvent::ToolCall(tool_call.clone()));
            }
        }
    }
}

/// Fallback `llama-server`: the env-configured model, or the first GGUF
/// previously downloaded into the sidecar models directory.
fn llama_fallback() -> Option<LlamaServer> {
    LlamaServer::from_env().or_else(|| discover_sidecar_model().map(LlamaServer::with_model_path))
}

impl Drop for MagnitudeRuntime {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Own managed processes for as long as callers use their endpoint.
#[derive(Debug)]
pub enum RuntimeLease {
    External(String),
    Oktin(Oktin),
    Magnitude(MagnitudeRuntime),
    Llama(LlamaServer),
}

impl RuntimeLease {
    pub fn endpoint(&self) -> &str {
        match self {
            Self::External(url) => url,
            Self::Oktin(runtime) => runtime.endpoint(),
            Self::Magnitude(runtime) => runtime.endpoint(),
            Self::Llama(runtime) => runtime.endpoint(),
        }
    }

    pub async fn configured_oktin() -> Option<Self> {
        let model = std::env::var("HELIX_OKTIN_MODEL").ok()?;
        if let Some(url) = super::oktin::existing().await {
            return Some(Self::External(url));
        }
        match Oktin::start(&model).await {
            Ok(runtime) => Some(Self::Oktin(runtime)),
            Err(error) => {
                eprintln!("Oktin unavailable: {error}");
                None
            }
        }
    }
}

pub async fn ensure_magnitude_running(
    model: &str,
    profile: &OrchestrationProfile,
) -> Result<RuntimeLease> {
    anyhow::ensure!(!crate::network::offline(), "Offline tool-only mode");
    if let Some(runtime) = RuntimeLease::configured_oktin().await {
        return Ok(runtime);
    }
    if let Some(endpoint) = detect_existing_endpoint().await {
        return Ok(RuntimeLease::External(endpoint));
    }
    let mut runtime = MagnitudeRuntime::new();
    match runtime.ensure_running(model).await {
        Ok(()) => {
            if profile.tool_format != ToolCallFormat::None
                && super::probe::verify_tool_calling(runtime.endpoint(), model)
                    .await
                    .is_ok_and(|report| report.tool_calling == super::probe::ToolCalling::Degraded)
                && let Some(mut fallback) = llama_fallback()
                && fallback.ensure_running().await.is_ok()
            {
                return Ok(RuntimeLease::Llama(fallback));
            }
            Ok(RuntimeLease::Magnitude(runtime))
        }
        Err(error) => {
            runtime.stop();
            let Some(mut fallback) = llama_fallback() else {
                return Err(error);
            };
            fallback
                .ensure_running()
                .await
                .with_context(|| format!("No runtime for {}", profile.repo_id))?;
            Ok(RuntimeLease::Llama(fallback))
        }
    }
}
