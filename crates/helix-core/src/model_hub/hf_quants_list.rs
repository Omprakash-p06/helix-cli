//! Per-repository `.gguf` quantization listing with hardware fit and compatibility hints.

use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::catalog::ModelRecord;
use super::downloader::{hf_base_url, hf_token};
use super::hf_discovery::get_following_redirects_safe;
use super::hf_quant::{is_auxiliary_gguf_filename, is_tiny_non_model_gguf};
use super::profiler::HardwareProfile;
use super::ranker::{FitMode, classify_fit_mode};

/// Whether auxiliary `.gguf` artifacts (`mmproj`, `vision`, `draft`, etc.) are included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncludeAux {
    MainOnly,
    IncludeAll,
}

/// Classification of a `.gguf` file in a repository tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantFileRole {
    MainWeight,
    Auxiliary,
}

/// One `.gguf` file discovered from a Hugging Face repository tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuantFileEntry {
    pub filename: String,
    pub quant: String,
    pub size_gb: f32,
    pub size_bytes: u64,
    pub is_auxiliary: bool,
    pub fit_mode: FitMode,
    pub est_tok_per_sec: f32,
    pub compat_note: Option<String>,
    pub pull_command: String,
}

const EXTENDED_QUANTS: &[&str] = &[
    "UD-Q4_K_XL",
    "UD-Q4_K_M",
    "UD-Q5_K_XL",
    "UD-IQ3_S",
    "UD-IQ2_XS",
    "UD-IQ2_XXS",
    "UD-IQ1_S",
    "UD-IQ1_M",
    "Q4_K_M",
    "Q4_K_S",
    "Q5_K_M",
    "Q5_K_S",
    "Q6_K",
    "Q8_0",
    "Q3_K_M",
    "Q3_K_S",
    "Q3_K_L",
    "Q2_K",
    "IQ4_XS",
    "IQ4_NL",
    "IQ3_M",
    "IQ3_XS",
    "IQ3_XXS",
    "IQ2_XS",
    "IQ2_XXS",
    "IQ1_S",
    "IQ1_M",
    "TQ1_G",
    "TQ1_0",
    "TQ2_0",
    "BF16",
    "F16",
];

/// Extract any known quantization tag (including ternary/1-bit/F16) from a `.gguf` filename.
pub fn detect_any_quant_tag(filename: &str) -> Option<String> {
    let upper = filename.to_ascii_uppercase();
    if !upper.ends_with(".GGUF") {
        return None;
    }
    EXTENDED_QUANTS
        .iter()
        .find(|q| upper.contains(*q))
        .map(|q| (*q).to_string())
}

/// Return a runtime compatibility note for special/extreme quantization formats.
pub fn quant_compat_note(quant: &str, role: QuantFileRole) -> Option<String> {
    if role == QuantFileRole::Auxiliary {
        return Some("auxiliary file (mmproj/vision/projector — not standalone weights)".into());
    }
    let upper = quant.to_ascii_uppercase();
    if upper.starts_with("TQ1") || upper.starts_with("TQ2") {
        return Some("requires patched/modern llama.cpp with ternary quant support".into());
    }
    if upper.contains("IQ1_") {
        return Some("extreme 1-bit quant — significant quality drop".into());
    }
    if upper.contains("IQ2_XXS") || upper.contains("IQ2_XS") {
        return Some("ultra-low-bit quant — tight memory fit, lower fidelity".into());
    }
    if upper == "BF16" || upper == "F16" {
        return Some("unquantized 16-bit weights — very large memory footprint".into());
    }
    None
}

/// Parse `/api/models/<repo>/tree/main?recursive=true` JSON into hardware-evaluated quant rows.
pub fn parse_tree_quants(
    repo_id: &str,
    tree: &Value,
    hw: &HardwareProfile,
    include_aux: IncludeAux,
) -> Vec<QuantFileEntry> {
    let Some(entries) = tree.as_array() else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for entry in entries {
        let Some(path) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        if !path.to_ascii_lowercase().ends_with(".gguf") {
            continue;
        }
        let size_bytes = entry
            .get("size")
            .and_then(Value::as_u64)
            .or_else(|| entry.pointer("/lfs/size").and_then(Value::as_u64))
            .unwrap_or(0);
        let is_aux = is_auxiliary_gguf_filename(path) || is_tiny_non_model_gguf(size_bytes);
        if is_aux && include_aux == IncludeAux::MainOnly {
            continue;
        }
        let quant = detect_any_quant_tag(path).unwrap_or_else(|| {
            if is_aux {
                "AUX".to_string()
            } else {
                "GGUF".to_string()
            }
        });
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "File size in GB is a display/ranking heuristic"
        )]
        let size_gb = (size_bytes as f64 / 1_000_000_000.0) as f32;
        let is_moe = repo_id.to_ascii_lowercase().contains("moe")
            || repo_id.to_ascii_lowercase().contains("-a3b")
            || repo_id.to_ascii_lowercase().contains("-a22b");
        let record = ModelRecord {
            repo_id: repo_id.to_string(),
            gguf_repo: Some(repo_id.to_string()),
            fallback_gguf_repos: Vec::new(),
            family: "gguf".to_string(),
            param_count_b: (size_gb * 1.6).max(0.5),
            active_params_b: None,
            is_moe,
            supports_ssd_engram: false,
            context_length: Some(8192),
            reasoning_format: None,
            recommended_sampling: None,
            quant_sizes_gb: std::collections::BTreeMap::from([(quant.clone(), size_gb)]),
            coding_score: 0.7,
            math_score: 0.7,
            min_vram_gb: size_gb,
            tags: Vec::new(),
            trending_score: None,
            last_modified_epoch: None,
            source: Some("hf_tree".to_string()),
        };
        let fit_mode = classify_fit_mode(&record, hw, size_gb);
        let est_tok_per_sec = estimate_tok_s(fit_mode, size_gb);
        let role = if is_aux {
            QuantFileRole::Auxiliary
        } else {
            QuantFileRole::MainWeight
        };
        let compat_note = quant_compat_note(&quant, role);
        let pull_command = if is_aux {
            format!("# auxiliary file: {path}")
        } else {
            format!("helix-agent models pull {repo_id}:{quant}")
        };
        rows.push(QuantFileEntry {
            filename: path.to_string(),
            quant,
            size_gb,
            size_bytes,
            is_auxiliary: is_aux,
            fit_mode,
            est_tok_per_sec,
            compat_note,
            pull_command,
        });
    }
    rows.sort_by(|a, b| {
        a.is_auxiliary
            .cmp(&b.is_auxiliary)
            .then_with(|| a.size_bytes.cmp(&b.size_bytes))
    });
    rows
}

fn estimate_tok_s(fit: FitMode, size_gb: f32) -> f32 {
    let denom = size_gb.max(0.4);
    let base = match fit {
        FitMode::FullGpu => 120.0 / denom.sqrt(),
        FitMode::MoeExpertOffload => 55.0 / denom.sqrt(),
        FitMode::HybridRam => 28.0 / denom.sqrt(),
        FitMode::SsdEngram => 14.0 / denom.sqrt(),
        FitMode::TooLarge => 0.0,
    };
    base.min(160.0)
}

const DEFAULT_PULL_PRIORITY: &[&str] = &[
    "Q4_K_M",
    "UD-Q4_K_XL",
    "UD-Q4_K_M",
    "Q5_K_M",
    "Q4_K_S",
    "IQ4_XS",
    "Q3_K_M",
    "Q6_K",
    "Q8_0",
];

/// Pick the recommended default `Pull command:` entry.
///
/// Prefers the best-fitting standard quantization (without a patched/custom-runtime
/// compatibility warning such as `TQ1_G`) while falling back to the first non-auxiliary
/// file if every quantization carries a warning.
pub fn recommended_pull_entry(entries: &[QuantFileEntry]) -> Option<&QuantFileEntry> {
    let standard: Vec<&QuantFileEntry> = entries
        .iter()
        .filter(|e| !e.is_auxiliary && e.compat_note.is_none())
        .collect();
    let pool = if standard.is_empty() {
        entries
            .iter()
            .filter(|e| !e.is_auxiliary)
            .collect::<Vec<_>>()
    } else {
        standard
    };
    let fitting: Vec<&QuantFileEntry> = pool
        .iter()
        .copied()
        .filter(|e| e.fit_mode != FitMode::TooLarge)
        .collect();
    let candidates = if fitting.is_empty() { pool } else { fitting };
    for &wanted in DEFAULT_PULL_PRIORITY {
        if let Some(found) = candidates
            .iter()
            .copied()
            .find(|e| e.quant.eq_ignore_ascii_case(wanted))
        {
            return Some(found);
        }
    }
    candidates.into_iter().next()
}

/// Fetch `/api/models/<repo_id>/tree/main?recursive=true` from Hugging Face and classify each `.gguf`.
pub async fn fetch_repo_quant_files(
    repo_id: &str,
    hw: &HardwareProfile,
    include_aux: IncludeAux,
) -> Result<Vec<QuantFileEntry>> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: cannot list remote quantizations for {repo_id}"
    );
    let base = hf_base_url();
    let url = format!(
        "{}/api/models/{repo_id}/tree/main?recursive=true",
        base.trim_end_matches('/')
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?;
    let resp = get_following_redirects_safe(&client, &url, hf_token().as_deref()).await?;
    let tree: Value = resp
        .json()
        .await
        .context("Hugging Face tree response is not valid JSON")?;
    Ok(parse_tree_quants(repo_id, &tree, hw, include_aux))
}
