//! Collapsible `Advanced` 3-tier offload controls for `OffloadPopover`.

use super::*;
use helix_core::model_hub::{
    BackendPreference, FitMode, HardwareProfile, KvQuant, LoadMode, MagnitudeAvailability,
    ModelSpec, MoeOffloadMode, OffloadConfig, OffloadPlan, compute_offload_plan,
};

pub(super) fn compute_live_plan(s: &App, m: &Models) -> OffloadPlan {
    if let Some(plan) = &m.offload.override_plan {
        return plan.clone();
    }
    let hw = m
        .hardware
        .as_ref()
        .map(helix_core::model_hub::governor::HardwareGovernor::headroom)
        .unwrap_or(HardwareProfile {
            cpu_cores: 8,
            ram_gb: 24.0,
            vram_gb: 4.0,
            free_disk_gb: 39.0,
            on_battery: false,
        });
    let active_row = m
        .rows
        .iter()
        .find(|r| r.name == *s.model)
        .or_else(|| m.rows.first());
    let spec = match active_row {
        Some(r) => {
            let is_moe = matches!(r.fit_mode, FitMode::MoeExpertOffload | FitMode::SsdEngram);
            ModelSpec {
                repo_id: r.name.to_owned(),
                quant: r.quant.to_owned(),
                size_gb: r.size,
                param_count_b: (r.size * 1.6).max(1.0),
                active_params_b: is_moe.then_some(3.0),
                is_moe,
                has_ple_or_engram: r.fit_mode == FitMode::SsdEngram,
                context_length: 16_384,
            }
        }
        None => ModelSpec {
            repo_id: "unsloth/Qwen4-35B-A3B-GGUF".into(),
            quant: "UD-Q4_K_M".into(),
            size_gb: 21.2,
            param_count_b: 35.0,
            active_params_b: Some(3.0),
            is_moe: true,
            has_ple_or_engram: true,
            context_length: 262_144,
        },
    };
    let mag =
        if helix_core::runtime::find_runtime_binary(helix_core::runtime::MAGNITUDE_BIN).is_some() {
            MagnitudeAvailability::Installed
        } else {
            MagnitudeAvailability::NotInstalled
        };
    compute_offload_plan(&hw, &spec, &m.offload.config, m.offload.storage, mag)
}

fn cycle_row(
    id: &'static str,
    title: &'static str,
    value: String,
    p: Pal,
    on_click: impl Fn(&mut OffloadConfig) + 'static,
) -> El {
    row()
        .key(id)
        .role("button")
        .label(title)
        .w_full()
        .h(26.)
        .px(8.)
        .radius(5.)
        .center_y()
        .hover(p.hover)
        .child(label(title, p.secondary))
        .child(spacer())
        .child(text(value).font(MONO).color(p.text))
        .on_press(move |s: &mut App| {
            if let Some(m) = s.slots.get_mut(&s.catalog) {
                m.offload.override_plan = None;
                on_click(&mut m.offload.config);
            }
        })
}

pub fn view(cfg: &OffloadConfig, p: Pal) -> El {
    let moe_label = match cfg.moe_offload {
        MoeOffloadMode::AutoFit => "AutoFit (--moe-cache-fit)".to_string(),
        MoeOffloadMode::AllCpuMoe => "All CPU (-cmoe)".to_string(),
        MoeOffloadMode::CpuMoeLayers(n) => format!("CPU {n}L (--n-cpu-moe)"),
        MoeOffloadMode::Disabled => "Disabled".to_string(),
    };
    let moe_cache_label = format!(
        "{} · {:.0}% CPU",
        cfg.moe_cache_mib
            .map_or("Auto".into(), |m| format!("{m} MiB")),
        cfg.moe_cache_cpu_share * 100.0
    );
    col()
        .key("offload-advanced-body")
        .w_full()
        .gap(3.)
        .child(cycle_row(
            "adv-backend",
            "Backend",
            cfg.preferred_backend.label().into(),
            p,
            |c| {
                c.preferred_backend = match c.preferred_backend {
                    BackendPreference::Auto => BackendPreference::LlamaCpp,
                    BackendPreference::LlamaCpp => BackendPreference::Magnitude,
                    BackendPreference::Magnitude => BackendPreference::Oktin,
                    BackendPreference::Oktin => BackendPreference::Auto,
                };
            },
        ))
        .child(cycle_row(
            "adv-vram",
            "VRAM Margin (-fitt) & Layers (-ngl)",
            format!(
                "{} MiB · ngl {}",
                cfg.vram_margin_mib,
                cfg.gpu_layers.map_or("auto".into(), |n| n.to_string())
            ),
            p,
            |c| {
                c.vram_margin_mib = match c.vram_margin_mib {
                    512 => 1024,
                    1024 => 2048,
                    _ => 512,
                };
            },
        ))
        .child(cycle_row(
            "adv-moe",
            "MoE Offload Mode",
            moe_label,
            p,
            |c| {
                c.moe_offload = match c.moe_offload {
                    MoeOffloadMode::AutoFit => MoeOffloadMode::AllCpuMoe,
                    MoeOffloadMode::AllCpuMoe => MoeOffloadMode::CpuMoeLayers(16),
                    MoeOffloadMode::CpuMoeLayers(_) => MoeOffloadMode::Disabled,
                    MoeOffloadMode::Disabled => MoeOffloadMode::AutoFit,
                };
            },
        ))
        .child(cycle_row(
            "adv-moe-cache",
            "GPU Expert Cache & CPU Miss Share",
            moe_cache_label,
            p,
            |c| {
                c.moe_cache_mib = match c.moe_cache_mib {
                    None => Some(1024),
                    Some(1024) => Some(2048),
                    _ => None,
                };
            },
        ))
        .child(cycle_row(
            "adv-load",
            "Load Mode (-lm)",
            cfg.load_mode.label().into(),
            p,
            |c| {
                c.load_mode = match c.load_mode {
                    LoadMode::Auto => LoadMode::Mmap,
                    LoadMode::Mmap => LoadMode::DirectIo,
                    LoadMode::DirectIo => LoadMode::Mlock,
                    LoadMode::Mlock | LoadMode::None => LoadMode::Auto,
                };
            },
        ))
        .child(cycle_row(
            "adv-kv",
            "KV Cache Quant (-ctk/-ctv)",
            cfg.kv_cache_quant.as_flag().to_uppercase(),
            p,
            |c| {
                c.kv_cache_quant = match c.kv_cache_quant {
                    KvQuant::Q8_0 => KvQuant::Q4_0,
                    KvQuant::Q4_0 => KvQuant::F16,
                    KvQuant::F16 => KvQuant::Q8_0,
                };
            },
        ))
        .child(cycle_row(
            "adv-ssd-cache",
            "SSD Prompt Cache (--cache-disk)",
            if cfg.ssd_prompt_cache {
                format!("On ({} MiB RAM)", cfg.cache_ram_mib)
            } else {
                "Off".into()
            },
            p,
            |c| c.ssd_prompt_cache = !c.ssd_prompt_cache,
        ))
        .child(cycle_row(
            "adv-ple-guard",
            "Offload PLE/Engram · Battery SSD Guard",
            format!(
                "{} · {}",
                if cfg.offload_ple_tables {
                    "PLE On"
                } else {
                    "PLE Off"
                },
                if cfg.battery_ssd_guard {
                    "Guard On"
                } else {
                    "Guard Off"
                }
            ),
            p,
            |c| c.battery_ssd_guard = !c.battery_ssd_guard,
        ))
}
