//! Composite ranker: speed, coding, math, disk safety, and battery awareness.

use serde::{Deserialize, Serialize};

use super::catalog::ModelRecord;
use super::profiler::HardwareProfile;

/// Hard free-space floor kept on disk after a model download.
pub const DISK_SAFETY_BUFFER_GB: f32 = 5.0;

/// Score penalty for SSD-offloaded MoE models running on battery power.
pub const BATTERY_SSD_PENALTY: f32 = 0.60;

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

/// A catalog record with a chosen quantization and composite score.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedModel {
    pub repo_id: String,
    pub family: String,
    pub score: f32,
    pub quant: String,
    pub size_gb: f32,
    pub min_vram_gb: f32,
    pub requires_ssd_offload: bool,
    pub fits_disk: bool,
}

/// Rank sized candidates: `0.40 * Norm(tok/s) + 0.35 * Coding + 0.25 * Math`.
pub fn rank_models(hw: &HardwareProfile, models: &[ModelCandidate]) -> Vec<(String, f32)> {
    let mut scored: Vec<(String, f32)> = models
        .iter()
        .filter(|model| model.size_gb + DISK_SAFETY_BUFFER_GB <= hw.free_disk_gb)
        .filter(|model| model.size_gb <= hw.vram_gb + hw.ram_gb || model.requires_ssd_offload)
        .map(|model| {
            let speed_norm = (model.est_tok_per_sec / 100.0).min(1.0) * 100.0;
            let mut score = 0.40 * speed_norm + 0.35 * model.coding_score + 0.25 * model.math_score;
            if hw.on_battery && model.requires_ssd_offload {
                score *= BATTERY_SSD_PENALTY;
            }
            (model.repo_id.clone(), score)
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

/// Pick the smallest quantization that the device can hold, preferring quality
/// when several sizes fit.
pub fn select_quant(record: &ModelRecord, budget_gb: f32) -> Option<(String, f32)> {
    record
        .quant_sizes_gb
        .iter()
        .filter(|(_, size_gb)| **size_gb + DISK_SAFETY_BUFFER_GB <= budget_gb)
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(quant, size_gb)| (quant.clone(), *size_gb))
}

/// Estimate tokens/second from active parameter count and GPU availability.
///
/// This is a documented heuristic used only for ordering; `runtime::probe`
/// replaces it with measured `tok/s` once a model has run locally.
pub fn estimate_tok_per_sec(record: &ModelRecord, hw: &HardwareProfile) -> f32 {
    let active = record
        .active_params_b
        .unwrap_or(record.param_count_b)
        .max(0.5);
    let gpu_factor = if hw.vram_gb > 0.0 { 3.0 } else { 1.0 };
    (220.0 / active) * gpu_factor
}

/// Build a candidate for one catalog record at its best-fitting quantization.
pub fn candidate_from_record(
    record: &ModelRecord,
    hw: &HardwareProfile,
) -> Option<(ModelCandidate, String)> {
    let (quant, size_gb) = select_quant(record, hw.free_disk_gb)?;
    let requires_ssd_offload = size_gb > hw.vram_gb + hw.ram_gb;
    let candidate = ModelCandidate {
        repo_id: record.repo_id.clone(),
        size_gb,
        est_tok_per_sec: estimate_tok_per_sec(record, hw),
        coding_score: record.coding_score,
        math_score: record.math_score,
        requires_ssd_offload,
    };
    Some((candidate, quant))
}

/// Rank every catalog record that can be sized for this host.
pub fn rank_catalog(hw: &HardwareProfile, records: &[ModelRecord]) -> Vec<RankedModel> {
    let mut eligible: Vec<(ModelCandidate, String)> = Vec::new();
    let mut sized: Vec<RankedModel> = Vec::new();

    for record in records {
        let Some((candidate, quant)) = candidate_from_record(record, hw) else {
            sized.push(RankedModel {
                repo_id: record.repo_id.clone(),
                family: record.family.clone(),
                score: 0.0,
                quant: "n/a".to_string(),
                size_gb: 0.0,
                min_vram_gb: record.min_vram_gb,
                requires_ssd_offload: false,
                fits_disk: false,
            });
            continue;
        };
        sized.push(RankedModel {
            repo_id: record.repo_id.clone(),
            family: record.family.clone(),
            score: 0.0,
            quant: quant.clone(),
            size_gb: candidate.size_gb,
            min_vram_gb: record.min_vram_gb,
            requires_ssd_offload: candidate.requires_ssd_offload,
            fits_disk: candidate.size_gb + DISK_SAFETY_BUFFER_GB <= hw.free_disk_gb,
        });
        eligible.push((candidate, quant));
    }

    let scores = rank_models(
        hw,
        &eligible.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>(),
    );

    for ranked in &mut sized {
        if let Some((_, score)) = scores.iter().find(|(repo, _)| *repo == ranked.repo_id) {
            ranked.score = *score;
        }
    }

    sized.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    sized
}
