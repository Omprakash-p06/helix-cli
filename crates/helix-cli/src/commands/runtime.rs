//! `helix-agent runtime status | start | stop | restart` handlers.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result};
use helix_core::model_hub::governor::HardwareGovernor;
use helix_core::model_hub::{
    BackendPreference, MagnitudeAvailability, ModelSpec, OffloadStore, compute_offload_plan,
    detect_storage_class, discover_local_models,
};
use helix_core::runtime::{LLAMA_SERVER_BIN, MAGNITUDE_BIN, find_runtime_binary};
use serde_json::json;

use crate::cli_parity_args::{RuntimeAction, RuntimeArgs};

use super::models::Output;
pub use super::runtime_proc::{RuntimeState, runtime_state_path, wait_for_loopback_health};
use super::runtime_proc::{
    probe_help_flags, read_state, resolve_model_path, terminate_pid, write_state,
};

/// Dispatch `helix-agent runtime`.
pub async fn run(args: RuntimeArgs) -> Result<()> {
    let output = if args.json {
        Output::Json
    } else {
        Output::Human
    };
    let state_path = runtime_state_path();
    match args.action {
        RuntimeAction::Status => status(&state_path, output).await,
        RuntimeAction::Start { model, port } => {
            start(model.as_deref(), port, &state_path, output).await
        }
        RuntimeAction::Stop => stop(&state_path, output).await,
        RuntimeAction::Restart { model, port } => {
            if let Err(err) = stop(&state_path, Output::Human).await {
                eprintln!("[runtime] Stop before restart skipped: {err}");
            }
            start(model.as_deref(), port, &state_path, output).await
        }
    }
}

async fn status(state_path: &Path, output: Output) -> Result<()> {
    let gov = HardwareGovernor::probe();
    let hw = gov.ranking_profile();
    let discovered = discover_local_models().await;
    let managed = read_state(state_path).await;

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "managed": managed,
                "endpoints": discovered,
                "hardware": hw,
                "on_battery": hw.on_battery,
            }))?
        );
        return Ok(());
    }

    let power = if hw.on_battery { "battery" } else { "AC power" };
    println!(
        "Hardware: {:.1} GB VRAM | {:.1} GB RAM | {:.1} GB free disk | {power}",
        hw.vram_gb, hw.ram_gb, hw.free_disk_gb
    );
    match &managed {
        Some(m) => println!(
            "Managed:  {} (pid {}) serving {} at {}",
            m.backend, m.pid, m.model, m.endpoint
        ),
        None => println!("Managed:  none"),
    }
    if discovered.is_empty() {
        println!("Active:   no local OpenAI-compatible servers detected");
    } else {
        println!("Active local endpoints:");
        for item in &discovered {
            println!(
                "  - {:<14} {:<26} model={}",
                item.server_name, item.endpoint, item.model_id
            );
        }
    }
    Ok(())
}

async fn start(
    model_arg: Option<&str>,
    port: u16,
    state_path: &Path,
    output: Output,
) -> Result<()> {
    let (model_label, model_path) = resolve_model_path(model_arg)?;
    let hw = HardwareGovernor::probe().ranking_profile();
    let cfg = OffloadStore::load().config_for(&model_label);
    let mag = if find_runtime_binary(MAGNITUDE_BIN).is_some() {
        MagnitudeAvailability::Installed
    } else {
        MagnitudeAvailability::NotInstalled
    };
    let size_gb = tokio::fs::metadata(&model_path)
        .await
        .map(|m| bytes_to_gb(m.len()))
        .unwrap_or(2.8);
    let spec = ModelSpec {
        repo_id: model_label.clone(),
        quant: "GGUF".to_string(),
        size_gb,
        param_count_b: (size_gb * 1.6).max(0.5),
        active_params_b: None,
        is_moe: model_label.to_ascii_lowercase().contains("moe")
            || model_label.to_ascii_lowercase().contains("-a3b"),
        has_ple_or_engram: false,
        context_length: 8192,
    };
    let plan = compute_offload_plan(&hw, &spec, &cfg, detect_storage_class(), mag);

    let (bin_name, endpoint, mut args) = match plan.active_backend {
        BackendPreference::Magnitude => (
            MAGNITUDE_BIN,
            "http://127.0.0.1:10100".to_string(),
            plan.cli_args,
        ),
        BackendPreference::Oktin => ("oktin", format!("http://127.0.0.1:{port}"), plan.cli_args),
        BackendPreference::LlamaCpp | BackendPreference::Auto => {
            let mut a = vec![
                "-m".to_string(),
                model_path.display().to_string(),
                "--host".to_string(),
                "127.0.0.1".to_string(),
                "--port".to_string(),
                port.to_string(),
            ];
            a.extend(plan.cli_args);
            (LLAMA_SERVER_BIN, format!("http://127.0.0.1:{port}"), a)
        }
    };

    let bin_path = find_runtime_binary(bin_name).with_context(|| {
        format!(
            "runtime binary '{bin_name}' not found (set HELIX_LLAMA_SERVER or run `helix-agent doctor --install-runtime`)"
        )
    })?;

    if bin_name == LLAMA_SERVER_BIN {
        let support = probe_help_flags(&bin_path).await;
        let (filtered, _stripped) = support.filter_args(&args);
        args = filtered;
    }

    let child = tokio::process::Command::new(&bin_path)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to spawn {}", bin_path.display()))?;
    let pid = child
        .id()
        .context("spawned runtime process exited before reporting PID")?;

    let state = RuntimeState {
        pid,
        backend: bin_name.to_string(),
        model: model_label,
        endpoint: endpoint.clone(),
        started_at: chrono::Utc::now().to_rfc3339(),
    };
    write_state(state_path, &state).await?;

    let ready = wait_for_loopback_health(&endpoint, Duration::from_secs(5)).await;
    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "started": true,
                "ready": ready,
                "state": state,
                "binary": bin_path,
            }))?
        );
    } else {
        let label = if ready { "ready" } else { "starting" };
        println!(
            "Started {} (pid {}) at {} [{label}]",
            state.backend, state.pid, state.endpoint
        );
    }
    Ok(())
}

async fn stop(state_path: &Path, output: Output) -> Result<()> {
    let Some(state) = read_state(state_path).await else {
        if output.is_json() {
            println!(
                "{}",
                json!({ "stopped": false, "reason": "no managed runtime" })
            );
        } else {
            println!("No managed runtime is currently recorded.");
        }
        return Ok(());
    };
    terminate_pid(state.pid).await?;
    if let Err(err) = tokio::fs::remove_file(state_path).await {
        eprintln!("[runtime] Could not remove state file: {err}");
    }
    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "stopped": true,
                "pid": state.pid,
                "backend": state.backend,
            }))?
        );
    } else {
        println!("Stopped {} (pid {}).", state.backend, state.pid);
    }
    Ok(())
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "Model size in GB is a display/planning heuristic"
)]
fn bytes_to_gb(bytes: u64) -> f32 {
    (bytes as f64 / 1_000_000_000.0) as f32
}
