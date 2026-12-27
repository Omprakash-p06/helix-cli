//! Minimal HTTP/1.1 + SSE proxy server for `helix daemon`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use crate::model_hub::local_discovery::discover_local_models_excluding;
use crate::network::CheckedRequest;

use super::eval_gateway::{
    GatewayRejection, TransactionRecord, append_transaction, extract_usage_tokens,
};
use super::{DaemonMode, DaemonState};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

struct HttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

pub(super) async fn accept_loop(
    listener: TcpListener,
    state: Arc<DaemonState>,
    mut shutdown_rx: oneshot::Receiver<()>,
) -> Result<()> {
    loop {
        tokio::select! {
            _ = &mut shutdown_rx => break,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue; };
                let shared = Arc::clone(&state);
                tokio::spawn(async move {
                    handle_connection(stream, shared).await;
                });
            }
        }
    }
    Ok(())
}

async fn handle_connection(mut stream: TcpStream, state: Arc<DaemonState>) {
    let Some(req) = read_http_request(&mut stream).await else {
        return;
    };
    let path_only = req.path.split('?').next().unwrap_or(&req.path);
    match (req.method.as_str(), path_only) {
        ("GET", "/health") => handle_health(&mut stream, &state).await,
        ("GET", "/v1/models") => handle_models(&mut stream, &state).await,
        ("POST", "/admin/keys") => handle_admin_keys(&mut stream, &state, &req).await,
        ("POST", "/v1/chat/completions") => {
            handle_chat_completions(&mut stream, &state, &req).await
        }
        _ => {
            write_json(
                &mut stream,
                404,
                "Not Found",
                &json!({ "error": format!("unknown route {} {}", req.method, path_only) }),
            )
            .await;
        }
    }
}

async fn handle_health(stream: &mut TcpStream, state: &DaemonState) {
    let payload = {
        let rt = state.runtime_lock.lock().await;
        json!({
            "status": "ok",
            "mode": state.config.mode.as_str(),
            "endpoint": state.self_endpoint,
            "upstream": state.config.upstream,
            "backend": rt.backend,
            "model": rt.model,
            "vram_lock_held": rt.vram_lock_held,
            "uptime_secs": state.started_at.elapsed().as_secs(),
        })
    };
    write_json(stream, 200, "OK", &payload).await;
}

async fn handle_models(stream: &mut TcpStream, state: &DaemonState) {
    let active_model = state.runtime_lock.lock().await.model.clone();
    let discovered = discover_local_models_excluding(Some(&state.self_endpoint)).await;
    let mut data = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(model) = active_model
        && seen.insert(model.as_str().to_owned())
    {
        data.push(json!({ "id": model, "object": "model", "owned_by": "helix-daemon" }));
    }
    for item in discovered {
        if seen.insert(item.model_id.as_str().to_owned()) {
            data.push(json!({
                "id": item.model_id,
                "object": "model",
                "owned_by": item.server_name,
                "endpoint": item.endpoint,
            }));
        }
    }
    write_json(
        stream,
        200,
        "OK",
        &json!({ "object": "list", "data": data }),
    )
    .await;
}

async fn handle_admin_keys(stream: &mut TcpStream, state: &DaemonState, req: &HttpRequest) {
    let provided = extract_bearer(&req.headers)
        .or_else(|| req.headers.get("x-helix-admin-token").map(String::as_str));
    let body: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
    let minted = {
        let mut gw = state.gateway.lock().await;
        if !gw.verify_admin(provided) {
            drop(gw);
            write_json(
                stream,
                401,
                "Unauthorized",
                &json!({ "error": "invalid admin token" }),
            )
            .await;
            return;
        }
        gw.mint_key(
            body.get("label").and_then(Value::as_str).map(String::from),
            body.get("max_tokens").and_then(Value::as_u64),
            body.get("max_usd").and_then(Value::as_f64),
        )
    };
    write_json(stream, 201, "Created", &json!(minted)).await;
}

async fn handle_chat_completions(stream: &mut TcpStream, state: &DaemonState, req: &HttpRequest) {
    let started = Instant::now();
    let bearer = extract_bearer(&req.headers).map(String::from);
    let (trial_key_id, upstream_auth, log_path) = if state.config.mode == DaemonMode::EvalGateway {
        let gw = state.gateway.lock().await;
        match gw.authorize(bearer.as_deref()) {
            Ok(id) => (
                Some(id),
                gw.upstream_api_key.clone(),
                gw.transactions_log.clone(),
            ),
            Err(GatewayRejection::Unauthorized(msg)) => {
                drop(gw);
                write_json(stream, 401, "Unauthorized", &json!({ "error": msg })).await;
                return;
            }
            Err(GatewayRejection::BudgetExceeded(msg)) => {
                drop(gw);
                write_json(stream, 429, "Too Many Requests", &json!({ "error": msg })).await;
                return;
            }
        }
    } else {
        (None, state.config.upstream_api_key.clone(), None)
    };

    let Some(upstream_base) = resolve_upstream(state).await else {
        write_json(
            stream,
            503,
            "Service Unavailable",
            &json!({ "error": "no upstream inference runtime available" }),
        )
        .await;
        return;
    };

    let target_url = format!(
        "{}/v1/chat/completions",
        upstream_base.trim_end_matches('/').trim_end_matches("/v1")
    );
    let req_json = serde_json::from_slice::<Value>(&req.body).unwrap_or_else(|_| json!({}));
    let mut builder = state
        .client
        .post(&target_url)
        .header("content-type", "application/json")
        .body(req.body.to_vec());
    if let Some(key) = upstream_auth.as_deref().filter(|k| !k.is_empty()) {
        builder = builder.bearer_auth(key);
    }
    let resp = match builder.send_checked().await {
        Ok(r) => r,
        Err(err) => {
            let tag = if err
                .downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout)
            {
                "timeout"
            } else {
                "upstream_error"
            };
            let rec = TransactionRecord {
                timestamp: chrono::Utc::now().to_rfc3339(),
                trial_key_id,
                http_status: 502,
                latency_ms: millis_u64(started),
                transport_error: Some(format!("{tag}: {err}")),
                request: req_json,
                response: json!({ "error": err.to_string() }),
                prompt_tokens: 0,
                completion_tokens: 0,
                total_tokens: 0,
            };
            append_transaction(log_path.as_ref(), &rec).await;
            write_json(
                stream,
                502,
                "Bad Gateway",
                &json!({ "error": err.to_string() }),
            )
            .await;
            return;
        }
    };

    let status = resp.status();
    let status_u16 = status.as_u16();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_string();
    let is_sse = content_type.contains("text/event-stream");

    if is_sse {
        let head = format!(
            "HTTP/1.1 {status_u16} {}\r\nContent-Type: {content_type}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
            status.canonical_reason().unwrap_or("OK")
        );
        if stream.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        let mut raw_stream = Vec::new();
        let mut byte_stream = resp.bytes_stream();
        while let Some(chunk) = byte_stream.next().await {
            let Ok(bytes) = chunk else {
                break;
            };
            raw_stream.extend_from_slice(&bytes);
            if stream.write_all(&bytes).await.is_err() {
                break;
            }
        }
        let rec = TransactionRecord {
            timestamp: chrono::Utc::now().to_rfc3339(),
            trial_key_id,
            http_status: status_u16,
            latency_ms: millis_u64(started),
            transport_error: transport_tag(status_u16),
            request: req_json,
            response: json!({ "sse": String::from_utf8_lossy(&raw_stream) }),
            prompt_tokens: 0,
            completion_tokens: 0,
            total_tokens: 0,
        };
        append_transaction(log_path.as_ref(), &rec).await;
        return;
    }

    let body_bytes = resp.bytes().await.unwrap_or_default();
    let resp_json = serde_json::from_slice::<Value>(&body_bytes)
        .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&body_bytes) }));
    let (prompt_t, comp_t, total_t) = extract_usage_tokens(&resp_json);
    if state.config.mode == DaemonMode::EvalGateway
        && let Some(tok) = bearer.as_deref()
    {
        state.gateway.lock().await.record_usage(tok, total_t);
    }
    let rec = TransactionRecord {
        timestamp: chrono::Utc::now().to_rfc3339(),
        trial_key_id,
        http_status: status_u16,
        latency_ms: millis_u64(started),
        transport_error: transport_tag(status_u16),
        request: req_json,
        response: resp_json,
        prompt_tokens: prompt_t,
        completion_tokens: comp_t,
        total_tokens: total_t,
    };
    append_transaction(log_path.as_ref(), &rec).await;

    let head = format!(
        "HTTP/1.1 {status_u16} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status.canonical_reason().unwrap_or("OK"),
        body_bytes.len()
    );
    drop(stream.write_all(head.as_bytes()).await);
    drop(stream.write_all(&body_bytes).await);
}

async fn resolve_upstream(state: &DaemonState) -> Option<String> {
    if let Some(url) = &state.config.upstream {
        return Some(url.clone());
    }
    if let Some(ep) = state.runtime_lock.lock().await.endpoint.clone() {
        return Some(ep);
    }
    discover_local_models_excluding(Some(&state.self_endpoint))
        .await
        .into_iter()
        .next()
        .map(|m| m.endpoint)
}

fn extract_bearer(headers: &HashMap<String, String>) -> Option<&str> {
    let auth = headers.get("authorization")?;
    auth.strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))
        .map(str::trim)
}

fn transport_tag(status: u16) -> Option<String> {
    if status == 429 {
        Some("rate_limited_429".to_string())
    } else if status >= 500 {
        Some(format!("upstream_5xx_{status}"))
    } else {
        None
    }
}

fn millis_u64(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

async fn write_json(stream: &mut TcpStream, status: u16, reason: &str, body: &Value) {
    let payload = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    drop(stream.write_all(head.as_bytes()).await);
    drop(stream.write_all(&payload).await);
}

async fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return None;
        }
    };
    let head_str = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut lines = head_str.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_BODY_BYTES);
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);
    Some(HttpRequest {
        method,
        path,
        headers,
        body,
    })
}
