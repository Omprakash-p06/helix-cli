use super::{AppConfig, BackendCapabilities};
use crate::network::CheckedRequest;
use reqwest::Client as HttpClient;
use std::time::Duration;
/// Probe the llama-server backend to populate BackendCapabilities.
/// - Queries `/v1/models` to detect if server is running and get model ID
/// - Sets `function_calling: true` if the response model id contains "gemma" or "functionary"
///   OR if `/props` endpoint returns `has_jinja: true`
/// - Sets `context_window` from `app_config.context_size` (already loaded from Python config)
/// - Sets `streaming: true` always (llama-server always supports streaming)
/// - Sets `grammar_sampling: true` always (llama.cpp always supports GBNF grammar)
/// - Returns the updated `BackendCapabilities` — caller assigns to `config.backend_capabilities`
pub async fn probe_backend_capabilities(
    app_config: &AppConfig,
    client: &HttpClient,
) -> BackendCapabilities {
    let raw_base = app_config.base_url.trim_end_matches('/');
    let root_base = if let Some(stripped) = raw_base.strip_suffix("/v1") {
        stripped
    } else {
        raw_base
    };
    let models_url = format!("{}/v1/models", root_base);
    let props_url = format!("{}/props", root_base);

    let mut caps = BackendCapabilities {
        function_calling: false,
        streaming: true,        // llama-server always supports streaming
        grammar_sampling: true, // llama.cpp always supports GBNF
        context_window: u32::try_from(app_config.context_size).unwrap_or(u32::MAX),
        model_id: String::new(),
    };

    let body = match client
        .get(&models_url)
        .timeout(Duration::from_secs(5))
        .send_checked()
        .await
    {
        Ok(r) => match r.text().await {
            Ok(t) => t,
            Err(_) => return caps,
        },
        Err(_) => return caps,
    };

    // Parse model_id from /v1/models response
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body)
        && let Some(id) = json["data"][0]["id"].as_str()
    {
        caps.model_id = id.to_string();
        let id_lower = id.to_lowercase();
        // Enable function_calling for models known to support tool calls natively
        if id_lower.contains("gemma")
            || id_lower.contains("functionary")
            || id_lower.contains("hermes")
        {
            caps.function_calling = true;
        }
    }

    // Check /props for has_jinja and context window size
    if let Ok(r) = client
        .get(&props_url)
        .timeout(Duration::from_secs(3))
        .send_checked()
        .await
        && let Ok(t) = r.text().await
        && let Ok(props) = serde_json::from_str::<serde_json::Value>(&t)
    {
        if props["has_jinja"].as_bool().unwrap_or(false) {
            caps.function_calling = true;
        }
        if let Some(ctx) = props["default_generation_settings"]["n_ctx"]
            .as_u64()
            .filter(|&c| c > 0)
        {
            caps.context_window = u32::try_from(ctx).unwrap_or(u32::MAX);
        }
    }

    caps
}
