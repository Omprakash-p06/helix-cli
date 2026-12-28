//! Offline unit tests for the 3-tier VRAM / RAM / NVMe SSD offload planner and flag compiler.

use helix_core::model_hub::{
    BackendPreference, HardwareProfile, KvQuant, LlamaFlagSupport, LoadMode, MagnitudeAvailability,
    ModelSpec, MoeOffloadMode, OffloadConfig, OffloadPreset, OffloadStore, OffloadWarning,
    StorageClass, compute_offload_plan,
};
use tempfile::tempdir;

fn laptop_4gb_24gb() -> HardwareProfile {
    HardwareProfile {
        cpu_cores: 8,
        ram_gb: 24.0,
        vram_gb: 4.0,
        free_disk_gb: 39.0,
        on_battery: false,
    }
}

#[test]
fn auto_selects_gpu_only_vs_gpu_ram_vs_gpu_ram_ssd_on_4gb_vram_24gb_ram() {
    let hw = laptop_4gb_24gb();
    let cfg = OffloadConfig::default();

    let small = ModelSpec {
        repo_id: "unsloth/Qwen3.5-4B-GGUF".into(),
        quant: "UD-Q4_K_XL".into(),
        size_gb: 2.5,
        param_count_b: 4.0,
        active_params_b: None,
        is_moe: false,
        has_ple_or_engram: false,
        context_length: 262_144,
    };
    let p_small = compute_offload_plan(
        &hw,
        &small,
        &cfg,
        StorageClass::NvmePcie4Plus,
        MagnitudeAvailability::NotInstalled,
    );
    assert_eq!(p_small.effective_preset, OffloadPreset::GpuOnly);
    assert_eq!(p_small.ram_mib, 0);
    assert_eq!(p_small.ssd_mib, 0);
    assert!(p_small.cli_args.windows(2).any(|w| w == ["-fa", "on"]));
    assert!(p_small.cli_args.windows(2).any(|w| w == ["-ctk", "q8_0"]));

    let mid_moe = ModelSpec {
        repo_id: "unsloth/gemma-4-26B-A4B-it-GGUF".into(),
        quant: "Q4_K_M".into(),
        size_gb: 15.8,
        param_count_b: 26.0,
        active_params_b: Some(4.0),
        is_moe: true,
        has_ple_or_engram: false,
        context_length: 262_144,
    };
    let p_mid = compute_offload_plan(
        &hw,
        &mid_moe,
        &cfg,
        StorageClass::NvmePcie4Plus,
        MagnitudeAvailability::NotInstalled,
    );
    assert_eq!(p_mid.effective_preset, OffloadPreset::GpuRam);
    assert!(p_mid.vram_mib > 0 && p_mid.ram_mib > 0);
    assert_eq!(p_mid.ssd_mib, 0);

    let big_moe = ModelSpec {
        repo_id: "unsloth/Qwen4-35B-A3B-GGUF".into(),
        quant: "UD-Q4_K_M".into(),
        size_gb: 25.0,
        param_count_b: 35.0,
        active_params_b: Some(3.0),
        is_moe: true,
        has_ple_or_engram: true,
        context_length: 262_144,
    };
    let p_big_mag = compute_offload_plan(
        &hw,
        &big_moe,
        &cfg,
        StorageClass::NvmePcie4Plus,
        MagnitudeAvailability::Installed,
    );
    assert_eq!(p_big_mag.effective_preset, OffloadPreset::GpuRamSsd);
    assert!(p_big_mag.ssd_mib > 0);
    assert_eq!(p_big_mag.active_backend, BackendPreference::Magnitude);

    let p_big_llama = compute_offload_plan(
        &hw,
        &big_moe,
        &cfg,
        StorageClass::NvmePcie4Plus,
        MagnitudeAvailability::NotInstalled,
    );
    assert_eq!(p_big_llama.active_backend, BackendPreference::LlamaCpp);
    assert!(p_big_llama.cli_args.contains(&"-cmoe".to_string()));
    assert!(p_big_llama.cli_args.windows(2).any(|w| w == ["-lm", "dio"]));
}

#[test]
fn enforces_llamacpp_35042_ot_plus_cmoe_oom_guard_and_strips_old_flags() {
    let hw = laptop_4gb_24gb();
    let model = ModelSpec {
        repo_id: "unsloth/Qwen4-35B-A3B-GGUF".into(),
        quant: "UD-Q4_K_M".into(),
        size_gb: 25.0,
        param_count_b: 35.0,
        active_params_b: Some(3.0),
        is_moe: true,
        has_ple_or_engram: true,
        context_length: 262_144,
    };
    let cfg = OffloadConfig {
        preset: OffloadPreset::GpuRamSsd,
        moe_offload: MoeOffloadMode::AutoFit,
        moe_cache_mib: Some(2048),
        moe_cache_cpu_share: 0.25,
        offload_ple_tables: true,
        kv_cache_quant: KvQuant::Q4_0,
        load_mode: LoadMode::DirectIo,
        ..Default::default()
    };

    let plan = compute_offload_plan(
        &hw,
        &model,
        &cfg,
        StorageClass::NvmePcie4Plus,
        MagnitudeAvailability::NotInstalled,
    );
    assert!(
        plan.cli_args
            .windows(2)
            .any(|w| w == ["-ot", "per_layer_token_embd=CPU"])
    );
    assert!(plan.cli_args.contains(&"-cmoe".to_string()));
    assert!(plan.cli_args.contains(&"--moe-cache-fit".to_string()));
    assert!(
        plan.cli_args
            .windows(2)
            .any(|w| w == ["--moe-cache-mib", "2048"])
    );
    assert!(
        plan.cli_args
            .windows(2)
            .any(|w| w == ["--moe-cache-cpu-share", "0.25"])
    );
    assert!(plan.cli_args.windows(2).any(|w| w == ["-ctk", "q4_0"]));

    // Older llama-server --help lacks --moe-cache-fit, -lm, -cdisk, --moe-cache-mib
    let old_help = "usage: llama-server -m MODEL -ngl N -fa on -ctk TYPE -ctv TYPE -ot EXPR";
    let support = LlamaFlagSupport::from_help_text(old_help);
    let (filtered, stripped) = support.filter_args(&plan.cli_args);
    assert!(!filtered.contains(&"--moe-cache-fit".to_string()));
    assert!(!filtered.contains(&"-lm".to_string()));
    assert!(!filtered.contains(&"-cdisk".to_string()));
    assert!(stripped.contains(&"--moe-cache-fit".to_string()));
    assert!(filtered.windows(2).any(|w| w == ["-fa", "on"]));
}

#[test]
fn emits_battery_and_sata_warnings_and_persists_offload_store() -> anyhow::Result<()> {
    let hw = HardwareProfile {
        on_battery: true,
        free_disk_gb: 20.0,
        ..laptop_4gb_24gb()
    };
    let big = ModelSpec {
        repo_id: "unsloth/Qwen4-35B-A3B-GGUF".into(),
        quant: "UD-Q4_K_M".into(),
        size_gb: 25.0,
        param_count_b: 35.0,
        active_params_b: Some(3.0),
        is_moe: true,
        has_ple_or_engram: true,
        context_length: 262_144,
    };
    let plan = compute_offload_plan(
        &hw,
        &big,
        &OffloadConfig::default(),
        StorageClass::SataOrSlow,
        MagnitudeAvailability::NotInstalled,
    );
    assert!(
        plan.warnings
            .iter()
            .any(|w| matches!(w, OffloadWarning::SlowSataStorage(_)))
    );
    assert!(
        plan.warnings
            .iter()
            .any(|w| matches!(w, OffloadWarning::BatterySsdDrain(_)))
    );
    assert!(
        plan.warnings
            .iter()
            .any(|w| matches!(w, OffloadWarning::LowFreeDisk(_)))
    );

    let dir = tempdir()?;
    let path = dir.path().join("offload_config.json");
    let mut store = OffloadStore::default();
    let custom = OffloadConfig {
        preset: OffloadPreset::GpuRamSsd,
        kv_cache_quant: KvQuant::Q4_0,
        ..Default::default()
    };
    store
        .per_model
        .insert("unsloth/Qwen4-35B-A3B-GGUF".into(), custom.clone());
    store.save_to(&path)?;

    let loaded = OffloadStore::load_from(&path);
    assert_eq!(loaded.config_for("unsloth/Qwen4-35B-A3B-GGUF"), custom);
    Ok(())
}
