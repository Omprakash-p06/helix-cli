//! Pure JSON parsing helpers for Hugging Face Hub discovery payloads.

use std::collections::{BTreeMap, HashMap};

use chrono::DateTime;
use serde_json::Value;

use super::catalog::ModelRecord;
use super::hf_quant::{
    TRUSTED_ORG_ADOPTION_BONUS, adoption_score, detect_quant_tag, estimate_quant_gb,
    is_low_quality_noise_repo, is_tiny_non_model_gguf, is_trusted_org, query_requests_noise_term,
};

const EXCLUDED_NAME_PARTS: &[&str] = &[
    "whisper",
    "clip-",
    "-clip",
    "flux",
    "sdxl",
    "stable-diffusion",
    "embed",
    "rerank",
    "bge-",
    "e5-",
    "tts",
    "kokoro",
    "orpheus",
    "bark",
];

pub(crate) fn is_gated_entry(entry: &Value) -> bool {
    match entry.get("gated") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(Value::String(s)) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
        _ => true,
    }
}

fn is_gated(entry: &Value) -> bool {
    is_gated_entry(entry)
}

fn is_non_chat_or_vision_only(entry: &Value, repo_id: &str) -> bool {
    let lower = repo_id.to_ascii_lowercase();
    if EXCLUDED_NAME_PARTS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    entry
        .get("pipeline_tag")
        .and_then(Value::as_str)
        .is_some_and(|tag| {
            !matches!(
                tag.to_ascii_lowercase().as_str(),
                "text-generation" | "conversational" | "image-text-to-text" | ""
            )
        })
}

fn infer_moe_from_name(repo_id: &str) -> (Option<f32>, bool) {
    let upper = repo_id.to_ascii_uppercase();
    for token in upper.split(['-', '_', '/']) {
        if let Some(rest) = token.strip_prefix('A')
            && let Some(num) = rest.strip_suffix('B')
            && let Ok(active) = num.parse::<f32>()
            && active > 0.1
            && active < 100.0
        {
            return (Some(active), true);
        }
    }
    if upper.contains("MOE") || upper.contains("MIXTRAL") {
        return (Some(4.0), true);
    }
    (None, false)
}

fn infer_param_count_b(entry: &Value, repo_id: &str) -> (f32, Option<f32>, bool) {
    let (active, moe) = infer_moe_from_name(repo_id);
    let name_b = repo_id
        .to_ascii_uppercase()
        .split(['-', '_', '/'])
        .find_map(|token| {
            let num = token.strip_suffix('B')?;
            let val = num.parse::<f32>().ok()?;
            (val > 0.05 && val < 1000.0).then_some(val)
        });
    if let Some(total) = entry
        .pointer("/gguf/total")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
    {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "Parameter count in billions is a display/heuristic f32"
        )]
        let b = (total as f64 / 1_000_000_000.0) as f32;
        // Guard against partial/bogus gguf.total when repo_id explicitly states a larger *B size.
        let resolved = match name_b {
            Some(nb) if b < 1.0 && nb >= 1.5 => nb,
            _ => b.max(0.1),
        };
        return (resolved, active, moe);
    }

    (name_b.unwrap_or(7.0), active, moe)
}

fn infer_family_and_reasoning(entry: &Value, repo_id: &str) -> (String, String) {
    if let Some(arch) = entry
        .pointer("/gguf/architecture")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        let lower = arch.to_ascii_lowercase();
        let fmt = if lower.contains("gemma4") || lower.contains("gemma5") {
            "gemma4_channel"
        } else if lower.contains("qwen")
            || repo_id.to_ascii_lowercase().contains("r1")
            || repo_id.to_ascii_lowercase().contains("think")
        {
            "think_tag"
        } else {
            "none"
        };
        return (lower, fmt.to_string());
    }

    let lower = repo_id.to_ascii_lowercase();
    if lower.contains("gemma-4") || lower.contains("gemma4") {
        return ("gemma4".to_string(), "gemma4_channel".to_string());
    }
    if lower.contains("qwen4") {
        return ("qwen4".to_string(), "think_tag".to_string());
    }
    if lower.contains("qwen3.6") {
        return ("qwen3.6".to_string(), "think_tag".to_string());
    }
    if lower.contains("qwen3.5") || lower.contains("qwen3") {
        return ("qwen3.5".to_string(), "think_tag".to_string());
    }
    let fmt = if lower.contains("r1") || lower.contains("think") || lower.contains("qwq") {
        "think_tag"
    } else {
        "none"
    };
    ("gguf".to_string(), fmt.to_string())
}

fn parse_quant_map(entry: &Value, param_count_b: f32) -> Option<BTreeMap<String, f32>> {
    let mut quants = BTreeMap::new();
    let mut saw_any_gguf_sibling = false;
    if let Some(siblings) = entry.get("siblings").and_then(Value::as_array) {
        for sib in siblings {
            let Some(fname) = sib.get("rfilename").and_then(Value::as_str) else {
                continue;
            };
            if fname.to_ascii_lowercase().ends_with(".gguf") {
                saw_any_gguf_sibling = true;
            }
            let Some(quant) = detect_quant_tag(fname) else {
                continue;
            };
            let size_bytes = sib
                .get("size")
                .and_then(Value::as_u64)
                .or_else(|| sib.pointer("/lfs/size").and_then(Value::as_u64))
                .unwrap_or(0);
            if is_tiny_non_model_gguf(size_bytes) {
                continue;
            }
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "Model file size in GB is a heuristic display value"
            )]
            let gb = if size_bytes > 0 {
                (size_bytes as f64 / 1_000_000_000.0) as f32
            } else {
                estimate_quant_gb(param_count_b, &quant)
            };
            *quants.entry(quant).or_insert(0.0) += gb;
        }
    }
    if quants.is_empty() {
        if saw_any_gguf_sibling {
            return None;
        }
        quants.insert(
            "Q4_K_M".to_string(),
            estimate_quant_gb(param_count_b, "Q4_K_M"),
        );
    }
    Some(quants)
}

fn parse_last_modified_epoch(entry: &Value) -> Option<u64> {
    let raw = entry.get("lastModified").and_then(Value::as_str)?;
    let dt = DateTime::parse_from_rfc3339(raw).ok()?;
    u64::try_from(dt.timestamp()).ok()
}

/// Parse one HF Hub API model JSON object into a `ModelRecord`.
pub fn parse_single_hf_repo(entry: &Value) -> Option<ModelRecord> {
    let repo_id = entry
        .get("id")
        .or_else(|| entry.get("modelId"))
        .and_then(Value::as_str)?
        .trim();
    if repo_id.is_empty() || is_gated(entry) || is_non_chat_or_vision_only(entry, repo_id) {
        return None;
    }

    let (param_count_b, active_params_b, is_moe) = infer_param_count_b(entry, repo_id);
    let quant_sizes_gb = parse_quant_map(entry, param_count_b)?;
    let (family, reasoning_format) = infer_family_and_reasoning(entry, repo_id);
    let downloads = entry.get("downloads").and_then(Value::as_u64).unwrap_or(0);
    let likes = entry.get("likes").and_then(Value::as_u64).unwrap_or(0);
    let trending = entry
        .get("trendingScore")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let trust_bonus = if is_trusted_org(repo_id) {
        TRUSTED_ORG_ADOPTION_BONUS
    } else {
        0.0
    };
    let adopt = adoption_score(trending, downloads, likes) + trust_bonus;
    let context_length = entry
        .pointer("/gguf/context_length")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());

    let min_quant = quant_sizes_gb
        .values()
        .copied()
        .reduce(f32::min)
        .unwrap_or(4.0);
    let active_gb = active_params_b.map_or(min_quant, |a| (a * 0.65).max(1.5));
    let lower = repo_id.to_ascii_lowercase();
    let supports_ssd_engram = lower.contains("qwen4") || lower.contains("gemma-4-e");

    #[expect(
        clippy::cast_possible_truncation,
        reason = "Heuristic benchmark score is bounded in 55..=90"
    )]
    let base_quality = (55.0 + (adopt / 6.0).min(35.0)) as f32;

    Some(ModelRecord {
        repo_id: repo_id.to_string(),
        gguf_repo: Some(repo_id.to_string()),
        fallback_gguf_repos: Vec::new(),
        family,
        param_count_b,
        active_params_b,
        is_moe,
        supports_ssd_engram,
        context_length,
        reasoning_format: Some(reasoning_format),
        recommended_sampling: None,
        quant_sizes_gb,
        coding_score: base_quality,
        math_score: base_quality,
        min_vram_gb: active_gb,
        tags: vec!["trending".to_string()],
        trending_score: Some(adopt),
        last_modified_epoch: parse_last_modified_epoch(entry),
        source: Some("hf_discovery".to_string()),
    })
}

/// Parse an HF Hub `/api/models` JSON array into deduplicated, adoption-sorted `ModelRecord`s,
/// filtering out NSFW/spam noise repos by default.
pub fn parse_hf_models_json(payload: &Value) -> Vec<ModelRecord> {
    parse_hf_models_json_for_query(payload, "")
}

/// Parse an HF Hub `/api/models` payload for a search query, allowing noise/uncensored repos
/// only when the user explicitly included those terms in `query`.
pub fn parse_hf_models_json_for_query(payload: &Value, query: &str) -> Vec<ModelRecord> {
    let Some(arr) = payload.as_array() else {
        return Vec::new();
    };
    let allow_noise = query_requests_noise_term(query);
    let mut by_id: HashMap<String, ModelRecord> = HashMap::new();
    for item in arr {
        if let Some(rec) = parse_single_hf_repo(item) {
            if !allow_noise && is_low_quality_noise_repo(&rec.repo_id) {
                continue;
            }
            by_id.entry(rec.repo_id.clone()).or_insert(rec);
        }
    }
    let mut records: Vec<ModelRecord> = by_id.into_values().collect();
    records.sort_by(|a, b| {
        b.trending_score
            .unwrap_or(0.0)
            .total_cmp(&a.trending_score.unwrap_or(0.0))
            .then_with(|| a.repo_id.cmp(&b.repo_id))
    });
    records
}
