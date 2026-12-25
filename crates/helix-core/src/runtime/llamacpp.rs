//! Fallback `llama-server` manager for families Magnitude does not support.

use crate::network::CheckedRequest;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};

use super::sidecar::{LLAMA_SERVER_BIN, resolve_runtime_binary};

/// Environment variable holding the GGUF path for the fallback server.
pub const LLAMA_MODEL_ENV: &str = "HELIX_LLAMA_MODEL";
/// Port for the fallback server.
pub const LLAMA_PORT_ENV: &str = "HELIX_LLAMA_PORT";

/// Context size override for the managed `llama-server` process.
pub const LLAMA_CTX_ENV: &str = "HELIX_LLAMA_CTX_SIZE";
const DEFAULT_CTX_SIZE: &str = "8192";

/// Managed fallback inference server.
#[derive(Debug)]
pub struct LlamaServer {
    endpoint: String,
    model_path: String,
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
            child: None,
        }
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

    /// True when the server answers on `/v1/models` or `/health`.
    pub async fn is_healthy(&self) -> bool {
        let client = reqwest::Client::new();
        for path in ["/v1/models", "/health"] {
            let url = format!("{}{path}", self.endpoint);
            let healthy =
                match tokio::time::timeout(Duration::from_secs(2), client.get(url).send_checked())
                    .await
                {
                    Ok(Ok(response)) => response.status().is_success(),
                    _ => false,
                };
            if healthy {
                return true;
            }
        }
        false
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

        let mut cmd = Command::new(resolve_runtime_binary(LLAMA_SERVER_BIN));
        cmd.args([
            "--model",
            self.model_path.as_str(),
            "--host",
            "127.0.0.1",
            "--port",
            port.as_str(),
            "--jinja",
            "--ctx-size",
            ctx_size.as_str(),
            "--n-gpu-layers",
            "auto",
            "--flash-attn",
            "auto",
            "--parallel",
            "1",
        ])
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
