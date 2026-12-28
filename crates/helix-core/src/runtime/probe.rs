//! Live `tok/s` measurement and one-shot synthetic tool-call validation.

use crate::network::CheckedRequest;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model_hub::catalog::ModelCatalog;

/// Probe timeout: the whole validation must finish in ten seconds.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Outcome of the synthetic tool-call check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCalling {
    Verified,
    Degraded,
}

/// Result of a runtime probe, persisted in `LOCAL_PROBES`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeReport {
    pub model: String,
    pub endpoint: String,
    pub tok_per_sec: f32,
    pub tool_calling: ToolCalling,
    pub elapsed_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub detail: Option<String>,
    pub measured_at: String,
}

impl ProbeReport {
    /// Store this report in the local catalog.
    pub fn persist(&self, catalog: &ModelCatalog) -> anyhow::Result<()> {
        let value = serde_json::to_value(self)?;
        catalog.store_probe(&self.model, &value)
    }
}

/// The synthetic tool every probed model must be able to call.
pub fn synthetic_tool_schema() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "get_disk_usage",
            "description": "Return the free disk space for a path, in gigabytes.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Filesystem path to inspect" }
                },
                "required": ["path"]
            }
        }
    })
}

/// Send one synthetic tool-call turn and validate the returned JSON arguments.
pub async fn verify_tool_calling(endpoint: &str, model: &str) -> anyhow::Result<ProbeReport> {
    let client = reqwest::Client::builder().timeout(PROBE_TIMEOUT).build()?;
    let url = format!("{}/v1/chat/completions", endpoint.trim_end_matches('/'));

    let request = json!({
        "model": model,
        "messages": [{
            "role": "user",
            "content": "How much disk space is free at /? Use the get_disk_usage tool."
        }],
        "tools": [synthetic_tool_schema()],
        "tool_choice": "auto",
        "temperature": 0.0,
        "max_tokens": 128,
        "stream": false
    });

    let started = Instant::now();
    let response = client.post(&url).json(&request).send_checked().await?;
    let elapsed = started.elapsed();
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();

    let prompt_tokens = body["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let completion_tokens = body["usage"]["completion_tokens"].as_u64().unwrap_or(0);
    let tok_per_sec = tokens_per_sec(completion_tokens, elapsed);

    let (tool_calling, detail) = if !status.is_success() {
        (
            ToolCalling::Degraded,
            Some(format!("runtime returned HTTP {status}")),
        )
    } else {
        validate_tool_call(&body)
    };

    Ok(ProbeReport {
        model: model.to_string(),
        endpoint: endpoint.trim_end_matches('/').to_string(),
        tok_per_sec,
        tool_calling,
        elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        prompt_tokens,
        completion_tokens,
        detail,
        measured_at: chrono::Utc::now().to_rfc3339(),
    })
}

fn validate_tool_call(body: &Value) -> (ToolCalling, Option<String>) {
    let Some(message) = body
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
    else {
        return (
            ToolCalling::Degraded,
            Some("response contained no assistant message".to_string()),
        );
    };

    let Some(tool_call) = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .and_then(|calls| calls.first())
    else {
        return (
            ToolCalling::Degraded,
            Some("model produced no tool call".to_string()),
        );
    };

    let function = tool_call.get("function").unwrap_or(&Value::Null);
    let name = function.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "get_disk_usage" {
        return (
            ToolCalling::Degraded,
            Some(format!("unexpected tool name '{name}'")),
        );
    }

    let raw_arguments = function
        .get("arguments")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match serde_json::from_str::<Value>(raw_arguments) {
        Ok(arguments) if arguments.is_object() => (ToolCalling::Verified, None),
        Ok(_) => (
            ToolCalling::Degraded,
            Some("tool arguments were not a JSON object".to_string()),
        ),
        Err(err) => (
            ToolCalling::Degraded,
            Some(format!("malformed tool arguments: {err}")),
        ),
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Token throughput only needs a few significant digits"
)]
fn tokens_per_sec(completion_tokens: u64, elapsed: Duration) -> f32 {
    let seconds = elapsed.as_secs_f32();
    if seconds <= 0.0 {
        return 0.0;
    }
    completion_tokens as f32 / seconds
}
