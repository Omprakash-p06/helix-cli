//! Oktin serves IPC. Its separate oktin-edge process exposes chat over HTTP.
use super::sidecar::find_runtime_binary;
use crate::network::{self, CheckedRequest};
use anyhow::{Context, Result, ensure};
use std::{
    net::SocketAddr,
    process::{Child, Command, Stdio},
    time::Duration,
};

pub const DEFAULT_ADDR: &str = "127.0.0.1:10101";

fn addr() -> Option<SocketAddr> {
    std::env::var("HELIX_OKTIN_ADDR")
        .unwrap_or_else(|_| DEFAULT_ADDR.into())
        .parse::<SocketAddr>()
        .ok()
        .filter(|a| a.ip().is_loopback() && a.port() != 0)
}

pub async fn healthy(address: SocketAddr) -> bool {
    if !address.ip().is_loopback() || network::offline() {
        return false;
    }
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(600))
        .build()
    else {
        return false;
    };
    let Ok(response) = client
        .get(format!("http://{address}/health"))
        .send_checked()
        .await
    else {
        return false;
    };
    response.status().is_success()
        && response
            .json::<serde_json::Value>()
            .await
            .is_ok_and(|v| v["service"] == "oktin-edge" && v["status"] == "ok")
}

pub fn matches_endpoint(url: &str) -> bool {
    addr().is_some_and(|address| url == format!("http://{address}"))
}

pub async fn existing() -> Option<String> {
    let address = addr()?;
    healthy(address).await.then(|| format!("http://{address}"))
}

#[derive(Debug)]
pub struct Oktin {
    endpoint: String,
    children: Vec<Child>,
    _socket_dir: tempfile::TempDir,
}

impl Oktin {
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub async fn start(model: &str) -> Result<Self> {
        ensure!(!network::offline(), "Offline tool-only mode");
        let address = addr().context("Expected loopback HELIX_OKTIN_ADDR")?;
        let daemon = find_runtime_binary("oktin").context("oktin missing")?;
        let edge = find_runtime_binary("oktin-edge").context("oktin-edge missing")?;
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("oktin.sock");
        let mut runtime = Self {
            endpoint: format!("http://{address}"),
            children: Vec::new(),
            _socket_dir: dir,
        };
        let mut engine = Command::new(daemon);
        engine.args(["serve", "--model", model, "--zdr-mode", "strict"]);
        let mut gateway = Command::new(edge);
        gateway.args(["--bind", &address.to_string(), "--no-auth-loopback"]);
        for mut command in [engine, gateway] {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x0800_0000);
            }
            runtime.children.push(
                command
                    .arg("--socket")
                    .arg(&socket)
                    .env("OKTIN_OFFLINE", "1")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .spawn()?,
            );
        }
        for _ in 0..120 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            for child in &mut runtime.children {
                ensure!(
                    child.try_wait()?.is_none(),
                    "Oktin sidecar exited during startup"
                );
            }
            if socket.exists() && healthy(address).await {
                return Ok(runtime);
            }
        }
        anyhow::bail!("Oktin startup timed out")
    }
}

impl Drop for Oktin {
    fn drop(&mut self) {
        for child in self.children.iter_mut().rev() {
            if !matches!(child.try_wait(), Ok(Some(_)))
                && let Err(err) = child.kill()
            {
                eprintln!("Oktin shutdown: {err}");
            }
            if let Err(err) = child.wait() {
                eprintln!("Oktin wait: {err}");
            }
        }
    }
}
