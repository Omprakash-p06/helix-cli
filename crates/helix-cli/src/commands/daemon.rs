//! `helix-agent daemon` foreground local proxy server command (`127.0.0.1:10101`).

use std::path::PathBuf;

use anyhow::Result;
use helix_core::daemon::{DEFAULT_DAEMON_PORT, DaemonConfig, DaemonMode, spawn_daemon};
use helix_core::model_hub::catalog::data_dir;

use crate::cli_parity_args::DaemonArgs;

fn daemon_pid_path() -> PathBuf {
    data_dir().join("daemon.pid")
}

/// Run the foreground `helix daemon` server until `Ctrl+C`.
pub async fn run(args: DaemonArgs) -> Result<()> {
    let port = args.port.unwrap_or_else(|| {
        std::env::var("HELIX_DAEMON_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(DEFAULT_DAEMON_PORT)
    });
    let mode = if args.eval_gateway {
        DaemonMode::EvalGateway
    } else {
        DaemonMode::Standard
    };
    let admin_token = args
        .admin_token
        .or_else(|| std::env::var("HELIX_DAEMON_ADMIN_TOKEN").ok())
        .unwrap_or_else(|| "helix-local-admin".to_string());

    let cfg = DaemonConfig {
        host: args.host,
        port,
        upstream: args.upstream,
        mode,
        transactions_log: args.transactions_log,
        max_tokens_per_key: args.max_tokens_per_key,
        max_usd_per_key: args.max_usd_per_key,
        admin_token,
        upstream_api_key: std::env::var("HELIX_UPSTREAM_API_KEY")
            .ok()
            .or_else(|| std::env::var("OPENAI_API_KEY").ok()),
    };

    let handle = spawn_daemon(cfg).await?;
    let pid_path = daemon_pid_path();
    if let Some(parent) = pid_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&pid_path, std::process::id().to_string()).await?;

    eprintln!(
        "[helix-daemon] listening on http://{} (mode={}, pid={}). Press Ctrl+C to stop.",
        handle.addr,
        mode.as_str(),
        std::process::id()
    );

    if let Err(err) = tokio::signal::ctrl_c().await {
        eprintln!("[helix-daemon] ctrl_c listener error: {err}");
    }
    eprintln!("[helix-daemon] shutting down...");
    handle.shutdown().await?;
    if let Err(err) = tokio::fs::remove_file(&pid_path).await {
        eprintln!("[helix-daemon] could not remove PID file: {err}");
    }
    Ok(())
}
