//! `helix doctor`: environment, catalog, and runtime health checks.

use anyhow::Result;
use helix_core::model_hub::{LlamaFlagSupport, ModelCatalog, governor::HardwareGovernor};
use helix_core::runtime::{
    LLAMA_SERVER_BIN, MAGNITUDE_BIN, MagnitudeRuntime, ProbeReport, ToolCalling,
    detect_existing_endpoint, find_runtime_binary, install_llama_server, verify_tool_calling,
};
use serde::Serialize;
use serde_json::json;

use crate::cli::DoctorArgs;

/// Every check passed.
pub const EXIT_OK: i32 = 0;
/// Warnings only (degraded but usable).
pub const EXIT_DEGRADED: i32 = 1;
/// At least one blocking failure.
pub const EXIT_UNHEALTHY: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Serialize)]
struct Check {
    name: &'static str,
    status: Status,
    detail: String,
}

impl Check {
    fn new(name: &'static str, status: Status, detail: impl Into<String>) -> Self {
        Self {
            name,
            status,
            detail: detail.into(),
        }
    }
}

/// Run all doctor checks and return the process exit code.
pub async fn run(args: DoctorArgs) -> Result<i32> {
    let mut checks = Vec::new();

    let governor = HardwareGovernor::probe();
    let hardware = &governor.hardware;
    let plan = governor.plan();
    checks.push(Check::new(
        "execution",
        Status::Ok,
        format!(
            "{} threads, {:.1} GB available RAM, throttled={}",
            plan.threads, governor.available_ram_gb, plan.throttled
        ),
    ));
    checks.push(Check::new(
        "hardware",
        Status::Ok,
        format!(
            "{} cores, {:.1} GB RAM, {:.1} GB VRAM, {:.1} GB free, {}",
            hardware.cpu_cores,
            hardware.ram_gb,
            hardware.vram_gb,
            hardware.free_disk_gb,
            if hardware.on_battery { "battery" } else { "AC" }
        ),
    ));

    match ModelCatalog::open() {
        Ok(catalog) => {
            let models = catalog.list_models().unwrap_or_default();
            let status = if models.is_empty() {
                Status::Warn
            } else {
                Status::Ok
            };
            checks.push(Check::new(
                "catalog",
                status,
                format!("{} models at {}", models.len(), catalog.path().display()),
            ));
        }
        Err(err) => checks.push(Check::new(
            "catalog",
            Status::Fail,
            format!("cannot open catalog: {err}"),
        )),
    }

    let runtime = MagnitudeRuntime::new();
    let discovered = detect_existing_endpoint().await;
    let healthy = discovered.is_some();
    let endpoint = discovered.unwrap_or_else(|| runtime.endpoint().to_owned());

    if args.install_runtime {
        if healthy {
            checks.push(Check::new(
                "runtime_install",
                Status::Ok,
                format!("runtime already reachable at {endpoint}; nothing to install"),
            ));
        } else {
            match find_runtime_binary(LLAMA_SERVER_BIN) {
                Some(path) => checks.push(Check::new(
                    "runtime_install",
                    Status::Warn,
                    format!(
                        "llama-server found at {} but no runtime is serving; start it or `magnitude serve`",
                        path.display()
                    ),
                )),
                None => match install_llama_server().await {
                    Ok(path) => checks.push(Check::new(
                        "runtime_install",
                        Status::Ok,
                        format!("installed prebuilt llama-server to {}", path.display()),
                    )),
                    Err(err) => checks.push(Check::new(
                        "runtime_install",
                        Status::Fail,
                        format!("failed to install prebuilt llama-server: {err}"),
                    )),
                },
            }
        }
    }

    if let Some(target_rt) = args.runtime.as_deref() {
        checks.push(check_runtime_backend(target_rt).await);
    } else if let Some(llama_path) = find_runtime_binary(LLAMA_SERVER_BIN) {
        checks.push(check_llama_modern_flags(&llama_path).await);
    }

    checks.push(Check::new(
        "runtime",
        if healthy { Status::Ok } else { Status::Fail },
        format!(
            "{endpoint} ({})",
            if healthy {
                "healthy"
            } else {
                "unreachable; run `helix-agent doctor --install-runtime` or start `magnitude serve`"
            }
        ),
    ));

    if args.probe_runtime {
        if healthy {
            match verify_tool_calling(&endpoint, &model_name_hint()).await {
                Ok(report) => checks.push(probe_check(&report)),
                Err(err) => checks.push(Check::new(
                    "tool_probe",
                    Status::Fail,
                    format!("probe failed: {err}"),
                )),
            }
        } else {
            checks.push(Check::new(
                "tool_probe",
                Status::Fail,
                "skipped: runtime is not reachable",
            ));
        }
    }

    let exit_code = overall_exit_code(&checks);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "checks": checks,
                "exit_code": exit_code,
            }))?
        );
    } else {
        for check in &checks {
            let marker = match check.status {
                Status::Ok => "[ok]  ",
                Status::Warn => "[warn]",
                Status::Fail => "[fail]",
            };
            println!("{marker} {:<10} {}", check.name, check.detail);
        }
    }

    Ok(exit_code)
}

fn probe_check(report: &ProbeReport) -> Check {
    let status = match report.tool_calling {
        ToolCalling::Verified => Status::Ok,
        ToolCalling::Degraded => Status::Warn,
    };
    let detail = match &report.detail {
        Some(detail) => format!(
            "{:.1} tok/s, tool calling {:?} ({detail})",
            report.tok_per_sec, report.tool_calling
        ),
        None => format!(
            "{:.1} tok/s, tool calling {:?}",
            report.tok_per_sec, report.tool_calling
        ),
    };
    Check::new("tool_probe", status, detail)
}

fn overall_exit_code(checks: &[Check]) -> i32 {
    if checks.iter().any(|check| check.status == Status::Fail) {
        EXIT_UNHEALTHY
    } else if checks.iter().any(|check| check.status == Status::Warn) {
        EXIT_DEGRADED
    } else {
        EXIT_OK
    }
}

fn model_name_hint() -> String {
    std::env::var("HELIX_MODEL_NAME").unwrap_or_else(|_| "local-model".to_string())
}

async fn check_llama_modern_flags(llama_path: &std::path::Path) -> Check {
    let help = tokio::process::Command::new(llama_path)
        .arg("--help")
        .output()
        .await
        .ok()
        .map(|o| {
            format!(
                "{}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
        })
        .unwrap_or_default();
    let flags = LlamaFlagSupport::from_help_text(&help);
    if flags.moe_cache_fit && flags.load_mode_dio && flags.cache_disk {
        Check::new(
            "llama_flags",
            Status::Ok,
            format!(
                "{} supports modern 3-tier offload flags (--moe-cache-fit, -lm dio, -cdisk)",
                llama_path.display()
            ),
        )
    } else {
        Check::new(
            "llama_flags",
            Status::Warn,
            format!(
                "{} is missing modern 3-tier flags (--moe-cache-fit / -lm dio / -cdisk); upgrade llama.cpp to >= b13563 via `helix-agent doctor --install-runtime`",
                llama_path.display()
            ),
        )
    }
}

async fn check_runtime_backend(target: &str) -> Check {
    match target {
        "llamacpp" => match find_runtime_binary(LLAMA_SERVER_BIN) {
            Some(p) => check_llama_modern_flags(&p).await,
            None => Check::new(
                "backend",
                Status::Warn,
                "llama-server not found; run `helix-agent doctor --install-runtime` (requires modern >= b13563 for --moe-cache-fit, -lm dio, -cdisk) or set HELIX_LLAMA_SERVER",
            ),
        },
        "magnitude" => match find_runtime_binary(MAGNITUDE_BIN) {
            Some(p) => Check::new(
                "backend",
                Status::Ok,
                format!(
                    "magnitude found at {} (default endpoint :10100)",
                    p.display()
                ),
            ),
            None => Check::new(
                "backend",
                Status::Warn,
                "magnitude not found on PATH; install magnitude or set HELIX_MAGNITUDE_BIN (serves on :10100)",
            ),
        },
        "oktin" => match find_runtime_binary("oktin") {
            Some(p) => Check::new(
                "backend",
                Status::Ok,
                format!("oktin found at {}", p.display()),
            ),
            None => Check::new(
                "backend",
                Status::Warn,
                "oktin not found on PATH; install oktin or set HELIX_OKTIN_BIN",
            ),
        },
        other => Check::new(
            "backend",
            Status::Warn,
            format!("unknown runtime '{other}'"),
        ),
    }
}
