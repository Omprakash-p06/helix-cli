//! Quantization detection, sizing heuristics, and adoption scoring for HF Hub discovery.

use std::collections::BTreeMap;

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

/// Minimum byte size (250 MB) for a main GGUF weight file in remote HF discovery.
pub const MIN_MODEL_GGUF_BYTES: u64 = 250_000_000;

/// Trusted model publishers and quantizers that receive a discovery ranking bonus.
pub const TRUSTED_RANKING_ORGS: &[&str] = &[
    "unsloth",
    "ggml-org",
    "bartowski",
    "Qwen",
    "google",
    "meta-llama",
    "mistralai",
];

/// Bonus added to adoption score for trusted quantizers/publishers.
pub const TRUSTED_ORG_ADOPTION_BONUS: f64 = 35.0;

const AUXILIARY_GGUF_MARKERS: &[&str] = &[
    "MMPROJ",
    "PROJECTOR",
    "VISION",
    "CLIP",
    "DRAFT",
    "IMATRIX",
    "VOCAB",
];

const LOW_QUALITY_NOISE_TERMS: &[&str] = &[
    "nsfw",
    "heretic",
    "heresy",
    "uncensored",
    "abliterated",
    "erotica",
    "lewd",
];

/// Return `true` if `repo_id` belongs to a trusted quantizer or model publisher.
pub fn is_trusted_org(repo_id: &str) -> bool {
    let Some((org, _)) = repo_id.split_once('/') else {
        return false;
    };
    TRUSTED_RANKING_ORGS
        .iter()
        .any(|trusted| org.eq_ignore_ascii_case(trusted))
}

/// Return `true` if `repo_id` matches obvious NSFW/spam noise terms.
pub fn is_low_quality_noise_repo(repo_id: &str) -> bool {
    let lower = repo_id.to_ascii_lowercase();
    LOW_QUALITY_NOISE_TERMS.iter().any(|t| lower.contains(t))
}

/// Return `true` if the user explicitly typed a noise/uncensored term in their search query.
pub fn query_requests_noise_term(query: &str) -> bool {
    let lower = query.to_ascii_lowercase();
    LOW_QUALITY_NOISE_TERMS.iter().any(|t| lower.contains(t))
}

/// Return `true` if a `.gguf` filename is an auxiliary artifact (mmproj, projector, draft, etc.).
pub fn is_auxiliary_gguf_filename(filename: &str) -> bool {
    let upper = filename.to_ascii_uppercase();
    !upper.ends_with(".GGUF") || AUXILIARY_GGUF_MARKERS.iter().any(|m| upper.contains(m))
}

/// Extract a canonical quantization tag from a main-model `.gguf` filename.
pub(crate) fn detect_quant_tag(filename: &str) -> Option<String> {
    if is_auxiliary_gguf_filename(filename) {
        return None;
    }
    let upper = filename.to_ascii_uppercase();
    KNOWN_QUANTS
        .iter()
        .find(|q| upper.contains(*q))
        .map(|q| (*q).to_string())
}

/// Return `true` if `size_bytes` (when known) is below the 250 MB main-model floor.
pub fn is_tiny_non_model_gguf(size_bytes: u64) -> bool {
    size_bytes > 0 && size_bytes < MIN_MODEL_GGUF_BYTES
}

/// Conservative GGUF file-size estimate when HF API omits `size` metadata.
pub(crate) fn estimate_quant_gb(param_count_b: f32, quant: &str) -> f32 {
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
