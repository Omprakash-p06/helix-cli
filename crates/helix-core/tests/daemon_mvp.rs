//! Loopback integration tests for `helix daemon` MVP and `--eval-gateway` passthrough.

#![expect(
    clippy::expect_used,
    reason = "integration tests assert loopback setup with expect"
)]

use std::sync::{Arc, Mutex};

use helix_core::daemon::{DaemonConfig, DaemonMode, spawn_daemon};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Spawn a mock upstream OpenAI-compatible server that records raw request bodies
/// and responds with either JSON or SSE streaming depending on `"stream": true`.
async fn spawn_mock_upstream() -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let addr = listener.local_addr().expect("addr");
    let recorded = Arc::new(Mutex::new(Vec::<String>::new()));
    let rec_clone = Arc::clone(&recorded);

    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let rec = Arc::clone(&rec_clone);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                if let Ok(mut guard) = rec.lock() {
                    guard.push(body.clone());
                }
                if body.contains("\"stream\":true") || body.contains("\"stream\": true") {
                    let sse = concat!(
                        "HTTP/1.1 200 OK\r\n",
                        "Content-Type: text/event-stream\r\n",
                        "Connection: close\r\n\r\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"hi \"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"there\"}}]}\n\n",
                        "data: [DONE]\n\n"
                    );
                    let _ = stream.write_all(sse.as_bytes()).await;
                } else {
                    let payload = json!({
                        "id": "chatcmpl-test",
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "reasoning_content": "thinking step",
                                "content": "pong"
                            }
                        }],
                        "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30 }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        payload.len(),
                        payload
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
            });
        }
    });

    (format!("http://{addr}"), recorded, handle)
}

#[tokio::test]
async fn daemon_standard_health_models_json_and_sse_streaming() {
    let (upstream, _rec, mock_task) = spawn_mock_upstream().await;
    let cfg = DaemonConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        upstream: Some(upstream),
        mode: DaemonMode::Standard,
        ..DaemonConfig::default()
    };
    let daemon = spawn_daemon(cfg).await.expect("spawn daemon");
    let base = format!("http://{}", daemon.addr);
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client");

    let health: Value = client
        .get(format!("{base}/health"))
        .send()
        .await
        .expect("health")
        .json()
        .await
        .expect("json");
    assert_eq!(health["status"], "ok");
    assert_eq!(health["mode"], "standard");

    let models: Value = client
        .get(format!("{base}/v1/models"))
        .send()
        .await
        .expect("models")
        .json()
        .await
        .expect("json");
    assert_eq!(models["object"], "list");

    let chat: Value = client
        .post(format!("{base}/v1/chat/completions"))
        .json(&json!({ "model": "test", "messages": [{ "role": "user", "content": "ping" }] }))
        .send()
        .await
        .expect("chat")
        .json()
        .await
        .expect("json");
    assert_eq!(chat["choices"][0]["message"]["content"], "pong");

    let sse_text = client
        .post(format!("{base}/v1/chat/completions"))
        .json(&json!({ "model": "test", "stream": true, "messages": [{ "role": "user", "content": "hi" }] }))
        .send()
        .await
        .expect("sse")
        .text()
        .await
        .expect("text");
    assert!(sse_text.contains("data: [DONE]"));
    assert!(sse_text.contains("there"));

    daemon.shutdown().await.expect("shutdown");
    mock_task.abort();
}

#[tokio::test]
async fn daemon_eval_gateway_enforces_trial_keys_budget_429_log_and_byte_passthrough() {
    let (upstream, recorded, mock_task) = spawn_mock_upstream().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let tx_log = dir.path().join("transactions.jsonl");

    let cfg = DaemonConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        upstream: Some(upstream),
        mode: DaemonMode::EvalGateway,
        transactions_log: Some(tx_log.clone()),
        max_tokens_per_key: Some(30),
        max_usd_per_key: None,
        admin_token: "secret-admin-tok".to_string(),
        upstream_api_key: Some("sk-upstream-hidden".to_string()),
    };
    let daemon = spawn_daemon(cfg).await.expect("spawn daemon");
    let base = format!("http://{}", daemon.addr);
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client");

    // 1. Unauthenticated request is rejected with 401.
    let unauth = client
        .post(format!("{base}/v1/chat/completions"))
        .body("{\"model\":\"m\",\"messages\":[]}")
        .send()
        .await
        .expect("unauth");
    assert_eq!(unauth.status().as_u16(), 401);

    // 2. Mint a scoped trial key via POST /admin/keys.
    let minted: Value = client
        .post(format!("{base}/admin/keys"))
        .bearer_auth("secret-admin-tok")
        .json(&json!({ "label": "bench-1", "max_tokens": 30 }))
        .send()
        .await
        .expect("mint")
        .json()
        .await
        .expect("mint json");
    let trial_token = minted["token"].as_str().expect("trial token").to_string();
    assert!(trial_token.starts_with("sb_trial_"));

    // 3. First request succeeds and forwards exact raw bytes untouched.
    let raw_payload =
        r#"{"model":"raw-check","custom_flag":123,"messages":[{"role":"user","content":"exact"}]}"#;
    let ok_resp = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(&trial_token)
        .header("content-type", "application/json")
        .body(raw_payload)
        .send()
        .await
        .expect("first call");
    assert_eq!(ok_resp.status().as_u16(), 200);
    {
        let seen = recorded.lock().expect("lock");
        assert_eq!(seen.first().map(String::as_str), Some(raw_payload));
    }

    // 4. Second request exceeds the 30-token cap (first call used 30 tokens) -> 429!
    let capped = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(&trial_token)
        .header("content-type", "application/json")
        .body(raw_payload)
        .send()
        .await
        .expect("second call");
    assert_eq!(capped.status().as_u16(), 429);

    // 5. transactions.jsonl contains the recorded verbatim transaction.
    let log_content = tokio::fs::read_to_string(&tx_log).await.expect("read log");
    let lines: Vec<&str> = log_content.lines().collect();
    assert_eq!(lines.len(), 1);
    let rec: Value = serde_json::from_str(lines[0]).expect("parse log line");
    assert_eq!(rec["http_status"], 200);
    assert_eq!(rec["total_tokens"], 30);
    assert_eq!(rec["request"]["custom_flag"], 123);
    assert_eq!(
        rec["response"]["choices"][0]["message"]["reasoning_content"],
        "thinking step"
    );

    daemon.shutdown().await.expect("shutdown");
    mock_task.abort();
}
