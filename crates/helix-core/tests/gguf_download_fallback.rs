//! Offline regression test proving `download_model` succeeds for pure GGUF repos
//! (such as `unsloth/Qwen3.5-2B-GGUF`) that do NOT have a Transformers `config.json`,
//! falling back to remote GGUF header probing before downloading model weights.

use std::sync::Arc;

use helix_core::model_hub::{DownloadRequest, ModelCatalog, download_model};
use serde_json::json;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn push_gguf_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    buf.extend_from_slice(bytes);
}

fn build_tiny_gguf() -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GGUF");
    buf.extend_from_slice(&3u32.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes()); // 0 tensors
    buf.extend_from_slice(&2u64.to_le_bytes()); // 2 KV pairs
    push_gguf_str(&mut buf, "general.architecture");
    buf.extend_from_slice(&8u32.to_le_bytes());
    push_gguf_str(&mut buf, "qwen35");
    push_gguf_str(&mut buf, "qwen35.context_length");
    buf.extend_from_slice(&4u32.to_le_bytes());
    buf.extend_from_slice(&262_144u32.to_le_bytes());
    buf
}

#[tokio::test]
async fn download_model_handles_404_config_json_on_gguf_only_repo() -> anyhow::Result<()> {
    let gguf = Arc::new(build_tiny_gguf());
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let data = Arc::clone(&gguf);
    let server = tokio::spawn(async move {
        for _ in 0..8 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = sock.read(&mut req_buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let first = req.lines().next().unwrap_or_default();
            if first.contains("/resolve/main/config.json") {
                let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found";
                let _ = sock.write_all(resp.as_bytes()).await;
            } else if first.contains("/api/models/unsloth/Qwen3.5-2B-GGUF/tree/main") {
                let body = json!([
                    { "path": "mmproj-F16.gguf", "size": 900_000u64 },
                    { "path": "Qwen3.5-2B-UD-Q4_K_XL.gguf", "size": data.len() as u64 }
                ])
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            } else if first.contains("/resolve/main/Qwen3.5-2B-UD-Q4_K_XL.gguf") {
                if req.to_ascii_lowercase().contains("range: bytes=") {
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len() - 1,
                        data.len(),
                        data.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(&data).await;
                } else {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(&data).await;
                }
            }
        }
    });

    let dir = tempdir()?;
    // SAFETY: Dedicated single-test integration binary; no concurrent env readers.
    #[expect(unsafe_code, reason = "Isolating data/HF URLs in single-test binary")]
    unsafe {
        std::env::set_var("HELIX_HF_BASE_URL", format!("http://{addr}"));
        std::env::set_var("HELIX_DATA_DIR", dir.path());
    }

    let req = DownloadRequest::new("unsloth/Qwen3.5-2B-GGUF", "UD-Q4_K_XL", 0.01);
    let outcome = download_model(req, |_| {}, CancellationToken::new()).await?;
    assert_eq!(outcome.repo_id, "unsloth/Qwen3.5-2B-GGUF");
    assert_eq!(outcome.paths.len(), 1);
    assert!(outcome.paths[0].exists());
    assert_eq!(std::fs::read(&outcome.paths[0])?, *gguf);

    let catalog = ModelCatalog::open()?;
    let spec = catalog
        .get_spec("unsloth/Qwen3.5-2B-GGUF")?
        .ok_or_else(|| anyhow::anyhow!("expected GGUF-probed orchestration spec"))?;
    assert_eq!(spec.max_context, 262_144);

    drop(server);
    Ok(())
}
