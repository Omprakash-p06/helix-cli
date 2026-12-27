//! Process spawn, health polling, and state persistence helpers for `helix-agent runtime`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use helix_core::model_hub::catalog::data_dir;
use helix_core::model_hub::inventory;
use helix_core::network::CheckedRequest;
use serde::{Deserialize, Serialize};

/// Persisted state of a Helix-managed local runtime child process.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeState {
    pub pid: u32,
    pub backend: String,
    pub model: String,
    pub endpoint: String,
    pub started_at: String,
}

/// Default path for the managed runtime state file (`<data_dir>/runtime_state.json`).
pub fn runtime_state_path() -> PathBuf {
    data_dir().join("runtime_state.json")
}

pub(super) async fn read_state(path: &Path) -> Option<RuntimeState> {
    let raw = tokio::fs::read_to_string(path).await.ok()?;
    serde_json::from_str(&raw).ok()
}

pub(super) async fn write_state(path: &Path, state: &RuntimeState) -> Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(path, serde_json::to_string_pretty(state)?).await?;
    Ok(())
}

pub(super) fn resolve_model_path(model_arg: Option<&str>) -> Result<(String, PathBuf)> {
    if let Some(raw) = model_arg {
        let candidate = PathBuf::from(raw);
        if candidate.is_file() {
            let label = candidate
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("local-gguf")
                .to_string();
            return Ok((label, candidate));
        }
    }
    let installed: Vec<(String, PathBuf)> = inventory::load()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| row.local_path.map(|path| (row.name, path)))
        .collect();
    if let Some(query) = model_arg {
        let needle = query.to_ascii_lowercase();
        if let Some((name, path)) = installed.iter().find(|(name, path)| {
            name.to_ascii_lowercase().contains(&needle)
                || path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|f| f.to_ascii_lowercase().contains(&needle))
        }) {
            return Ok((name.clone(), path.clone()));
        }
        bail!(
            "model '{query}' is not installed locally; run `helix-agent models pull {query}` first"
        );
    }
    let (name, path) = installed.into_iter().next().context(
        "no local GGUF models installed; run `helix-agent models pull <org/repo>` first",
    )?;
    Ok((name, path))
}

pub(super) async fn probe_help_flags(bin_path: &Path) -> helix_core::model_hub::LlamaFlagSupport {
    let out = tokio::process::Command::new(bin_path)
        .arg("--help")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await;
    match out {
        Ok(o) => {
            let text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            helix_core::model_hub::LlamaFlagSupport::from_help_text(&text)
        }
        Err(_) => helix_core::model_hub::LlamaFlagSupport::default(),
    }
}

/// Poll `<endpoint>/health` or `<endpoint>/v1/models` until healthy or timeout expires.
pub async fn wait_for_loopback_health(endpoint: &str, timeout: Duration) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(500))
        .build()
    else {
        return false;
    };
    let deadline = tokio::time::Instant::now() + timeout;
    let base = endpoint.trim_end_matches('/');
    while tokio::time::Instant::now() < deadline {
        for path in ["/health", "/v1/models"] {
            if let Ok(resp) = client.get(format!("{base}{path}")).send_checked().await
                && resp.status().is_success()
            {
                return true;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

pub(super) async fn terminate_pid(pid: u32) -> Result<()> {
    #[cfg(windows)]
    let status = tokio::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await?;
    #[cfg(not(windows))]
    let status = tokio::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await?;
    if !status.success() {
        eprintln!("[runtime] Process {pid} may have already exited.");
    }
    Ok(())
}
