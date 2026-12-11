//! §9: SSD-offloaded MoE models are penalized on battery power.

use helix_core::model_hub::{HardwareProfile, ModelCandidate, rank_models};

fn battery_hardware() -> HardwareProfile {
    HardwareProfile {
        cpu_cores: 8,
        ram_gb: 32.0,
        vram_gb: 0.0,
        free_disk_gb: 100.0,
        on_battery: true,
    }
}

fn ac_hardware() -> HardwareProfile {
    HardwareProfile {
        on_battery: false,
        ..battery_hardware()
    }
}

fn candidate(repo_id: &str, size_gb: f32) -> ModelCandidate {
    ModelCandidate {
        repo_id: repo_id.to_string(),
        size_gb,
        est_tok_per_sec: 40.0,
        coding_score: 70.0,
        math_score: 60.0,
        requires_ssd_offload: false,
    }
}

fn ssd_moe_candidate(repo_id: &str, size_gb: f32) -> ModelCandidate {
    ModelCandidate {
        requires_ssd_offload: true,
        ..candidate(repo_id, size_gb)
    }
}

#[test]
fn battery_penalty_ranks_dense_model_above_equal_score_moe() {
    let ranked = rank_models(
        &battery_hardware(),
        &[
            candidate("dense/8b", 5.0),
            ssd_moe_candidate("moe/35b", 18.0),
        ],
    );

    assert_eq!(ranked.len(), 2);
    assert_eq!(
        ranked[0].0, "dense/8b",
        "the 0.60x battery penalty must demote the SSD-offloaded MoE"
    );
}

#[test]
fn on_ac_power_equal_scores_keep_both_candidates() {
    let ranked = rank_models(
        &ac_hardware(),
        &[
            candidate("dense/8b", 5.0),
            ssd_moe_candidate("moe/35b", 18.0),
        ],
    );

    assert_eq!(ranked.len(), 2);
    assert!(
        (ranked[0].1 - ranked[1].1).abs() < f32::EPSILON,
        "without the battery penalty equal candidates must tie"
    );
}
