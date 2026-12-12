//! FR-2 / §9: the ranker must keep a hard 5 GB free-disk buffer.

use helix_core::model_hub::{HardwareProfile, ModelCandidate, rank_models};

fn hardware(free_disk_gb: f32) -> HardwareProfile {
    HardwareProfile {
        cpu_cores: 8,
        ram_gb: 32.0,
        vram_gb: 8.0,
        free_disk_gb,
        on_battery: false,
    }
}

fn candidate(repo_id: &str, size_gb: f32) -> ModelCandidate {
    ModelCandidate {
        repo_id: repo_id.to_string(),
        size_gb,
        est_tok_per_sec: 50.0,
        coding_score: 70.0,
        math_score: 60.0,
        requires_ssd_offload: false,
    }
}

#[test]
fn disk_guard_excludes_model_that_would_break_the_buffer() {
    let ranked = rank_models(&hardware(8.0), &[candidate("too/big", 6.0)]);

    assert!(
        ranked.is_empty(),
        "6.0 GB + 5.0 GB buffer exceeds 8.0 GB free; model must be excluded"
    );
}

#[test]
fn disk_guard_keeps_model_that_leaves_five_gb_free() {
    let ranked = rank_models(&hardware(8.0), &[candidate("compact/3b", 3.0)]);

    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].0, "compact/3b");
}
