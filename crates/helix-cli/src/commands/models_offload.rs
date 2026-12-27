//! `helix-agent models offload show | set | reset` handlers.

use std::path::Path;

use anyhow::{Context, Result};
use helix_core::model_hub::governor::HardwareGovernor;
use helix_core::model_hub::{
    BackendPreference, KvQuant, LoadMode, MagnitudeAvailability, ModelSpec, MoeOffloadMode,
    OffloadConfig, OffloadPreset, OffloadStore, compute_offload_plan, detect_storage_class,
    select_quant,
};
use serde_json::json;

use crate::cli_parity_args::{OffloadAction, OffloadArgs, OffloadSetArgs, parse_on_off};

use super::models::{Output, load_catalog};

/// Dispatch `helix-agent models offload`.
pub(super) fn run(args: OffloadArgs, output: Output) -> Result<()> {
    let path = OffloadStore::default_path();
    run_with_path(args, &path, output)
}

/// Testable entry point operating on an explicit `offload_config.json` path.
pub fn run_with_path(args: OffloadArgs, path: &Path, output: Output) -> Result<()> {
    match args.action {
        OffloadAction::Show { model } => show(model.as_deref(), path, output),
        OffloadAction::Set(set_args) => set(&set_args, path, output),
        OffloadAction::Reset { model } => reset(model.as_deref(), path, output),
    }
}

/// Apply `OffloadSetArgs` onto an `OffloadConfig` in place.
pub fn apply_set_args(cfg: &mut OffloadConfig, args: &OffloadSetArgs) -> Result<()> {
    if let Some(raw) = &args.preset {
        cfg.preset = OffloadPreset::parse(raw)
            .with_context(|| format!("invalid --preset '{raw}'; use auto, gpu, ram, or ssd"))?;
    }
    if let Some(raw) = &args.backend {
        cfg.preferred_backend = BackendPreference::parse(raw).with_context(|| {
            format!("invalid --backend '{raw}'; use auto, llamacpp, magnitude, or oktin")
        })?;
    }
    if let Some(margin) = args.vram_margin_mib {
        cfg.vram_margin_mib = margin;
    }
    if let Some(layers) = args.gpu_layers {
        cfg.gpu_layers = Some(layers);
    }
    if let Some(raw) = &args.moe_mode {
        cfg.moe_offload = MoeOffloadMode::parse(raw).with_context(|| {
            format!("invalid --moe-mode '{raw}'; use autofit, cmoe, layers:N, or off")
        })?;
    }
    if let Some(mib) = args.moe_cache_mib {
        cfg.moe_cache_mib = Some(mib);
    }
    if let Some(raw) = &args.load_mode {
        cfg.load_mode = LoadMode::parse(raw)
            .with_context(|| format!("invalid --load-mode '{raw}'; use auto, mmap, dio, mlock"))?;
    }
    if let Some(raw) = &args.kv_quant {
        cfg.kv_cache_quant = KvQuant::parse(raw)
            .with_context(|| format!("invalid --kv-quant '{raw}'; use q8_0, q4_0, or f16"))?;
    }
    if let Some(raw) = &args.ssd_cache {
        cfg.ssd_prompt_cache = parse_on_off(raw)
            .with_context(|| format!("invalid --ssd-cache '{raw}'; use on or off"))?;
    }
    if let Some(raw) = &args.ple_offload {
        cfg.offload_ple_tables = parse_on_off(raw)
            .with_context(|| format!("invalid --ple-offload '{raw}'; use on or off"))?;
    }
    if let Some(raw) = &args.battery_guard {
        cfg.battery_ssd_guard = parse_on_off(raw)
            .with_context(|| format!("invalid --battery-guard '{raw}'; use on or off"))?;
    }
    Ok(())
}

fn show(model: Option<&str>, path: &Path, output: Output) -> Result<()> {
    let store = OffloadStore::load_from(path);
    let cfg = match model {
        Some(m) => store.config_for(m),
        None => store.default,
    };
    let hw = HardwareGovernor::probe().ranking_profile();
    let storage = detect_storage_class();
    let mag =
        if helix_core::runtime::find_runtime_binary(helix_core::runtime::MAGNITUDE_BIN).is_some() {
            MagnitudeAvailability::Installed
        } else {
            MagnitudeAvailability::NotInstalled
        };
    let spec = resolve_sample_spec(model, &hw);
    let plan = compute_offload_plan(&hw, &spec, &cfg, storage, mag);

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "path": path,
                "model": model,
                "config": cfg,
                "hardware": hw,
                "storage_class": storage,
                "plan": plan,
            }))?
        );
        return Ok(());
    }

    println!("Config path:   {}", path.display());
    println!("Scope:         {}", model.unwrap_or("global default"));
    println!("Preset:        {}", cfg.preset.label());
    println!("Backend:       {}", cfg.preferred_backend.label());
    println!("VRAM margin:   {} MiB", cfg.vram_margin_mib);
    println!(
        "GPU layers:    {}",
        cfg.gpu_layers
            .map_or_else(|| "auto".to_string(), |n| n.to_string())
    );
    println!("MoE mode:      {:?}", cfg.moe_offload);
    println!("Load mode:     {}", cfg.load_mode.label());
    println!("KV quant:      {}", cfg.kv_cache_quant.as_flag());
    println!(
        "SSD cache:     {} | PLE offload: {} | Battery guard: {}",
        if cfg.ssd_prompt_cache { "on" } else { "off" },
        if cfg.offload_ple_tables { "on" } else { "off" },
        if cfg.battery_ssd_guard { "on" } else { "off" },
    );
    println!(
        "Hardware:      {:.1} GB VRAM | {:.1} GB RAM | {} | {}",
        hw.vram_gb,
        hw.ram_gb,
        storage.label(),
        if hw.on_battery { "battery" } else { "AC" }
    );
    println!(
        "Computed split ({}): VRAM {} MiB | RAM {} MiB | SSD {} MiB | ~{:.1} tok/s",
        spec.repo_id, plan.vram_mib, plan.ram_mib, plan.ssd_mib, plan.estimated_tok_s
    );
    Ok(())
}

fn set(args: &OffloadSetArgs, path: &Path, output: Output) -> Result<()> {
    let mut store = OffloadStore::load_from(path);
    let target = match &args.model {
        Some(m) => store
            .per_model
            .entry(m.clone())
            .or_insert_with(|| store.default.clone()),
        None => &mut store.default,
    };
    apply_set_args(target, args)?;
    let updated = target.clone();
    store.save_to(path)?;

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "saved": true,
                "path": path,
                "model": args.model,
                "config": updated,
            }))?
        );
    } else {
        println!(
            "Saved offload config ({}) to {}",
            args.model.as_deref().unwrap_or("global default"),
            path.display()
        );
    }
    Ok(())
}

fn reset(model: Option<&str>, path: &Path, output: Output) -> Result<()> {
    let mut store = OffloadStore::load_from(path);
    match model {
        Some(m) => {
            store.per_model.remove(m);
        }
        None => {
            store.default = OffloadConfig::default();
            store.per_model.clear();
        }
    }
    store.save_to(path)?;

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "reset": true,
                "path": path,
                "model": model,
            }))?
        );
    } else {
        println!(
            "Reset offload config ({}) to default Auto in {}",
            model.unwrap_or("global + per-model"),
            path.display()
        );
    }
    Ok(())
}

fn resolve_sample_spec(
    model: Option<&str>,
    hw: &helix_core::model_hub::HardwareProfile,
) -> ModelSpec {
    if let Some(query) = model
        && let Ok(catalog) = load_catalog()
        && let Ok(records) = catalog.list_models()
    {
        let needle = query.to_ascii_lowercase();
        if let Some(rec) = records
            .iter()
            .find(|r| r.repo_id.to_ascii_lowercase().contains(&needle))
        {
            let (q, sz) = select_quant(rec, hw).unwrap_or_else(|| ("Q4_K_M".into(), 4.0));
            return ModelSpec::from_record(rec, q, sz);
        }
    }
    ModelSpec {
        repo_id: model.unwrap_or("reference-4b").to_string(),
        quant: "Q4_K_M".to_string(),
        size_gb: 2.8,
        param_count_b: 4.0,
        active_params_b: None,
        is_moe: false,
        has_ple_or_engram: false,
        context_length: 8192,
    }
}
