//! Pure parsing and quant selection helpers for Hugging Face Hub discovery.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use super::catalog::ModelRecord;
use super::profiler::HardwareProfile;

const QUANT_PRIORITY_STANDARD: &[&str] = &[
    "UD-Q4_K_XL",
    "Q4_K_M",
    "UD-Q4_K_M",
    "Q5_K_M",
    "UD-IQ3_S",
    "Q4_K_S",
    "IQ4_XS",
    "Q3_K_M",
    "UD-IQ2_XS",
    "Q8_0",
];

const QUANT_PRIORITY_TIGHT_MOE: &[&str] = &[
    "UD-IQ3_S",
    "UD-IQ2_XS",
    "IQ3_M",
    "Q3_K_M",
    "UD-Q4_K_M",
    "Q4_K_M",
    "UD-Q4_K_XL",
];

/// Architecture shape for hardware-aware quantization selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTopology {
    Dense,
    Moe,
}

/// Compute deterministic adoption score:
/// `ln(1 + max(trending_score, 0)) * 18.0 + log10(downloads + 1) * 12.0 + log10(likes + 1) * 15.0`.
pub fn adoption_score(trending_score: f64, downloads: u64, likes: u64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "Adoption score uses logarithmic display metrics where f64 precision is exact enough"
    )]
    let dl = downloads as f64;
    #[expect(
        clippy::cast_precision_loss,
        reason = "Adoption score uses logarithmic display metrics where f64 precision is exact enough"
    )]
    let lk = likes as f64;
    (1.0 + trending_score.max(0.0)).ln() * 18.0
        + (dl + 1.0).log10() * 12.0
        + (lk + 1.0).log10() * 15.0
}

fn is_gated(entry: &Value) -> bool {
    match entry.get("gated") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(Value::String(s)) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
        _ => true,
    }
}

fn is_non_chat_or_vision_only(entry: &Value, repo_id: &str) -> bool {
    let lower = repo_id.to_ascii_lowercase();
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
    if EXCLUDED_NAME_PARTS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    if let Some(tag) = entry.get("pipeline_tag").and_then(Value::as_str) {
        let t = tag.to_ascii_lowercase();
        if !matches!(
            t.as_str(),
            "text-generation" | "conversational" | "image-text-to-text" | ""
        ) {
            return true;
        }
    }
    false
}

fn detect_quant_tag(filename: &str) -> Option<String> {
    let upper = filename.to_ascii_uppercase();
    if upper.contains("MMPROJ") || !upper.ends_with(".GGUF") {
        return None;
    }
    const KNOWN_QUANTS: &[&str] = &[
        "UD-Q4_K_XL",
        "UD-Q4_K_M",
        "UD-Q5_K_XL",
        "UD-IQ3_S",
        "UD-IQ2_XS",
        "UD-IQ2_XXS",
        "Q4_K_M",
        "Q4_K_S",
        "Q5_K_M",
        "Q5_K_S",
        "Q6_K",
        "Q8_0",
        "Q3_K_M",
        "Q3_K_S",
        "Q2_K",
        "IQ4_XS",
        "IQ4_NL",
        "IQ3_M",
        "IQ3_XS",
        "IQ2_XS",
    ];
    KNOWN_QUANTS
        .iter()
        .find(|q| upper.contains(*q))
        .map(|q| (*q).to_string())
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
        return (b.max(0.1), active, moe);
    }

    for token in repo_id.to_ascii_uppercase().split(['-', '_', '/']) {
        if let Some(num) = token.strip_suffix('B')
            && let Ok(val) = num.parse::<f32>()
            && val > 0.05
            && val < 1000.0
        {
            return (val, active, moe);
        }
    }
    (7.0, active, moe)
}

fn infer_family_and_reasoning(entry: &Value, repo_id: &str) -> (String, String) {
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
    let arch = entry
        .pointer("/gguf/architecture")
        .and_then(Value::as_str)
        .unwrap_or("gguf")
        .to_ascii_lowercase();
    let fmt = if lower.contains("r1") || lower.contains("think") || lower.contains("qwq") {
        "think_tag"
    } else {
        "none"
    };
    (arch, fmt.to_string())
}

fn estimate_quant_gb(param_count_b: f32, quant: &str) -> f32 {
    let bpw = if quant.contains("IQ2") || quant.contains("Q2") {
        2.9
    } else if quant.contains("IQ3") || quant.contains("Q3") {
        3.7
    } else if quant.contains("Q5") {
        5.6
    } else if quant.contains("Q6") {
        6.6
    } else if quant.contains("Q8") {
        8.5
    } else {
        4.8
    };
    ((param_count_b * bpw) / 8.0 * 1.08).max(0.1)
}

fn parse_quant_map(entry: &Value, param_count_b: f32) -> BTreeMap<String, f32> {
    let mut quants = BTreeMap::new();
    if let Some(siblings) = entry.get("siblings").and_then(Value::as_array) {
        for sib in siblings {
            let Some(fname) = sib.get("rfilename").and_then(Value::as_str) else {
                continue;
            };
            let Some(quant) = detect_quant_tag(fname) else {
                continue;
            };
            let size_bytes = sib
                .get("size")
                .and_then(Value::as_u64)
                .or_else(|| sib.pointer("/lfs/size").and_then(Value::as_u64))
                .unwrap_or(0);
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
        quants.insert(
            "Q4_K_M".to_string(),
            estimate_quant_gb(param_count_b, "Q4_K_M"),
        );
    }
    quants
}

/// Auto-select the best quantization from `quants` for `hw`.
pub fn auto_select_quant(
    quants: &BTreeMap<String, f32>,
    hw: &HardwareProfile,
    topology: ModelTopology,
) -> Option<(String, f32)> {
    let tight_ram = topology == ModelTopology::Moe && (hw.vram_gb + hw.ram_gb) < 28.0;
    let priority = if tight_ram {
        QUANT_PRIORITY_TIGHT_MOE
    } else {
        QUANT_PRIORITY_STANDARD
    };
    for &wanted in priority {
        if let Some((k, &size)) = quants.iter().find(|(k, _)| k.eq_ignore_ascii_case(wanted))
            && size + super::ranker::DISK_SAFETY_BUFFER_GB <= hw.free_disk_gb
        {
            return Some((k.clone(), size));
        }
    }
    quants
        .iter()
        .filter(|(_, size)| **size + super::ranker::DISK_SAFETY_BUFFER_GB <= hw.free_disk_gb)
        .min_by(|a, b| a.1.total_cmp(b.1))
        .map(|(k, v)| (k.clone(), *v))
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
    let quant_sizes_gb = parse_quant_map(entry, param_count_b);
    let (family, reasoning_format) = infer_family_and_reasoning(entry, repo_id);
    let downloads = entry.get("downloads").and_then(Value::as_u64).unwrap_or(0);
    let likes = entry.get("likes").and_then(Value::as_u64).unwrap_or(0);
    let trending = entry
        .get("trendingScore")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let adopt = adoption_score(trending, downloads, likes);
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
        reason = "Heuristic benchmark score is bounded in 45..=90"
    )]
    let base_quality = (55.0 + (adopt / 6.0).min(30.0)) as f32;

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
        source: Some("hf_discovery".to_string()),
    })
}

/// Parse an HF Hub `/api/models` JSON array into deduplicated, adoption-sorted `ModelRecord`s.
pub fn parse_hf_models_json(payload: &Value) -> Vec<ModelRecord> {
    let Some(arr) = payload.as_array() else {
        return Vec::new();
    };
    let mut by_id: HashMap<String, ModelRecord> = HashMap::new();
    for item in arr {
        if let Some(rec) = parse_single_hf_repo(item) {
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
