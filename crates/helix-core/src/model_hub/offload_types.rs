//! Core configuration enums and model specification types for 3-tier offloading.

use serde::{Deserialize, Serialize};

use super::catalog::ModelRecord;

/// High-level tiering preset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OffloadPreset {
    #[default]
    Auto,
    GpuOnly,
    GpuRam,
    GpuRamSsd,
}

impl OffloadPreset {
    /// Parse CLI preset token (`auto`, `gpu`, `ram`, `ssd`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "gpu" | "gpu_only" => Some(Self::GpuOnly),
            "ram" | "gpu_ram" => Some(Self::GpuRam),
            "ssd" | "gpu_ram_ssd" => Some(Self::GpuRamSsd),
            _ => None,
        }
    }

    /// Short display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::GpuOnly => "GPU Only",
            Self::GpuRam => "GPU + RAM",
            Self::GpuRamSsd => "GPU + RAM + SSD",
        }
    }
}

/// Preferred inference runtime backend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendPreference {
    #[default]
    Auto,
    LlamaCpp,
    Magnitude,
    Oktin,
}

impl BackendPreference {
    /// Display name for UI and CLI output.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::LlamaCpp => "llama-server",
            Self::Magnitude => "magnitude",
            Self::Oktin => "oktin",
        }
    }
}

/// MoE expert CPU offload strategy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "layers", rename_all = "snake_case")]
pub enum MoeOffloadMode {
    #[default]
    AutoFit,
    AllCpuMoe,
    CpuMoeLayers(u32),
    Disabled,
}

/// Model file loading / memory-mapping mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadMode {
    #[default]
    Auto,
    Mmap,
    DirectIo,
    Mlock,
    None,
}

impl LoadMode {
    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Mmap => "mmap",
            Self::DirectIo => "Direct I/O",
            Self::Mlock => "mlock",
            Self::None => "None",
        }
    }
}

/// KV-cache quantization format (`-ctk` / `-ctv`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KvQuant {
    F16,
    #[default]
    Q8_0,
    Q4_0,
}

impl KvQuant {
    /// CLI token for `llama-server -ctk/-ctv`.
    pub fn as_flag(self) -> &'static str {
        match self {
            Self::F16 => "f16",
            Self::Q8_0 => "q8_0",
            Self::Q4_0 => "q4_0",
        }
    }
}

/// Whether the native `magnitude` 3-tier streaming runtime is installed locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MagnitudeAvailability {
    Installed,
    NotInstalled,
}

/// Model metadata required for deterministic 3-tier offload planning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelSpec {
    pub repo_id: String,
    pub quant: String,
    pub size_gb: f32,
    pub param_count_b: f32,
    pub active_params_b: Option<f32>,
    pub is_moe: bool,
    pub has_ple_or_engram: bool,
    pub context_length: usize,
}

impl ModelSpec {
    /// Construct a `ModelSpec` from a `ModelRecord` and chosen quantization/size.
    pub fn from_record(record: &ModelRecord, quant: impl Into<String>, size_gb: f32) -> Self {
        Self {
            repo_id: record.repo_id.clone(),
            quant: quant.into(),
            size_gb,
            param_count_b: record.param_count_b,
            active_params_b: record.active_params_b,
            is_moe: record.is_moe(),
            has_ple_or_engram: record.supports_ssd_engram,
            context_length: record.context_length.unwrap_or(16_384),
        }
    }
}
