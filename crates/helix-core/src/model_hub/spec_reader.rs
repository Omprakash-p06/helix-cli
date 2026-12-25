//! Reads Hugging Face orchestration metadata *before* any weight download.

use crate::network::CheckedRequest;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ChatMessage;

/// Canonical Hugging Face host; overridable for offline tests.
pub const HF_BASE_URL: &str = "https://huggingface.co";

/// Tool-call wire format advertised by a model's chat template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCallFormat {
    OpenAiJson,
    HermesXml,
    QwenXml,
    LlamaJson,
    None,
}

/// Everything Helix needs to orchestrate a model without downloading weights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrchestrationProfile {
    pub repo_id: String,
    pub max_context: usize,
    pub is_moe: bool,
    pub tool_format: ToolCallFormat,
    pub temperature: f32,
    pub top_p: f32,
}

/// Fetch `config.json`, `tokenizer_config.json`, and `generation_config.json`.
pub async fn fetch_orchestration_spec(
    repo_id: &str,
    hf_token: Option<&str>,
) -> anyhow::Result<OrchestrationProfile> {
    let base_url = std::env::var("HELIX_HF_BASE_URL").unwrap_or_else(|_| HF_BASE_URL.to_string());
    let client = reqwest::Client::builder()
        .user_agent("HelixAgent/2.0")
        .timeout(Duration::from_secs(20))
        .build()?;
    fetch_orchestration_spec_at(&base_url, &client, repo_id, hf_token).await
}

/// Fetch orchestration metadata from an explicit base URL.
pub async fn fetch_orchestration_spec_at(
    base_url: &str,
    client: &reqwest::Client,
    repo_id: &str,
    hf_token: Option<&str>,
) -> anyhow::Result<OrchestrationProfile> {
    let get_json = |file: &str| {
        let url = format!("{}/{}", base_url.trim_end_matches('/'), file);
        let token = hf_token.map(str::to_string);
        let client = client.clone();
        async move {
            let mut request = client.get(url);
            if let Some(token) = token.as_deref() {
                request = request.bearer_auth(token);
            }
            let response = request.send_checked().await?.error_for_status()?;
            Ok::<Value, anyhow::Error>(response.json().await?)
        }
    };

    let config = get_json(&format!("{repo_id}/resolve/main/config.json")).await?;
    let tokenizer_config =
        get_json(&format!("{repo_id}/resolve/main/tokenizer_config.json")).await?;
    let generation_config = get_json(&format!("{repo_id}/resolve/main/generation_config.json"))
        .await
        .unwrap_or_default();

    Ok(parse_orchestration_profile(
        repo_id,
        &config,
        &tokenizer_config,
        &generation_config,
    ))
}

/// Build a profile from already-fetched JSON documents.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Sampling parameters are small decimal values that fit f32"
)]
pub fn parse_orchestration_profile(
    repo_id: &str,
    config: &Value,
    tokenizer_config: &Value,
    generation_config: &Value,
) -> OrchestrationProfile {
    let template = extract_chat_template(tokenizer_config);

    OrchestrationProfile {
        repo_id: repo_id.to_string(),
        max_context: extract_max_context(config),
        is_moe: config.get("num_local_experts").is_some()
            || config.get("n_routed_experts").is_some()
            || config.get("num_experts").is_some()
            || config
                .get("text_config")
                .is_some_and(|text| text.get("num_experts").is_some()),
        tool_format: detect_tool_format(&template),
        temperature: generation_config["temperature"].as_f64().unwrap_or(0.6) as f32,
        top_p: generation_config["top_p"].as_f64().unwrap_or(0.95) as f32,
    }
}

/// Detect the tool-call format from a chat template body.
pub fn detect_tool_format(template: &str) -> ToolCallFormat {
    let lowered = template.to_lowercase();
    if template.contains("<tool_call>") {
        if lowered.contains("qwen") || lowered.contains("✿func") {
            return ToolCallFormat::QwenXml;
        }
        return ToolCallFormat::HermesXml;
    }
    if lowered.contains("llama") && lowered.contains("\"name\"") && template.contains("tools") {
        return ToolCallFormat::LlamaJson;
    }
    if template.contains("tools") && template.contains("function") {
        return ToolCallFormat::OpenAiJson;
    }
    ToolCallFormat::None
}

/// Render a HF Jinja chat template. Complex upstream macros may still require
/// the model's native template; this is used for the common ChatML shape.
pub fn render_chat_prompt(template: &str, messages: &[ChatMessage]) -> anyhow::Result<String> {
    let mut env = minijinja::Environment::new();
    env.add_template("chat", template)?;
    let compiled = env.get_template("chat")?;
    let messages: Vec<minijinja::Value> = messages
        .iter()
        .map(|message| {
            minijinja::context! {
                role => message.role.clone(),
                content => message.content.clone().unwrap_or_default(),
                name => message.name.clone(),
            }
        })
        .collect();
    let rendered = compiled.render(minijinja::context! {
        messages => messages,
        add_generation_prompt => true,
        bos_token => "",
        eos_token => "",
    })?;
    Ok(rendered)
}

fn extract_chat_template(tokenizer_config: &Value) -> String {
    match tokenizer_config.get("chat_template") {
        Some(Value::String(template)) => template.clone(),
        Some(Value::Array(templates)) => templates
            .iter()
            .filter_map(|entry| entry.get("template").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn extract_max_context(config: &Value) -> usize {
    let candidates = [
        config.get("max_position_embeddings"),
        config
            .get("text_config")
            .and_then(|text| text.get("max_position_embeddings")),
        config.get("max_seq_len"),
        config.get("n_positions"),
    ];
    for candidate in candidates {
        if let Some(value) = candidate.and_then(Value::as_u64)
            && value > 0
        {
            return usize::try_from(value).unwrap_or(8192);
        }
    }
    8192
}
