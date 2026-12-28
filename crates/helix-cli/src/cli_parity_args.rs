//! CLI argument structs for `models offload` and `runtime` subcommands.

use clap::{Args, Subcommand};

/// Arguments for `helix-agent models offload`.
#[derive(Debug, Args)]
pub struct OffloadArgs {
    #[command(subcommand)]
    pub action: OffloadAction,
}

/// `helix-agent models offload` subcommands.
#[derive(Debug, Subcommand)]
pub enum OffloadAction {
    /// Show saved offload settings, detected hardware/storage class, and computed VRAM/RAM/SSD split.
    Show {
        /// Optional model repo id to inspect per-model overrides and computed split.
        #[arg(long)]
        model: Option<String>,
    },
    /// Update saved offload settings (shared with Rune GUI's `offload_config.json`).
    Set(Box<OffloadSetArgs>),
    /// Reset offload settings back to default `Auto` configuration.
    Reset {
        /// Optional model repo id to clear only that model's override.
        #[arg(long)]
        model: Option<String>,
    },
}

/// Flags for `helix-agent models offload set`.
#[derive(Debug, Args)]
pub struct OffloadSetArgs {
    /// Apply settings to a specific model repo id instead of the global default.
    #[arg(long)]
    pub model: Option<String>,
    /// Tiering preset: `auto`, `gpu`, `ram`, or `ssd`.
    #[arg(long)]
    pub preset: Option<String>,
    /// Preferred runtime backend: `auto`, `llamacpp`, `magnitude`, or `oktin`.
    #[arg(long)]
    pub backend: Option<String>,
    /// VRAM safety headroom in MiB (`-fitt`).
    #[arg(long)]
    pub vram_margin_mib: Option<u32>,
    /// Explicit GPU layer count (`-ngl`).
    #[arg(long)]
    pub gpu_layers: Option<u32>,
    /// MoE expert offload mode: `autofit`, `cmoe`, `layers:N`, or `off`.
    #[arg(long)]
    pub moe_mode: Option<String>,
    /// MoE expert cache size in MiB (`--moe-cache-mib`).
    #[arg(long)]
    pub moe_cache_mib: Option<u32>,
    /// Weight loading mode: `auto`, `mmap`, `dio`, or `mlock`.
    #[arg(long)]
    pub load_mode: Option<String>,
    /// KV-cache quantization: `q8_0`, `q4_0`, or `f16`.
    #[arg(long)]
    pub kv_quant: Option<String>,
    /// Enable or disable SSD prompt/KV cache: `on` or `off`.
    #[arg(long)]
    pub ssd_cache: Option<String>,
    /// Enable or disable PLE/Engram CPU table offload: `on` or `off`.
    #[arg(long)]
    pub ple_offload: Option<String>,
    /// Enable or disable battery SSD guard: `on` or `off`.
    #[arg(long)]
    pub battery_guard: Option<String>,
}

/// Arguments for `helix-agent runtime`.
#[derive(Debug, Args)]
pub struct RuntimeArgs {
    /// Emit machine-readable JSON.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub action: RuntimeAction,
}

/// `helix-agent runtime` subcommands.
#[derive(Debug, Subcommand)]
pub enum RuntimeAction {
    /// Show active local endpoints, loaded models, VRAM/RAM headroom, and power state.
    Status,
    /// Start the configured local runtime backend with saved offload settings.
    Start {
        /// Optional model repo id or path to a local `.gguf` file.
        model: Option<String>,
        /// Loopback port for the managed backend (default: 8080 for llama-server).
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
    /// Stop the managed local runtime process started by Helix.
    Stop,
    /// Restart the managed local runtime process with updated offload settings.
    Restart {
        /// Optional model repo id or path to a local `.gguf` file.
        model: Option<String>,
        /// Loopback port for the managed backend (default: 8080 for llama-server).
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
}

/// Arguments for `helix-agent daemon`.
#[derive(Debug, Args)]
pub struct DaemonArgs {
    /// Loopback bind host (default: `127.0.0.1`).
    #[arg(long, default_value = "127.0.0.1")]
    pub host: String,
    /// Bind port (defaults to `HELIX_DAEMON_PORT` or `10101`).
    #[arg(long)]
    pub port: Option<u16>,
    /// Explicit upstream OpenAI-compatible base URL (e.g. `http://127.0.0.1:8080`).
    #[arg(long)]
    pub upstream: Option<String>,
    /// Enable strict byte-transparent `--eval-gateway` mode with scoped trial keys and JSONL logging.
    #[arg(long)]
    pub eval_gateway: bool,
    /// Path to append verbatim `transactions.jsonl` records in eval-gateway mode.
    #[arg(long)]
    pub transactions_log: Option<std::path::PathBuf>,
    /// Default per-key total token budget cap in eval-gateway mode.
    #[arg(long)]
    pub max_tokens_per_key: Option<u64>,
    /// Default per-key USD budget cap in eval-gateway mode.
    #[arg(long)]
    pub max_usd_per_key: Option<f64>,
    /// Admin bearer token protecting `POST /admin/keys` (or set `HELIX_DAEMON_ADMIN_TOKEN`).
    #[arg(long)]
    pub admin_token: Option<String>,
}

/// Arguments for `helix-agent mcp-serve`.
#[derive(Debug, Args)]
pub struct McpServeArgs {
    /// Allow mutating Git tools (`git_commit_flow`, `git_branch_flow`, `git_remote_and_reset`).
    /// Denied by default for fail-closed safety.
    #[arg(long)]
    pub allow_mutating: bool,
}

/// Parse an `on`/`off` CLI toggle string.
pub fn parse_on_off(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}
