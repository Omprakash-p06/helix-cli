//! Offline tests for self-updating Model Hub: GGUF v3 header peeking, remote manifest
//! ETag revalidation + corruption guard, dynamic 2027 promotion, and local `/v1/models` discovery.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use helix_core::model_hub::{
    HardwareProfile, ManifestSyncOutcome, ModelCatalog, ModelRecord, ToolCallFormat,
    discover_models_from_endpoints, parse_gguf_header, rank_catalog, sync_remote_manifest,
    validate_remote_manifest,
};
use serde_json::json;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn push_gguf_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    buf.extend_from_slice(bytes);
}

fn push_kv_str(buf: &mut Vec<u8>, key: &str, val: &str) {
    push_gguf_str(buf, key);
    buf.extend_from_slice(&8u32.to_le_bytes());
    push_gguf_str(buf, val);
}

fn push_kv_u32(buf: &mut Vec<u8>, key: &str, val: u32) {
    push_gguf_str(buf, key);
    buf.extend_from_slice(&4u32.to_le_bytes());
    buf.extend_from_slice(&val.to_le_bytes());
}

fn push_tensor_info(buf: &mut Vec<u8>, name: &str) {
    push_gguf_str(buf, name);
    buf.extend_from_slice(&2u32.to_le_bytes()); // n_dims = 2
    buf.extend_from_slice(&4096u64.to_le_bytes());
    buf.extend_from_slice(&4096u64.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // type
    buf.extend_from_slice(&0u64.to_le_bytes()); // offset
}

fn build_synthetic_gguf_v3(
    arch: &str,
    experts: u32,
    used: u32,
    ctx: u32,
    template: &str,
    tensors: &[&str],
) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GGUF");
    buf.extend_from_slice(&3u32.to_le_bytes());
    buf.extend_from_slice(&(tensors.len() as u64).to_le_bytes());
    buf.extend_from_slice(&5u64.to_le_bytes()); // 5 KV pairs

    push_kv_str(&mut buf, "general.architecture", arch);
    push_kv_u32(&mut buf, &format!("{arch}.expert_count"), experts);
    push_kv_u32(&mut buf, &format!("{arch}.expert_used_count"), used);
    push_kv_u32(&mut buf, &format!("{arch}.context_length"), ctx);
    push_kv_str(&mut buf, "tokenizer.chat_template", template);

    for t in tensors {
        push_tensor_info(&mut buf, t);
    }
    buf
}

#[test]
fn gguf_v3_header_probe_extracts_fictional_2027_qwen5_and_gemma5_metadata() -> anyhow::Result<()> {
    let qwen5_bytes = build_synthetic_gguf_v3(
        "qwen5",
        32,
        2,
        262_144,
        "{% if enable_thinking %}<think>{% endif %}<tool_call>qwen</tool_call>",
        &["blk.0.ffn_gate_exps.weight", "per_layer_token_embd.weight"],
    );
    let q5 = parse_gguf_header(&qwen5_bytes)?;
    assert_eq!(q5.gguf_version, 3);
    assert_eq!(q5.architecture, "qwen5");
    assert_eq!(q5.expert_count, Some(32));
    assert_eq!(q5.expert_used_count, Some(2));
    assert!(q5.is_moe);
    assert!(q5.active_param_ratio.unwrap_or(1.0) < 0.25);
    assert_eq!(q5.context_length, Some(262_144));
    assert_eq!(q5.reasoning_format, "think_tag");
    assert_eq!(q5.tool_format, ToolCallFormat::QwenXml);
    assert!(q5.has_ple_or_engram);
    assert!(q5.has_moe_exps);
    assert_eq!(q5.badge(), "MoE 32x2 · 256K");

    let gemma5_bytes = build_synthetic_gguf_v3(
        "gemma5",
        16,
        2,
        131_072,
        "<|channel>thought\n{{ thought }}<channel|>",
        &["per_layer_token_embd.weight"],
    );
    let g5 = parse_gguf_header(&gemma5_bytes)?;
    assert_eq!(g5.architecture, "gemma5");
    assert_eq!(g5.reasoning_format, "gemma4_channel");
    assert!(g5.is_moe);
    assert!(g5.has_ple_or_engram);
    assert_eq!(g5.badge(), "MoE 16x2 · 128K");

    // Verify redb GGUF header cache round-trip
    let dir = tempdir()?;
    let catalog = ModelCatalog::open_at(dir.path().join("catalog.redb"))?;
    catalog.store_gguf_facts("unsloth/Qwen5-40B-A2B-GGUF", "qwen5.gguf", &q5)?;
    let loaded = catalog.get_gguf_facts("unsloth/Qwen5-40B-A2B-GGUF", "qwen5.gguf")?;
    assert_eq!(loaded, Some(q5));
    Ok(())
}

#[tokio::test]
async fn remote_manifest_etag_304_and_corruption_guard() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let catalog = ModelCatalog::open_at(dir.path().join("catalog.redb"))?;
    catalog.seed_bundled()?;

    // Corruption guard refuses < 5 valid entries
    let tiny = json!([{
        "repo_id": "bad/OnlyOne-GGUF",
        "family": "bad",
        "param_count_b": 1.0,
        "quant_sizes_gb": { "Q4_K_M": 1.0 },
        "coding_score": 50.0,
        "math_score": 50.0,
        "min_vram_gb": 1.0
    }])
    .to_string();
    assert!(validate_remote_manifest(&tiny).is_err());

    // Build a valid 5-entry 2027 remote manifest
    let valid_records: Vec<serde_json::Value> = (1..=5)
        .map(|i| {
            json!({
                "repo_id": format!("unsloth/Future2027-{i}B-GGUF"),
                "family": "qwen5",
                "param_count_b": 4.0,
                "quant_sizes_gb": { "UD-Q4_K_XL": 2.9 },
                "coding_score": 88.0,
                "math_score": 90.0,
                "min_vram_gb": 3.0
            })
        })
        .collect();
    let payload = Arc::new(serde_json::to_string(&valid_records)?);
    let hits = Arc::new(AtomicUsize::new(0));

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let payload_srv = Arc::clone(&payload);
    let hits_srv = Arc::clone(&hits);
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = sock.read(&mut req_buf).await.unwrap_or(0);
            let req_text = String::from_utf8_lossy(&req_buf[..n]);
            hits_srv.fetch_add(1, Ordering::SeqCst);
            if req_text
                .to_ascii_lowercase()
                .contains("if-none-match: \"etag-2027\"")
            {
                let resp = "HTTP/1.1 304 Not Modified\r\nETag: \"etag-2027\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = sock.write_all(resp.as_bytes()).await;
            } else {
                let body = payload_srv.as_str();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"etag-2027\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });

    let url = format!("http://{addr}/model_catalog.json");
    let first = sync_remote_manifest(&catalog, &url).await?;
    assert_eq!(
        first,
        ManifestSyncOutcome::Updated {
            count: 5,
            etag: Some("\"etag-2027\"".to_string())
        }
    );
    assert!(catalog.get_model("unsloth/Future2027-1B-GGUF")?.is_some());

    let second = sync_remote_manifest(&catalog, &url).await?;
    assert_eq!(second, ManifestSyncOutcome::NotModified);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    server.await?;
    Ok(())
}

#[test]
fn dynamic_recommended_promotion_outranks_older_2026_seed_with_2027_hf_model() {
    let hw = HardwareProfile {
        cpu_cores: 8,
        ram_gb: 24.0,
        vram_gb: 6.0,
        free_disk_gb: 50.0,
        on_battery: false,
    };

    let mut old_quants = BTreeMap::new();
    old_quants.insert("Q4_K_M".to_string(), 2.8);
    let old_seed = ModelRecord {
        repo_id: "unsloth/Qwen3.5-4B-GGUF".into(),
        gguf_repo: Some("unsloth/Qwen3.5-4B-GGUF".into()),
        fallback_gguf_repos: vec![],
        family: "qwen3.5".into(),
        param_count_b: 4.0,
        active_params_b: None,
        is_moe: false,
        supports_ssd_engram: false,
        context_length: Some(262_144),
        reasoning_format: Some("think_tag".into()),
        recommended_sampling: None,
        quant_sizes_gb: old_quants,
        coding_score: 76.5,
        math_score: 79.0,
        min_vram_gb: 3.2,
        tags: vec![],
        trending_score: None,
        last_modified_epoch: Some(1_775_000_000),
        source: Some("curated".into()),
    };

    let mut new_quants = BTreeMap::new();
    new_quants.insert("UD-Q4_K_XL".to_string(), 2.9);
    let fresh_2027 = ModelRecord {
        repo_id: "unsloth/Qwen5-4B-GGUF".into(),
        gguf_repo: Some("unsloth/Qwen5-4B-GGUF".into()),
        fallback_gguf_repos: vec![],
        family: "qwen5".into(),
        param_count_b: 4.0,
        active_params_b: None,
        is_moe: false,
        supports_ssd_engram: false,
        context_length: Some(262_144),
        reasoning_format: Some("think_tag".into()),
        recommended_sampling: None,
        quant_sizes_gb: new_quants,
        coding_score: 82.0,
        math_score: 84.0,
        min_vram_gb: 3.2,
        tags: vec!["trending".into()],
        trending_score: Some(190.0),
        last_modified_epoch: Some(1_806_000_000), // 2027 release
        source: Some("hf_discovery".into()),
    };

    let ranked = rank_catalog(&hw, &[old_seed, fresh_2027]);
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0].repo_id, "unsloth/Qwen5-4B-GGUF");
    assert!(ranked[0].score > ranked[1].score);
}

#[tokio::test]
async fn local_v1_models_loopback_discovery_finds_live_models() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let server = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let body = json!({
                "object": "list",
                "data": [
                    { "id": "Qwen5-35B-A2B-Q4_K_M" },
                    { "id": "gemma-5-e4b-it" }
                ]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let endpoint = format!("http://{addr}");
    let found = discover_models_from_endpoints(&[("LM Studio", &endpoint)]).await;
    server.await?;

    assert_eq!(found.len(), 2);
    assert_eq!(found[0].server_name, "LM Studio");
    assert_eq!(found[0].model_id, "Qwen5-35B-A2B-Q4_K_M");
    assert_eq!(found[1].model_id, "gemma-5-e4b-it");
    Ok(())
}
