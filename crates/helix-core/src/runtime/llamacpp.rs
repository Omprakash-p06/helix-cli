//! Fallback `llama-server` manager for families Magnitude does not support.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::model_hub::{LlamaFlagSupport, OffloadPlan};

use super::sidecar::{LLAMA_SERVER_BIN, resolve_runtime_binary};

static HELP_SUPPORT_CACHE: OnceLock<Mutex<HashMap<PathBuf, LlamaFlagSupport>>> = OnceLock::new();

/// Probe `llama-server --help` once per binary path and cache supported offload flags.
pub fn probe_llama_flag_support(binary: &Path) -> LlamaFlagSupport {
    let cache = HELP_SUPPORT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(binary)
    {
        return cached.clone();
    }
    let mut cmd = Command::new(binary);
    cmd.arg("--help").stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let support = cmd
        .output()
        .ok()
        .map(|out| {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            LlamaFlagSupport::from_help_text(&combined)
        })
        .unwrap_or_default();
    if let Ok(mut guard) = cache.lock() {
        guard.insert(binary.to_path_buf(), support.clone());
    }
    support
}

/// Environment variable holding the GGUF path for the fallback server.
pub const LLAMA_MODEL_ENV: &str = "HELIX_LLAMA_MODEL";
/// Port for the fallback server.
pub const LLAMA_PORT_ENV: &str = "HELIX_LLAMA_PORT";

/// Context size override for the managed `llama-server` process.
pub const LLAMA_CTX_ENV: &str = "HELIX_LLAMA_CTX_SIZE";
const DEFAULT_CTX_SIZE: &str = "8192";

/// GPU offload toggle for `LlamaServer::build_launch_args`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuLaunchMode {
    Enabled,
    CpuOnly,
}

/// Managed fallback inference server.
#[derive(Debug)]
pub struct LlamaServer {
    endpoint: String,
    model_path: String,
    fit_mode: Option<crate::model_hub::FitMode>,
    offload_plan: Option<OffloadPlan>,
    child: Option<Child>,
}

impl LlamaServer {
    /// Build a server handle for an explicit GGUF model path.
    pub fn with_model_path(model_path: std::path::PathBuf) -> Self {
        let port = std::env::var(LLAMA_PORT_ENV)
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(8080);
        Self {
            endpoint: format!("http://127.0.0.1:{port}"),
            model_path: model_path.display().to_string(),
            fit_mode: None,
            offload_plan: None,
            child: None,
        }
    }

    /// Hint the hardware fit mode (enables automatic MoE expert CPU offload on low VRAM).
    pub fn with_fit_mode(mut self, fit_mode: crate::model_hub::FitMode) -> Self {
        self.fit_mode = Some(fit_mode);
        self
    }

    /// Attach an explicit 3-tier `OffloadPlan` whose CLI flags are merged on launch.
    pub fn with_offload_plan(mut self, plan: OffloadPlan) -> Self {
        self.offload_plan = Some(plan);
        self
    }

    /// Build the CLI argument vector for launching `llama-server`.
    pub fn build_launch_args(
        &self,
        port: &str,
        ctx_size: &str,
        threads: usize,
        gpu: GpuLaunchMode,
    ) -> Vec<String> {
        let mut args = vec![
            "--model".to_string(),
            self.model_path.clone(),
            "--host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            port.to_string(),
            "--jinja".to_string(),
            "--ctx-size".to_string(),
            ctx_size.to_string(),
            "--threads".to_string(),
            threads.to_string(),
            "--n-gpu-layers".to_string(),
            if gpu == GpuLaunchMode::Enabled {
                "99".to_string()
            } else {
                "0".to_string()
            },
            "--flash-attn".to_string(),
            "auto".to_string(),
            "--parallel".to_string(),
            "1".to_string(),
        ];
        if self.fit_mode == Some(crate::model_hub::FitMode::MoeExpertOffload) {
            args.push("-ot".to_string());
            args.push(".ffn_.*_exps.=CPU".to_string());
        }
        args
    }

    /// Build a server handle from `HELIX_LLAMA_MODEL` when configured.
    pub fn from_env() -> Option<Self> {
        let model_path = std::env::var(LLAMA_MODEL_ENV).ok()?;
        if model_path.trim().is_empty() {
            return None;
        }
        Some(Self::with_model_path(std::path::PathBuf::from(model_path)))
    }

    /// Endpoint this server serves on.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Reject proxies or other services answering with HTML on the model port.
    pub async fn is_healthy(&self) -> bool {
        super::sidecar::first_ready(&[&self.endpoint])
            .await
            .is_some()
    }

    /// Spawn `llama-server` for the configured model if not already running.
    pub async fn ensure_running(&mut self) -> Result<()> {
        anyhow::ensure!(!crate::network::offline(), "Offline tool-only mode");
        if self.is_healthy().await {
            return Ok(());
        }

        let port = self
            .endpoint
            .rsplit(':')
            .next()
            .unwrap_or("8080")
            .to_string();
        let ctx_size = std::env::var(LLAMA_CTX_ENV)
            .ok()
            .filter(|v| v.parse::<u32>().is_ok_and(|n| n >= 512))
            .unwrap_or_else(|| DEFAULT_CTX_SIZE.to_string());

        let plan = tokio::task::spawn_blocking(|| {
            crate::model_hub::governor::HardwareGovernor::probe().plan()
        })
        .await?;
        let gpu_mode = if plan.gpu {
            GpuLaunchMode::Enabled
        } else {
            GpuLaunchMode::CpuOnly
        };
        let binary = resolve_runtime_binary(LLAMA_SERVER_BIN);
        let mut launch_args = self.build_launch_args(&port, &ctx_size, plan.threads, gpu_mode);
        if let Some(offload) = &self.offload_plan {
            let bin_for_probe = binary.clone();
            let support =
                tokio::task::spawn_blocking(move || probe_llama_flag_support(&bin_for_probe))
                    .await
                    .unwrap_or_default();
            let (filtered, stripped) = support.filter_args(&offload.cli_args);
            if !stripped.is_empty() {
                eprintln!(
                    "[Runtime] Installed llama-server predates flags (stripped cleanly): {}",
                    stripped.join(", ")
                );
            }
            launch_args.extend(filtered);
        }
        let mut cmd = Command::new(binary);
        cmd.args(&launch_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = cmd
            .spawn()
            .context("failed to spawn `llama-server`; is it installed?")?;
        self.child = Some(child);

        for _ in 0..240 {
            if let Some(child) = self.child.as_mut()
                && let Ok(Some(status)) = child.try_wait()
            {
                anyhow::bail!("llama-server exited prematurely with status {status}");
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.is_healthy().await {
                return Ok(());
            }
        }

        anyhow::bail!("llama-server did not become healthy at {}", self.endpoint)
    }

    /// Stop a server this handle spawned.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if let Err(err) = child.kill() {
                eprintln!("[Runtime] Failed to stop llama-server: {err}");
                return;
            }
            if let Err(err) = child.wait() {
                eprintln!("[Runtime] Failed to reap llama-server: {err}");
            }
        }
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        self.stop();
    }
}
