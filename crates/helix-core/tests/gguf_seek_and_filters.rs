//! Offline regression tests for GGUF large-array seek/range jumps, HTTP 206 guard,
//! FitMode classification fixes, and HF mmproj/trusted-quantizer/NSFW filtering.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use helix_core::model_hub::hf_discovery::{
    parse_hf_models_json, parse_hf_models_json_for_query, probe_remote_gguf,
};
use helix_core::model_hub::{
    FitMode, HardwareProfile, ModelRecord, ToolCallFormat, classify_fit_mode,
    eligible_for_recommended, probe_local_gguf,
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
    buf.extend_from_slice(&2u32.to_le_bytes());
    buf.extend_from_slice(&4096u64.to_le_bytes());
    buf.extend_from_slice(&4096u64.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes());
}

/// Build a synthetic GGUF v3 containing a > 512 KiB `tokenizer.ggml.tokens` array
/// BEFORE `tokenizer.chat_template` and tensor info.
fn build_large_tokenizer_gguf() -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GGUF");
    buf.extend_from_slice(&3u32.to_le_bytes());
    buf.extend_from_slice(&2u64.to_le_bytes()); // 2 tensors
    buf.extend_from_slice(&6u64.to_le_bytes()); // 6 KV pairs

    push_kv_str(&mut buf, "general.architecture", "qwen5");
    push_kv_u32(&mut buf, "qwen5.expert_count", 64);
    push_kv_u32(&mut buf, "qwen5.expert_used_count", 4);
    push_kv_u32(&mut buf, "qwen5.context_length", 262_144);

    // > 512 KiB string array (30,000 tokens * ~24 bytes each ≈ 720 KiB)
    let token_count: u64 = 30_000;
    push_gguf_str(&mut buf, "tokenizer.ggml.tokens");
    buf.extend_from_slice(&9u32.to_le_bytes()); // array
    buf.extend_from_slice(&8u32.to_le_bytes()); // string elements
    buf.extend_from_slice(&token_count.to_le_bytes());
    for i in 0..token_count {
        push_gguf_str(&mut buf, &format!("tok_{i:06}_abcdef"));
    }

    // Placed AFTER the > 512 KiB tokens array
    push_kv_str(
        &mut buf,
        "tokenizer.chat_template",
        "{% if enable_thinking %}<think>{% endif %}<tool_call>qwen</tool_call>",
    );
    push_tensor_info(&mut buf, "blk.0.ffn_gate_exps.weight");
    push_tensor_info(&mut buf, "per_layer_token_embd.weight");
    buf
}

fn parse_range(req_text: &str, total: usize) -> Option<(usize, usize)> {
    for line in req_text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("range: bytes=") {
            let (s, e) = rest.trim().split_once('-')?;
            let start = s.parse::<usize>().ok()?;
            let end = e.parse::<usize>().ok()?.min(total.saturating_sub(1));
            if start <= end {
                return Some((start, end));
            }
        }
    }
    None
}

#[tokio::test]
async fn gguf_local_seek_and_remote_range_jump_skip_large_tokenizer_array() -> anyhow::Result<()> {
    let gguf = Arc::new(build_large_tokenizer_gguf());
    assert!(gguf.len() > 512 * 1024);

    // 1. Local file seek_relative reads past > 512 KiB tokens array cleanly
    let dir = tempdir()?;
    let path = dir.path().join("qwen5_large_vocab.gguf");
    std::fs::write(&path, gguf.as_slice())?;
    let local = probe_local_gguf(&path)?;
    assert_eq!(local.architecture, "qwen5");
    assert_eq!(local.expert_count, Some(64));
    assert_eq!(local.expert_used_count, Some(4));
    assert_eq!(local.reasoning_format, "think_tag");
    assert_eq!(local.tool_format, ToolCallFormat::QwenXml);
    assert!(local.has_moe_exps);
    assert!(local.has_ple_or_engram);

    // 2. Remote Range probe with 302 redirect + 206 Partial Content jumps past > 512 KiB array
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let data = Arc::clone(&gguf);
    let range_hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&range_hits);
    let server = tokio::spawn(async move {
        for _ in 0..8 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = sock.read(&mut req_buf).await.unwrap_or(0);
            let req_text = String::from_utf8_lossy(&req_buf[..n]);
            let first_line = req_text.lines().next().unwrap_or_default();
            if first_line.starts_with("GET /redirect ") {
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{addr}/xet/model.gguf\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                continue;
            }
            if first_line.starts_with("GET /bad200 ") {
                let resp = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nGGUF";
                let _ = sock.write_all(resp.as_bytes()).await;
                continue;
            }
            if let Some((start, end)) = parse_range(&req_text, data.len()) {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let slice = &data[start..=end];
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len(),
                    slice.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(slice).await;
            }
        }
    });

    let remote = probe_remote_gguf(&format!("http://{addr}/redirect"), Some("hf_test")).await?;
    assert_eq!(remote.architecture, "qwen5");
    assert_eq!(remote.reasoning_format, "think_tag");
    assert_eq!(remote.tool_format, ToolCallFormat::QwenXml);
    assert!(remote.has_moe_exps);
    assert!(remote.has_ple_or_engram);
    assert!(range_hits.load(Ordering::SeqCst) <= 3);

    // 3. Reject HTTP 200 OK to prevent streaming multi-GB files
    let bad = probe_remote_gguf(&format!("http://{addr}/bad200"), None).await;
    assert!(bad.is_err());

    drop(server);
    Ok(())
}

#[test]
fn fit_mode_fixes_ram_headroom_and_strict_ssd_engram() {
    let hw_24gb = HardwareProfile {
        cpu_cores: 8,
        ram_gb: 24.0,
        vram_gb: 4.0,
        free_disk_gb: 50.0,
        on_battery: false,
    };

    let make_record = |repo: &str, is_moe: bool, ssd_engram: bool| ModelRecord {
        repo_id: repo.into(),
        gguf_repo: Some(repo.into()),
        fallback_gguf_repos: vec![],
        family: "test".into(),
        param_count_b: 12.0,
        active_params_b: is_moe.then_some(3.0),
        is_moe,
        supports_ssd_engram: ssd_engram,
        context_length: Some(131_072),
        reasoning_format: None,
        recommended_sampling: None,
        quant_sizes_gb: BTreeMap::new(),
        coding_score: 80.0,
        math_score: 80.0,
        min_vram_gb: 4.0,
        tags: vec![],
        trending_score: None,
        last_modified_epoch: None,
        source: Some("curated".into()),
    };

    // 11.6 GB dense model on 24 GB RAM host classifies as HybridRam, NOT TooLarge
    let dense_12b = make_record("unsloth/Dense-12B-GGUF", false, false);
    assert_eq!(
        classify_fit_mode(&dense_12b, &hw_24gb, 11.6),
        FitMode::HybridRam
    );

    // 3.2 GB Gemma 4 E2B NEVER gets SSD Engram even on tiny 2 GB RAM host
    let gemma_e2b = make_record("unsloth/gemma-4-E2B-it-GGUF", false, true);
    let tiny_hw = HardwareProfile {
        ram_gb: 2.0,
        vram_gb: 1.0,
        ..hw_24gb
    };
    assert_ne!(
        classify_fit_mode(&gemma_e2b, &tiny_hw, 3.2),
        FitMode::SsdEngram
    );
    assert_eq!(
        classify_fit_mode(&gemma_e2b, &hw_24gb, 3.2),
        FitMode::FullGpu
    );

    // Standard MoE (Qwen3.5-35B-A3B, supports_ssd_engram = false) -> MoeExpertOffload when fits, TooLarge otherwise (never SsdEngram)
    let std_moe = make_record("unsloth/Qwen3.5-35B-A3B-GGUF", true, false);
    assert_eq!(
        classify_fit_mode(&std_moe, &hw_24gb, 19.5),
        FitMode::MoeExpertOffload
    );
    let tight_16gb = HardwareProfile {
        ram_gb: 16.0,
        vram_gb: 4.0,
        ..hw_24gb
    };
    assert_eq!(
        classify_fit_mode(&std_moe, &tight_16gb, 20.4),
        FitMode::TooLarge
    );

    // Qwen4-35B-A3B (supports_ssd_engram = true) -> SsdEngram only when spilling past RAM+VRAM
    let qwen4 = make_record("unsloth/Qwen4-35B-A3B-GGUF", true, true);
    assert_eq!(
        classify_fit_mode(&qwen4, &hw_24gb, 21.2),
        FitMode::SsdEngram
    );
    let big_ram = HardwareProfile {
        ram_gb: 64.0,
        vram_gb: 16.0,
        ..hw_24gb
    };
    assert_eq!(
        classify_fit_mode(&qwen4, &big_ram, 21.2),
        FitMode::MoeExpertOffload
    );
}

#[test]
fn hf_filters_auxiliary_tiny_ggufs_and_ranks_trusted_above_noise() -> anyhow::Result<()> {
    let payload = json!([
        {
            "id": "randomuser/Huihui-Qwen3.5-4B-GGUF",
            "gated": false,
            "downloads": 5000,
            "likes": 100,
            "trendingScore": 30.0,
            "siblings": [
                { "rfilename": "Huihui-Qwen3.5-4B-Q4_K_M.gguf", "size": 200_000_000u64 },
                { "rfilename": "mmproj-Q4_K_M.gguf", "size": 500_000_000u64 },
                { "rfilename": "vision-projector-Q8_0.gguf", "size": 400_000_000u64 },
                { "rfilename": "draft-Q4_K_M.gguf", "size": 350_000_000u64 },
                { "rfilename": "vocab-Q4_K_M.gguf", "size": 300_000_000u64 }
            ]
        },
        {
            "id": "spammer/Qwen3.5-9B-Heretic-Uncensored-NSFW-GGUF",
            "gated": false,
            "downloads": 50000,
            "likes": 900,
            "trendingScore": 120.0,
            "siblings": [
                { "rfilename": "model-Q4_K_M.gguf", "size": 5_600_000_000u64 }
            ]
        },
        {
            "id": "randomuser/Qwen3.5-9B-GGUF",
            "gated": false,
            "downloads": 5000,
            "likes": 100,
            "trendingScore": 30.0,
            "siblings": [
                { "rfilename": "model-Q4_K_M.gguf", "size": 5_600_000_000u64 }
            ]
        },
        {
            "id": "unsloth/Qwen3.5-9B-GGUF",
            "gated": false,
            "downloads": 5000,
            "likes": 100,
            "trendingScore": 30.0,
            "siblings": [
                { "rfilename": "Qwen3.5-9B-Q4_K_M.gguf", "size": 5_600_000_000u64 }
            ]
        }
    ]);

    // Default feed skips 0.2 GB / auxiliary-only repo and skips NSFW/Heretic/Uncensored repo
    let default_list = parse_hf_models_json(&payload);
    assert_eq!(default_list.len(), 2);
    // Trusted quantizer outranks untrusted repo with identical metrics
    assert_eq!(default_list[0].repo_id, "unsloth/Qwen3.5-9B-GGUF");
    assert_eq!(default_list[1].repo_id, "randomuser/Qwen3.5-9B-GGUF");

    // Explicit query containing "uncensored" allows the uncensored repo in search results
    let explicit = parse_hf_models_json_for_query(&payload, "qwen uncensored");
    assert!(
        explicit
            .iter()
            .any(|r| r.repo_id.contains("Heretic-Uncensored"))
    );
    // Still excluded from Recommended tab promotion
    let noise = explicit
        .iter()
        .find(|r| r.repo_id.contains("Heretic-Uncensored"))
        .ok_or_else(|| anyhow::anyhow!("expected uncensored repo when explicitly queried"))?;
    assert!(!eligible_for_recommended(noise));
    Ok(())
}
