//! Local proxy daemon (`127.0.0.1:10101`) with VRAM runtime lock and `--eval-gateway` passthrough.

pub mod eval_gateway;
mod http;
mod server;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};

pub use eval_gateway::{EvalGatewayState, TransactionRecord, TrialKeyEntry};

/// Default loopback host for `helix daemon`.
pub const DEFAULT_DAEMON_HOST: &str = "127.0.0.1";
/// Default loopback port for `helix daemon` (kept separate from `:10100` Magnitude).
pub const DEFAULT_DAEMON_PORT: u16 = 10101;

/// Operating mode for the local proxy daemon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DaemonMode {
    #[default]
    Standard,
    EvalGateway,
}

impl DaemonMode {
    /// Short lowercase label emitted in `/health`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::EvalGateway => "eval-gateway",
        }
    }
}

/// Configuration for starting `helix daemon`.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub host: String,
    pub port: u16,
    pub upstream: Option<String>,
    pub mode: DaemonMode,
    pub transactions_log: Option<PathBuf>,
    pub max_tokens_per_key: Option<u64>,
    pub max_usd_per_key: Option<f64>,
    pub admin_token: String,
    pub upstream_api_key: Option<String>,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_DAEMON_HOST.to_string(),
            port: DEFAULT_DAEMON_PORT,
            upstream: None,
            mode: DaemonMode::Standard,
            transactions_log: None,
            max_tokens_per_key: None,
            max_usd_per_key: None,
            admin_token: "helix-local-admin".to_string(),
            upstream_api_key: std::env::var("HELIX_UPSTREAM_API_KEY")
                .ok()
                .or_else(|| std::env::var("OPENAI_API_KEY").ok()),
        }
    }
}

/// Single active managed runtime state guarded by a mutex so backend switches never collide on VRAM.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActiveRuntimeState {
    pub backend: Option<String>,
    pub model: Option<String>,
    pub endpoint: Option<String>,
    pub vram_lock_held: bool,
}

/// Shared daemon state accessed by connection handler tasks.
pub(crate) struct DaemonState {
    pub config: DaemonConfig,
    pub self_endpoint: String,
    pub started_at: Instant,
    pub client: reqwest::Client,
    pub runtime_lock: Mutex<ActiveRuntimeState>,
    pub gateway: Mutex<EvalGatewayState>,
}

/// Running daemon handle returned by [`spawn_daemon`].
#[derive(Debug)]
pub struct DaemonHandle {
    pub addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<Result<()>>,
}

impl DaemonHandle {
    /// Signal graceful shutdown and wait for the accept loop to exit.
    pub async fn shutdown(mut self) -> Result<()> {
        if let Some(tx) = self.shutdown_tx.take()
            && tx.send(()).is_err()
        {
            eprintln!("[daemon] shutdown receiver already closed");
        }
        self.task.await.context("daemon task panicked")?
    }
}

/// Bind and spawn the local proxy daemon on `config.host:config.port`.
pub async fn spawn_daemon(config: DaemonConfig) -> Result<DaemonHandle> {
    let bind_addr = format!("{}:{}", config.host, config.port);
    let listener = TcpListener::bind(&bind_addr)
        .await
        .with_context(|| format!("failed to bind helix daemon on {bind_addr}"))?;
    let addr = listener.local_addr()?;
    let self_endpoint = format!("http://{addr}");

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(120))
        .build()?;

    let gateway = EvalGatewayState::new(
        config.admin_token.clone(),
        config.upstream_api_key.clone(),
        config.transactions_log.clone(),
        config.max_tokens_per_key,
        config.max_usd_per_key,
    );
    let state = Arc::new(DaemonState {
        config,
        self_endpoint,
        started_at: Instant::now(),
        client,
        runtime_lock: Mutex::new(ActiveRuntimeState::default()),
        gateway: Mutex::new(gateway),
    });

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let task = tokio::spawn(server::accept_loop(listener, state, shutdown_rx));

    Ok(DaemonHandle {
        addr,
        shutdown_tx: Some(shutdown_tx),
        task,
    })
}
