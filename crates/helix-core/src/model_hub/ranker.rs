//! Architecture-aware composite ranker: speed, coding, math, fit mode, disk & battery safety.

use serde::{Deserialize, Serialize};

use super::catalog::ModelRecord;
use super::governor::HardwareGovernor;
use super::hf_discovery::{ModelTopology, auto_select_quant};
use super::profiler::HardwareProfile;

/// Hard free-space floor kept on disk after a model download.
pub const DISK_SAFETY_BUFFER_GB: f32 = 5.0;

/// Score penalty for SSD-offloaded MoE models running on battery power.
pub const BATTERY_SSD_PENALTY: f32 = 0.60;

/// Practical working context window capped for `FitMode::FullGpu` planning (at `Q8_0` KV).
pub const DEFAULT_KV_PLAN_CONTEXT: usize = 8192;

/// Estimate practical working KV-cache + runtime scratch headroom (GB) at
/// `min(record.context_length, 8192)` with `Q8_0` KV quantization.
pub fn estimate_kv_headroom_gb(record: &ModelRecord) -> f32 {
    let plan_ctx = record
        .context_length
        .unwrap_or(DEFAULT_KV_PLAN_CONTEXT)
        .min(DEFAULT_KV_PLAN_CONTEXT);
    let active_b = record
        .active_params_b
        .unwrap_or(record.param_count_b)
        .clamp(0.5, 12.0);
    #[expect(
        clippy::cast_precision_loss,
        reason = "Planning context <= 8192 fits losslessly in f32"
    )]
    let ctx_scale = plan_ctx as f32 / DEFAULT_KV_PLAN_CONTEXT as f32;
    (ctx_scale * (0.18 + 0.06 * active_b)).clamp(0.20, 0.75)
}

/// Hardware execution fit mode for a model quantization on the host machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitMode {
    /// Weights + KV headroom fit entirely inside GPU VRAM.
    FullGpu,
    /// Dense weights spill cleanly into system RAM (`vram + usable_ram >= weights + kv`).
    HybridRam,
    /// MoE active weights + KV fit in VRAM while routed experts live in system RAM.
    MoeExpertOffload,
    /// SSD-resident Engram/PLE tables or MoE spill beyond system RAM.
    SsdEngram,
    /// Exceeds available memory/disk envelope.
    TooLarge,
}

impl FitMode {
    /// Compact badge label for CLI tables and the Rune desktop UI.
    pub fn badge(self) -> &'static str {
        match self {
            Self::FullGpu => "GPU",
            Self::HybridRam => "Hybrid",
            Self::MoeExpertOffload => "MoE RAM",
            Self::SsdEngram => "SSD Engram",
            Self::TooLarge => "Too Large",
        }
    }
}

/// Optional GGUF tensor-header confirmation of PLE/Engram offload support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsdOffloadHint {
    CatalogOnly,
    ConfirmedPleOrEngram,
}

/// Minimum weight size (GB) that can reasonably warrant SSD Engram spillover.
const MIN_SSD_ENGRAM_SIZE_GB: f32 = 6.0;

/// Compute usable system RAM available for model weights on `hw`.
fn usable_ram_gb(hw: &HardwareProfile) -> f32 {
    let reserve = if hw.ram_gb > 4.0 { 2.0 } else { 0.5 };
    (hw.ram_gb - reserve).max(0.0).min(hw.ram_gb * 0.72)
}

/// Classify how a model record at `size_gb` fits on `hw`.
pub fn classify_fit_mode(record: &ModelRecord, hw: &HardwareProfile, size_gb: f32) -> FitMode {
    classify_fit_mode_with_hint(record, hw, size_gb, SsdOffloadHint::CatalogOnly)
}

/// Classify fit mode, incorporating optional GGUF tensor hints for PLE/Engram detection.
pub fn classify_fit_mode_with_hint(
    record: &ModelRecord,
    hw: &HardwareProfile,
    size_gb: f32,
    hint: SsdOffloadHint,
) -> FitMode {
    let kv_headroom = estimate_kv_headroom_gb(record);
    let total_mem = hw.vram_gb + usable_ram_gb(hw);

    if hw.vram_gb > 0.0 && size_gb + kv_headroom <= hw.vram_gb {
        return FitMode::FullGpu;
    }

    if record.is_moe() {
        let active_gb = record
            .active_params_b
            .map_or(size_gb * 0.2, |a| (a * 0.65).max(1.2));
        if active_gb + kv_headroom <= hw.vram_gb.max(2.0) && size_gb + kv_headroom <= total_mem {
            return FitMode::MoeExpertOffload;
        }
    }

    if size_gb + kv_headroom <= total_mem {
        return FitMode::HybridRam;
    }

    let ssd_capable = record.supports_ssd_engram || hint == SsdOffloadHint::ConfirmedPleOrEngram;
    if ssd_capable && size_gb >= MIN_SSD_ENGRAM_SIZE_GB {
        return FitMode::SsdEngram;
    }

    FitMode::TooLarge
}

/// A model that has been sized for a specific quantization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCandidate {
    pub repo_id: String,
    pub size_gb: f32,
    pub est_tok_per_sec: f32,
    pub coding_score: f32,
    pub math_score: f32,
    pub requires_ssd_offload: bool,
}

/// A catalog record with a chosen quantization, fit mode, and composite score.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedModel {
    pub repo_id: String,
    pub family: String,
    pub score: f32,
    pub quant: String,
    pub size_gb: f32,
    pub min_vram_gb: f32,
    pub fit_mode: FitMode,
    pub est_tok_per_sec: f32,
    pub requires_ssd_offload: bool,
    pub fits_disk: bool,
}

/// Rank sized candidates: `0.40 * Norm(tok/s) + 0.35 * Coding + 0.25 * Math`.
pub fn rank_models(hw: &HardwareProfile, models: &[ModelCandidate]) -> Vec<(String, f32)> {
    let mut scored: Vec<(String, f32)> = models
        .iter()
        .filter(|model| HardwareGovernor::fits_disk(model.size_gb, hw.free_disk_gb))
        .filter(|model| model.size_gb <= hw.vram_gb + hw.ram_gb || model.requires_ssd_offload)
        .map(|model| {
            let speed_norm = (model.est_tok_per_sec / 100.0).min(1.0) * 100.0;
            let mut score = 0.40 * speed_norm + 0.35 * model.coding_score + 0.25 * model.math_score;
            if HardwareGovernor::battery_warning(hw, model) {
                score *= BATTERY_SSD_PENALTY;
            }
            (model.repo_id.clone(), score)
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

/// Pick the best quantization that fits disk headroom, using hardware-aware quant priority.
pub fn select_quant(record: &ModelRecord, hw: &HardwareProfile) -> Option<(String, f32)> {
    let topology = if record.is_moe() {
        ModelTopology::Moe
    } else {
        ModelTopology::Dense
    };
    auto_select_quant(&record.quant_sizes_gb, hw, topology)
}

/// Estimate tokens/second from `active_params_b` (for MoE/PLE) and fit-mode bandwidth.
pub fn estimate_tok_per_sec(record: &ModelRecord, hw: &HardwareProfile, fit: FitMode) -> f32 {
    let active = record
        .active_params_b
        .unwrap_or(record.param_count_b)
        .max(0.5);
    let bandwidth_factor = match fit {
        FitMode::FullGpu => 3.2,
        FitMode::MoeExpertOffload => 1.5,
        FitMode::HybridRam => 1.15,
        FitMode::SsdEngram => 0.7,
        FitMode::TooLarge => 0.2,
    };
    let gpu_bonus = if hw.vram_gb >= 4.0 { 1.0 } else { 0.8 };
    ((180.0 / active) * bandwidth_factor * gpu_bonus).min(160.0)
}

/// Build a candidate for one catalog record at its best-fitting quantization.
pub fn candidate_from_record(
    record: &ModelRecord,
    hw: &HardwareProfile,
) -> Option<(ModelCandidate, String, FitMode)> {
    let (quant, size_gb) = select_quant(record, hw)?;
    let fit = classify_fit_mode(record, hw, size_gb);
    Some((
        ModelCandidate::for_size_and_fit(record, hw, size_gb, fit),
        quant,
        fit,
    ))
}

/// Check whether a live-discovered model qualifies for promotion into `Recommended`.
pub fn eligible_for_recommended(record: &ModelRecord) -> bool {
    if record.is_smoke_test() || super::hf_quant::is_low_quality_noise_repo(&record.repo_id) {
        return false;
    }
    if record.source.as_deref() != Some("hf_discovery") {
        return true;
    }
    let trusted_org = super::hf_quant::is_trusted_org(&record.repo_id);
    let strong_adoption = record.trending_score.unwrap_or(0.0) >= 60.0;
    trusted_org || strong_adoption
}

/// Compute a bounded recency, trust & adoption boost (`0.0..=18.0`) so fresh, trusted
/// releases naturally rise into `Recommended` alongside older seeds.
pub fn recency_promotion_boost(record: &ModelRecord) -> f32 {
    if !eligible_for_recommended(record) {
        return 0.0;
    }
    let mut boost = if super::hf_quant::is_trusted_org(&record.repo_id) {
        3.0_f32
    } else {
        0.0_f32
    };
    if let Some(adopt) = record.trending_score
        && adopt > 60.0
    {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "Adoption boost is clamped to 0.0..=10.0"
        )]
        let adopt_bonus = ((adopt - 60.0) / 14.0).clamp(0.0, 10.0) as f32;
        boost += adopt_bonus;
    }
    if let Some(modified) = record.last_modified_epoch {
        // 2026-07-01T00:00:00Z baseline; newer releases get up to +5.0 recency boost.
        const BASELINE_2026_MID: u64 = 1_782_864_000;
        if modified > BASELINE_2026_MID {
            let days = (modified - BASELINE_2026_MID) / 86_400;
            let day_bonus = f32::from(u16::try_from(days.min(365)).unwrap_or(365)) / 73.0;
            boost += day_bonus.min(5.0);
        }
    }
    boost.min(18.0)
}

impl ModelCandidate {
    /// Build a candidate directly from a record and explicit weight size.
    pub fn for_size(record: &ModelRecord, hw: &HardwareProfile, size_gb: f32) -> Self {
        let fit = classify_fit_mode(record, hw, size_gb);
        Self::for_size_and_fit(record, hw, size_gb, fit)
    }

    /// Build a candidate with a pre-classified `FitMode`.
    pub fn for_size_and_fit(
        record: &ModelRecord,
        hw: &HardwareProfile,
        size_gb: f32,
        fit: FitMode,
    ) -> Self {
        let requires_ssd_offload = fit == FitMode::SsdEngram;
        Self {
            repo_id: record.repo_id.clone(),
            size_gb,
            est_tok_per_sec: estimate_tok_per_sec(record, hw, fit),
            coding_score: record.coding_score,
            math_score: record.math_score,
            requires_ssd_offload,
        }
    }
}

/// Rank every eligible catalog record (curated, remote manifest, and promoted HF discoveries).
pub fn rank_catalog(hw: &HardwareProfile, records: &[ModelRecord]) -> Vec<RankedModel> {
    let mut eligible: Vec<ModelCandidate> = Vec::new();
    let mut sized: Vec<RankedModel> = Vec::new();

    for record in records {
        if !eligible_for_recommended(record) {
            continue;
        }
        let Some((candidate, quant, fit_mode)) = candidate_from_record(record, hw) else {
            sized.push(RankedModel {
                repo_id: record.repo_id.clone(),
                family: record.family.clone(),
                score: 0.0,
                quant: "n/a".to_string(),
                size_gb: 0.0,
                min_vram_gb: record.min_vram_gb,
                fit_mode: FitMode::TooLarge,
                est_tok_per_sec: 0.0,
                requires_ssd_offload: false,
                fits_disk: false,
            });
            continue;
        };
        let fits_disk = HardwareGovernor::fits_disk(candidate.size_gb, hw.free_disk_gb);
        sized.push(RankedModel {
            repo_id: record.repo_id.clone(),
            family: record.family.clone(),
            score: 0.0,
            quant,
            size_gb: candidate.size_gb,
            min_vram_gb: record.min_vram_gb,
            fit_mode,
            est_tok_per_sec: candidate.est_tok_per_sec,
            requires_ssd_offload: candidate.requires_ssd_offload,
            fits_disk,
        });
        if fit_mode != FitMode::TooLarge {
            eligible.push(candidate);
        }
    }

    let scores = rank_models(hw, &eligible);
    for ranked in &mut sized {
        if let Some((_, score)) = scores.iter().find(|(repo, _)| *repo == ranked.repo_id) {
            let boost = records
                .iter()
                .find(|r| r.repo_id == ranked.repo_id)
                .map_or(0.0, recency_promotion_boost);
            ranked.score = *score + boost;
        }
    }

    sized.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    sized
}
