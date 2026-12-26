//! 3-tier VRAM -> RAM -> NVMe SSD offload configuration and planner.

use serde::{Deserialize, Serialize};

pub use super::offload_flags::OffloadStore;
use super::offload_flags::compile_offload_args;
pub use super::offload_types::{
    BackendPreference, KvQuant, LoadMode, MagnitudeAvailability, ModelSpec, MoeOffloadMode,
    OffloadPreset,
};
use super::profiler::{HardwareProfile, StorageClass};
use super::ranker::DISK_SAFETY_BUFFER_GB;

/// Serializable per-model or global 3-tier offload configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OffloadConfig {
    pub preset: OffloadPreset,
    pub preferred_backend: BackendPreference,
    pub vram_margin_mib: u32,
    pub ram_budget_mib: Option<u32>,
    pub gpu_layers: Option<u32>,
    pub moe_offload: MoeOffloadMode,
    pub moe_cache_mib: Option<u32>,
    pub moe_cache_cpu_share: f32,
    pub dense_cpu_ffn_layers: Option<u32>,
    pub offload_ple_tables: bool,
    pub load_mode: LoadMode,
    pub kv_cache_quant: KvQuant,
    pub ssd_prompt_cache: bool,
    pub cache_ram_mib: u32,
    pub battery_ssd_guard: bool,
}

impl Default for OffloadConfig {
    fn default() -> Self {
        Self {
            preset: OffloadPreset::Auto,
            preferred_backend: BackendPreference::Auto,
            vram_margin_mib: 1024,
            ram_budget_mib: None,
            gpu_layers: None,
            moe_offload: MoeOffloadMode::AutoFit,
            moe_cache_mib: None,
            moe_cache_cpu_share: 0.0,
            dense_cpu_ffn_layers: None,
            offload_ple_tables: true,
            load_mode: LoadMode::Auto,
            kv_cache_quant: KvQuant::Q8_0,
            ssd_prompt_cache: true,
            cache_ram_mib: 4096,
            battery_ssd_guard: true,
        }
    }
}

/// Non-fatal hardware or safety advisory produced by the offload planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", content = "detail", rename_all = "snake_case")]
pub enum OffloadWarning {
    SlowSataStorage(String),
    BatterySsdDrain(String),
    LowFreeDisk(String),
    VramOvercommit(String),
    UnsupportedFlagsStripped(Vec<String>),
}

impl OffloadWarning {
    /// Human-readable one-line summary for UI banners and CLI output.
    pub fn message(&self) -> String {
        match self {
            Self::SlowSataStorage(m)
            | Self::BatterySsdDrain(m)
            | Self::LowFreeDisk(m)
            | Self::VramOvercommit(m) => m.clone(),
            Self::UnsupportedFlagsStripped(flags) => {
                format!(
                    "Installed llama-server predates flags (stripped): {}",
                    flags.join(", ")
                )
            }
        }
    }
}

/// Computed 3-tier memory/storage split, backend choice, warnings, and CLI flags.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffloadPlan {
    pub vram_mib: u32,
    pub ram_mib: u32,
    pub ssd_mib: u32,
    pub active_backend: BackendPreference,
    pub effective_preset: OffloadPreset,
    pub storage_class: StorageClass,
    pub estimated_tok_s: f32,
    pub warnings: Vec<OffloadWarning>,
    pub cli_args: Vec<String>,
    pub preview_command: String,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Hardware memory GiB values are positive and well within u32 MiB range"
)]
fn gb_to_mib(gb: f32) -> u32 {
    (gb.max(0.0) * 1024.0).round() as u32
}

/// Compute an exact 3-tier VRAM / RAM / SSD allocation plan and runtime CLI arguments.
pub fn compute_offload_plan(
    hw: &HardwareProfile,
    model: &ModelSpec,
    cfg: &OffloadConfig,
    storage: StorageClass,
    magnitude: MagnitudeAvailability,
) -> OffloadPlan {
    let model_mib = gb_to_mib(model.size_gb);
    let total_vram_mib = gb_to_mib(hw.vram_gb);
    let total_ram_mib = gb_to_mib(hw.ram_gb);

    let kv_mib = match cfg.kv_cache_quant {
        KvQuant::F16 => 768,
        KvQuant::Q8_0 => 448,
        KvQuant::Q4_0 => 256,
    };
    let usable_vram = total_vram_mib.saturating_sub(cfg.vram_margin_mib.min(total_vram_mib / 2));
    let usable_ram = cfg
        .ram_budget_mib
        .unwrap_or_else(|| total_ram_mib.saturating_sub(4096));

    let effective_preset = match cfg.preset {
        OffloadPreset::Auto => {
            if model_mib + kv_mib <= usable_vram {
                OffloadPreset::GpuOnly
            } else if model_mib + kv_mib <= usable_vram.saturating_add(usable_ram) {
                OffloadPreset::GpuRam
            } else {
                OffloadPreset::GpuRamSsd
            }
        }
        explicit => explicit,
    };

    let mut warnings = Vec::new();
    if model.size_gb + DISK_SAFETY_BUFFER_GB > hw.free_disk_gb {
        warnings.push(OffloadWarning::LowFreeDisk(format!(
            "Free disk ({:.1} GB) is below model size ({:.1} GB) + 5.0 GB safety buffer.",
            hw.free_disk_gb, model.size_gb
        )));
    }

    let (vram_mib, ram_mib, ssd_mib) = match effective_preset {
        OffloadPreset::GpuOnly => {
            if model_mib + kv_mib > total_vram_mib {
                warnings.push(OffloadWarning::VramOvercommit(format!(
                    "GPU Only requested, but model + KV ({} MiB) exceeds VRAM ({} MiB).",
                    model_mib + kv_mib,
                    total_vram_mib
                )));
            }
            (model_mib + kv_mib, 0, 0)
        }
        OffloadPreset::GpuRam => {
            let vram_used = usable_vram.min(model_mib + kv_mib);
            let ram_used = (model_mib + kv_mib).saturating_sub(vram_used);
            (vram_used, ram_used, 0)
        }
        OffloadPreset::GpuRamSsd | OffloadPreset::Auto => {
            let vram_used = usable_vram.min(model_mib + kv_mib);
            let rem_after_vram = (model_mib + kv_mib).saturating_sub(vram_used);
            let ram_used = usable_ram.min(rem_after_vram);
            let ssd_used = rem_after_vram.saturating_sub(ram_used);
            (vram_used, ram_used, ssd_used)
        }
    };

    let exceeds_vram_and_ram = model_mib + kv_mib > usable_vram.saturating_add(usable_ram);
    let active_backend = match cfg.preferred_backend {
        BackendPreference::Auto => {
            if matches!(cfg.preset, OffloadPreset::Auto | OffloadPreset::GpuRamSsd)
                && exceeds_vram_and_ram
                && magnitude == MagnitudeAvailability::Installed
            {
                BackendPreference::Magnitude
            } else {
                BackendPreference::LlamaCpp
            }
        }
        other => other,
    };

    if ssd_mib > 0 {
        if storage == StorageClass::SataOrSlow {
            warnings.push(OffloadWarning::SlowSataStorage(
                "Detected SATA/slow storage (<1000 MB/s): SSD expert streaming will be noticeably slower.".to_string(),
            ));
        }
        if hw.on_battery && cfg.battery_ssd_guard {
            warnings.push(OffloadWarning::BatterySsdDrain(
                "Running on battery with SSD streaming enabled: high NVMe power draw (Battery SSD Guard active).".to_string(),
            ));
        }
    }

    let active_b = model
        .active_params_b
        .unwrap_or(model.param_count_b)
        .max(0.5);
    let tier_factor = if ssd_mib > 0 {
        if active_backend == BackendPreference::Magnitude {
            0.85
        } else {
            0.6
        }
    } else if ram_mib > 0 {
        if model.is_moe { 1.45 } else { 1.1 }
    } else {
        3.2
    };
    let estimated_tok_s = ((180.0 / active_b) * tier_factor).min(160.0);

    let cli_args = compile_offload_args(hw, model, cfg, effective_preset, active_backend, ssd_mib);
    let bin = match active_backend {
        BackendPreference::Magnitude => "magnitude",
        BackendPreference::Oktin => "oktin",
        BackendPreference::LlamaCpp | BackendPreference::Auto => "llama-server",
    };
    let preview_command = format!("{bin} {}", cli_args.join(" "));

    OffloadPlan {
        vram_mib,
        ram_mib,
        ssd_mib,
        active_backend,
        effective_preset,
        storage_class: storage,
        estimated_tok_s,
        warnings,
        cli_args,
        preview_command,
    }
}
