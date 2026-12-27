//! Live loopback `/v1/models` auto-discovery across local inference servers.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::network::CheckedRequest;

/// Well-known local OpenAI-compatible inference server endpoints.
pub const LOCAL_SERVER_ENDPOINTS: &[(&str, &str)] = &[
    ("helix-daemon", "http://127.0.0.1:10101"),
    ("Magnitude", "http://127.0.0.1:10100"),
    ("llama-server", "http://127.0.0.1:8080"),
    ("Ollama", "http://127.0.0.1:11434"),
    ("LM Studio", "http://127.0.0.1:1234"),
];

const LOOPBACK_PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// One model currently served by a live local inference daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalServerModel {
    pub server_name: String,
    pub endpoint: String,
    pub model_id: String,
}

/// Probe a single OpenAI-compatible `/v1/models` endpoint (1.5s loopback timeout).
pub async fn probe_endpoint_models(server_name: &str, endpoint: &str) -> Vec<LocalServerModel> {
    if crate::network::offline() {
        return Vec::new();
    }
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(LOOPBACK_PROBE_TIMEOUT)
        .build()
    else {
        return Vec::new();
    };
    let base = endpoint.trim_end_matches('/');
    let Ok(resp) = client.get(format!("{base}/v1/models")).send_checked().await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = resp.json::<Value>().await else {
        return Vec::new();
    };
    parse_v1_models_response(server_name, base, &body)
}

/// Parse an OpenAI-compatible `GET /v1/models` JSON payload into `LocalServerModel` rows.
pub fn parse_v1_models_response(
    server_name: &str,
    endpoint: &str,
    body: &Value,
) -> Vec<LocalServerModel> {
    let mut seen = std::collections::HashSet::new();
    body.get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item.get("id").and_then(Value::as_str)?.trim();
            if id.is_empty() || !seen.insert(id.to_string()) {
                return None;
            }
            Some(LocalServerModel {
                server_name: server_name.to_string(),
                endpoint: endpoint.to_string(),
                model_id: id.to_string(),
            })
        })
        .collect()
}

/// Concurrently query `/v1/models` across an explicit list of `(server_name, endpoint)` pairs.
pub async fn discover_models_from_endpoints(endpoints: &[(&str, &str)]) -> Vec<LocalServerModel> {
    if crate::network::offline() {
        return Vec::new();
    }
    let mut handles = Vec::with_capacity(endpoints.len());
    for &(name, url) in endpoints {
        let n = name.to_string();
        let u = url.to_string();
        handles.push(tokio::spawn(
            async move { probe_endpoint_models(&n, &u).await },
        ));
    }
    let mut out = Vec::new();
    for h in handles {
        if let Ok(mut items) = h.await {
            out.append(&mut items);
        }
    }
    out
}

/// Concurrently discover live models across helix-daemon, Magnitude, llama-server, Ollama, and LM Studio.
pub async fn discover_local_models() -> Vec<LocalServerModel> {
    discover_local_models_excluding(None).await
}

/// Discover live local models while skipping `exclude_endpoint` (prevents `helix daemon` self-discovery).
pub async fn discover_local_models_excluding(
    exclude_endpoint: Option<&str>,
) -> Vec<LocalServerModel> {
    let excluded = exclude_endpoint.map(|e| e.trim().trim_end_matches('/'));
    let mut endpoints: Vec<(&str, String)> = LOCAL_SERVER_ENDPOINTS
        .iter()
        .filter(|(_, url)| excluded != Some(url.trim_end_matches('/')))
        .map(|&(name, url)| (name, url.to_string()))
        .collect();
    if let Ok(custom) = std::env::var("HELIX_RUNTIME_URL") {
        let trimmed = custom.trim().trim_end_matches('/').to_string();
        if !trimmed.is_empty()
            && excluded != Some(trimmed.as_str())
            && !endpoints.iter().any(|(_, u)| u == &trimmed)
        {
            endpoints.insert(0, ("Custom", trimmed));
        }
    }
    let refs: Vec<(&str, &str)> = endpoints.iter().map(|(n, u)| (*n, u.as_str())).collect();
    discover_models_from_endpoints(&refs).await
}
