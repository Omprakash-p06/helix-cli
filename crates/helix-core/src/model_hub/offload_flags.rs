//! Runtime CLI flag compilation and `--help` compatibility stripping for `llama-server`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::catalog::data_dir;
use super::offload::{
    BackendPreference, KvQuant, LoadMode, ModelSpec, MoeOffloadMode, OffloadConfig, OffloadPreset,
};
use super::profiler::HardwareProfile;

/// Persisted global default + per-model offload overrides (`offload_config.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OffloadStore {
    pub default: OffloadConfig,
    #[serde(default)]
    pub per_model: BTreeMap<String, OffloadConfig>,
}

impl OffloadStore {
    /// Default config file path under `~/.local/share/helix/offload_config.json`.
    pub fn default_path() -> PathBuf {
        data_dir().join("offload_config.json")
    }

    /// Load store from `path` (returning defaults if absent or unreadable).
    pub fn load_from(path: &std::path::Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Load from default path.
    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    /// Save atomically to `path`.
    pub fn save_to(&self, path: &std::path::Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Save to default path.
    pub fn save(&self) -> anyhow::Result<()> {
        self.save_to(&Self::default_path())
    }

    /// Resolve effective config for `model_id`.
    pub fn config_for(&self, model_id: &str) -> OffloadConfig {
        self.per_model
            .get(model_id)
            .cloned()
            .unwrap_or_else(|| self.default.clone())
    }
}

/// Compile verified runtime flags from an `OffloadConfig` and computed tier split.
pub(crate) fn compile_offload_args(
    hw: &HardwareProfile,
    model: &ModelSpec,
    cfg: &OffloadConfig,
    effective_preset: OffloadPreset,
    backend: BackendPreference,
    ssd_mib: u32,
) -> Vec<String> {
    if backend == BackendPreference::Magnitude {
        return vec![
            "serve".to_string(),
            "--model".to_string(),
            model.repo_id.clone(),
        ];
    }

    let mut args = vec!["-fa".to_string(), "on".to_string()];

    if cfg.kv_cache_quant != KvQuant::F16 {
        let kv = cfg.kv_cache_quant.as_flag().to_string();
        args.push("-ctk".to_string());
        args.push(kv.clone());
        args.push("-ctv".to_string());
        args.push(kv);
    }

    let ngl = cfg.gpu_layers.unwrap_or(99);
    args.push("-ngl".to_string());
    args.push(ngl.to_string());

    if cfg.vram_margin_mib > 0 {
        args.push("-fitt".to_string());
        args.push(cfg.vram_margin_mib.to_string());
    }

    let uses_ram_or_ssd = matches!(
        effective_preset,
        OffloadPreset::GpuRam | OffloadPreset::GpuRamSsd
    );

    if model.is_moe && uses_ram_or_ssd {
        let emit_ple_ot =
            cfg.offload_ple_tables && model.has_ple_or_engram && hw.vram_gb < model.size_gb;

        if emit_ple_ot {
            args.push("-ot".to_string());
            args.push("per_layer_token_embd=CPU".to_string());
        }

        match cfg.moe_offload {
            MoeOffloadMode::AutoFit => {
                // llama.cpp #35042 guard: when a non-expert `-ot` (such as PLE) is active,
                // ALWAYS pair `--moe-cache-fit` with explicit `-cmoe` so VRAM cannot OOM.
                args.push("-cmoe".to_string());
                args.push("--moe-cache-fit".to_string());
            }
            MoeOffloadMode::AllCpuMoe => {
                args.push("-cmoe".to_string());
            }
            MoeOffloadMode::CpuMoeLayers(n) => {
                args.push("--n-cpu-moe".to_string());
                args.push(n.to_string());
                if emit_ple_ot {
                    args.push("--moe-cache-fit".to_string());
                }
            }
            MoeOffloadMode::Disabled => {
                if emit_ple_ot {
                    args.push("-cmoe".to_string());
                }
            }
        }

        if let Some(cache_mib) = cfg.moe_cache_mib {
            args.push("--moe-cache-mib".to_string());
            args.push(cache_mib.to_string());
            let share = cfg.moe_cache_cpu_share.clamp(0.0, 1.0);
            args.push("--moe-cache-cpu-share".to_string());
            args.push(format!("{share:.2}"));
        }
    } else if !model.is_moe
        && effective_preset == OffloadPreset::GpuRam
        && let Some(ffn) = cfg.dense_cpu_ffn_layers
    {
        args.push("--n-cpu-ffn".to_string());
        args.push(ffn.to_string());
    }

    let resolved_load_mode = match cfg.load_mode {
        LoadMode::Auto if ssd_mib > 0 && model.is_moe => LoadMode::DirectIo,
        LoadMode::Auto => LoadMode::Mmap,
        explicit => explicit,
    };
    let lm_token = match resolved_load_mode {
        LoadMode::Mmap | LoadMode::Auto => "mmap",
        LoadMode::DirectIo => "dio",
        LoadMode::Mlock => "mlock",
        LoadMode::None => "none",
    };
    args.push("-lm".to_string());
    args.push(lm_token.to_string());

    let enable_ssd_cache = cfg.ssd_prompt_cache && (!hw.on_battery || !cfg.battery_ssd_guard);
    if enable_ssd_cache {
        let kv_dir = data_dir().join("kv_cache");
        args.push("-cram".to_string());
        args.push(cfg.cache_ram_mib.to_string());
        args.push("-cdisk".to_string());
        args.push(kv_dir.display().to_string());
        args.push("--cache-disk-min-tokens".to_string());
        args.push("1024".to_string());
    }

    args
}

/// Parsed capability flags supported by an installed `llama-server` binary.
#[derive(Debug, Clone, Default)]
pub struct LlamaFlagSupport {
    pub moe_cache_fit: bool,
    pub moe_cache_mib: bool,
    pub load_mode_dio: bool,
    pub cache_disk: bool,
    pub n_cpu_ffn: bool,
    pub cmoe: bool,
    pub fitt: bool,
}

impl LlamaFlagSupport {
    /// Parse capability support directly from `llama-server --help` output.
    pub fn from_help_text(help: &str) -> Self {
        Self {
            moe_cache_fit: help.contains("--moe-cache-fit"),
            moe_cache_mib: help.contains("--moe-cache-mib"),
            load_mode_dio: help.contains("-lm") || help.contains("--load-mode"),
            cache_disk: help.contains("-cdisk") || help.contains("--cache-disk"),
            n_cpu_ffn: help.contains("--n-cpu-ffn"),
            cmoe: help.contains("-cmoe") || help.contains("--cpu-moe"),
            fitt: help.contains("-fitt") || help.contains("--fit-target"),
        }
    }

    /// Strip any newer offload flags unsupported by the installed `llama-server` binary.
    /// Returns `(filtered_args, stripped_flags)`.
    pub fn filter_args(&self, args: &[String]) -> (Vec<String>, Vec<String>) {
        let mut kept = Vec::with_capacity(args.len());
        let mut stripped = Vec::new();
        let mut i = 0usize;

        while i < args.len() {
            let flag = args[i].as_str();
            let (unsupported, takes_val) = match flag {
                "--moe-cache-fit" => (!self.moe_cache_fit, false),
                "--moe-cache-mib" | "--moe-cache-cpu-share" => (!self.moe_cache_mib, true),
                "-lm" => (!self.load_mode_dio, true),
                "-cdisk" | "--cache-disk-min-tokens" => (!self.cache_disk, true),
                "--n-cpu-ffn" => (!self.n_cpu_ffn, true),
                "-cmoe" => (!self.cmoe, false),
                "--n-cpu-moe" => (!self.cmoe, true),
                "-fitt" => (!self.fitt, true),
                _ => (false, false),
            };
            if unsupported {
                stripped.push(flag.to_string());
                i += if takes_val { 2 } else { 1 };
                continue;
            }
            kept.push(args[i].clone());
            i += 1;
        }

        (kept, stripped)
    }
}
