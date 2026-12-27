//! Offline tests for `search_remote_gguf` URL encoding, lazy `/tree/main` fallback
//! when search `siblings` lack sizes, and `HF_TOKEN` non-leakage across redirects.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use helix_core::model_hub::hf_discovery::{
    get_following_redirects_safe, remote_search_url, resolve_repo_ggufs_from_tree,
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn remote_search_url_encodes_query_with_filter_gguf_and_downloads_sort() {
    let url = remote_search_url("https://huggingface.co", "gemma 4 & coder", 25);
    assert!(url.starts_with("https://huggingface.co/api/models?"));
    assert!(url.contains("search=gemma+4+%26+coder"));
    assert!(url.contains("filter=gguf"));
    assert!(url.contains("sort=downloads"));
    assert!(url.contains("direction=-1"));
    assert!(url.contains("limit=25"));
    assert!(url.contains("expand[]=siblings"));
    assert!(url.contains("expand[]=gguf"));
}

#[tokio::test]
async fn resolve_repo_ggufs_from_tree_recovers_missing_sibling_sizes() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut req_buf = [0u8; 2048];
            let _ = sock.read(&mut req_buf).await;
            let body = json!([
                { "path": "mmproj-F16.gguf", "size": 900_000_000u64 },
                { "path": "draft-Q4_K_M.gguf", "size": 150_000_000u64 },
                { "path": "UD-Q4_K_XL/Qwen3.5-4B-UD-Q4_K_XL.gguf", "size": 2_800_000_000u64 },
                { "path": "Q4_K_M/Qwen3.5-4B-Q4_K_M.gguf", "size": 2_600_000_000u64 }
            ])
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let base = format!("http://{addr}");
    let quants = resolve_repo_ggufs_from_tree(&base, None, "unsloth/Qwen3.5-4B-GGUF").await?;
    server.await?;

    assert_eq!(quants.len(), 2);
    assert!((quants["UD-Q4_K_XL"] - 2.8).abs() < 0.05);
    assert!((quants["Q4_K_M"] - 2.6).abs() < 0.05);
    Ok(())
}

#[tokio::test]
async fn hf_token_is_never_leaked_across_cross_origin_redirect_and_403_is_actionable()
-> anyhow::Result<()> {
    // Origin B (simulates Xet/S3 CDN on a distinct port/origin)
    let cdn = TcpListener::bind("127.0.0.1:0").await?;
    let cdn_addr = cdn.local_addr()?;
    let leaked_auth = Arc::new(AtomicBool::new(false));
    let leaked_srv = Arc::clone(&leaked_auth);
    let cdn_task = tokio::spawn(async move {
        if let Ok((mut sock, _)) = cdn.accept().await {
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            if req.contains("authorization:") || req.contains("hf_secret_123") {
                leaked_srv.store(true, Ordering::SeqCst);
            }
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    // Origin A (simulates huggingface.co): verifies token arrives on A, then redirects to B
    let hub = TcpListener::bind("127.0.0.1:0").await?;
    let hub_addr = hub.local_addr()?;
    let saw_auth_on_hub = Arc::new(AtomicBool::new(false));
    let saw_srv = Arc::clone(&saw_auth_on_hub);
    let hub_task = tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut sock, _)) = hub.accept().await else {
                break;
            };
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or_default();
            if first.starts_with("GET /gated ") {
                let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nForbidden";
                let _ = sock.write_all(resp.as_bytes()).await;
            } else {
                if req.to_ascii_lowercase().contains("bearer hf_secret_123") {
                    saw_srv.store(true, Ordering::SeqCst);
                }
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{cdn_addr}/xet/blob\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let resp = get_following_redirects_safe(
        &client,
        &format!("http://{hub_addr}/model.gguf"),
        Some("hf_secret_123"),
    )
    .await?;
    assert_eq!(resp.text().await?, "ok");
    assert!(saw_auth_on_hub.load(Ordering::SeqCst));
    assert!(
        !leaked_auth.load(Ordering::SeqCst),
        "HF_TOKEN must NEVER be forwarded across redirect to a different host/origin"
    );

    // 403 Forbidden produces actionable HF_TOKEN message
    let err = get_following_redirects_safe(&client, &format!("http://{hub_addr}/gated"), None)
        .await
        .err()
        .ok_or_else(|| anyhow::anyhow!("expected 403 error"))?;
    assert!(err.to_string().contains("HF_TOKEN"));

    cdn_task.await?;
    hub_task.await?;
    Ok(())
}
