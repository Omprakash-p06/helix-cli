pub mod classifier;

use crate::config::BackendCapabilities;
use crate::context::ContextBudgetTier;
use crate::runtime_profile::RuntimeProfile;
use serde::{Deserialize, Serialize};

/// Hardware constraints and available compute resources.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareCapabilities {
    pub vram_gb: f32,
    pub ram_gb: f32,
    pub cpu_cores: usize,
    pub has_gpu: bool,
    pub backend: String,
}

impl HardwareCapabilities {
    /// Detect capabilities from system properties.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Public v1 hardware capability constructor preserved for existing callers and tests"
    )]
    pub fn from_environment(vram_gb: f32, is_cpu_only: bool, cpu_cores: usize) -> Self {
        Self {
            vram_gb,
            ram_gb: 16.0, // Default baseline
            cpu_cores,
            has_gpu: !is_cpu_only && vram_gb > 0.0,
            backend: if is_cpu_only {
                "cpu".to_string()
            } else {
                "cuda".to_string()
            },
        }
    }

    /// Construct capabilities directly from the active RuntimeProfile.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Public v1 runtime profile adapter preserved for existing callers and tests"
    )]
    pub fn from_runtime_profile(
        profile: &RuntimeProfile,
        vram_gb: f32,
        is_cpu_only: bool,
        cpu_cores: usize,
    ) -> Self {
        let settings = profile.settings(cpu_cores, 8192);
        Self {
            vram_gb,
            ram_gb: 16.0,
            cpu_cores: settings.cpu_threads,
            has_gpu: !is_cpu_only && vram_gb > 0.0,
            backend: if is_cpu_only {
                "cpu".to_string()
            } else {
                "cuda".to_string()
            },
        }
    }

    /// Selects the appropriate context budget tier based on hardware limits.
    pub fn recommended_context_tier(&self) -> ContextBudgetTier {
        if !self.has_gpu || self.vram_gb < 6.0 {
            ContextBudgetTier::LocalLite
        } else {
            ContextBudgetTier::LocalStandard
        }
    }
}

/// Model inference capabilities and context limits.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelCapabilities {
    pub model_id: String,
    pub context_window: usize,
    pub function_calling: bool,
    pub is_available: bool,
}

impl ModelCapabilities {
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Public v1 backend capability adapter preserved for existing callers and tests"
    )]
    pub fn from_backend(backend: &BackendCapabilities, is_online: bool) -> Self {
        Self {
            model_id: backend.model_id.clone(),
            context_window: backend.context_window as usize,
            function_calling: backend.function_calling,
            is_available: is_online,
        }
    }
}

/// Requirements extracted from user intent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TaskRequirements {
    pub deterministic_possible: bool,
    pub suggested_tool: Option<String>,
    pub suggested_args: serde_json::Value,
    pub research_required: bool,
    pub context_tier: ContextBudgetTier,
}

/// Final routing decision for a request.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum RoutingDecision {
    /// Execute a deterministic tool directly without LLM round-trip.
    Deterministic {
        tool_name: String,
        args: serde_json::Value,
    },
    /// Execute via small-footprint local model (8k - 16k context).
    LocalLite {
        context_budget: usize,
        research_required: bool,
    },
    /// Execute via standard local model (32k - 40k context).
    LocalStandard {
        context_budget: usize,
        research_required: bool,
    },
    /// Model is offline; execute in deterministic tool-only mode with user notice.
    ToolOnlyFallback {
        reason: String,
        suggested_tool: Option<String>,
    },
}
