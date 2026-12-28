//! Command-line surface for the `helix-agent` binary.

use clap::{Args, Parser, Subcommand};

use crate::cli_parity_args::{DaemonArgs, McpServeArgs, OffloadArgs, RuntimeArgs};
use crate::tui::api::TuiLayoutMode;

/// Helix CLI: a local-first AI agent orchestrator.
#[derive(Debug, Parser)]
#[command(name = "helix-agent", version, about)]
pub struct Cli {
    /// Print the tamper-evident audit log and exit.
    #[arg(long)]
    pub audit_query: bool,

    /// Run a single prompt non-interactively (eval mode).
    #[arg(long, value_name = "PROMPT")]
    pub prompt: Option<String>,

    /// Print model reasoning (`<think>` / `<|channel>thought`) to stderr instead of collapsing it.
    #[arg(long)]
    pub show_thinking: bool,

    /// Initial TUI layout.
    #[arg(
        long,
        value_name = "MODE",
        value_parser = ["wide", "compact"],
        default_value = "wide"
    )]
    pub layout: String,

    /// Optional maintenance subcommand.
    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    pub fn layout_mode(&self) -> TuiLayoutMode {
        TuiLayoutMode::from_str_or_default(&self.layout)
    }
}

/// Top-level maintenance subcommands that run without initializing the agent.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Inspect, sync, and download local models.
    Models(ModelsArgs),
    /// Manage the local inference runtime lifecycle (`status`, `start`, `stop`, `restart`).
    Runtime(RuntimeArgs),
    /// Run the local OpenAI-compatible proxy daemon (`127.0.0.1:10101`).
    Daemon(DaemonArgs),
    /// Run a stdio JSON-RPC 2.0 MCP server exposing repo, web, and Git tools.
    McpServe(McpServeArgs),
    /// Diagnose hardware, catalog, and runtime health.
    Doctor(DoctorArgs),
    /// Review the diff between two refs and optionally post it to a PR.
    Review(ReviewArgs),
}

/// Arguments for `helix review`.
#[derive(Debug, Args)]
pub struct ReviewArgs {
    /// Base git ref to diff from.
    #[arg(long, default_value = "HEAD~1")]
    pub base: String,

    /// Head git ref to diff to.
    #[arg(long, default_value = "HEAD")]
    pub head: String,

    /// Post the review to this pull request number (requires GITHUB_TOKEN).
    #[arg(long, value_name = "NUMBER")]
    pub post_pr: Option<u64>,

    /// Emit machine-readable JSON.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `helix doctor`.
#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Measure live tok/s and validate a synthetic tool call.
    #[arg(long)]
    pub probe_runtime: bool,

    /// Download a prebuilt `llama-server` sidecar when no runtime binary or
    /// local endpoint is available. Never compiles llama.cpp from source.
    #[arg(long)]
    pub install_runtime: bool,

    /// Check path detection and verified setup guidance for a specific runtime backend.
    #[arg(long, value_name = "BACKEND", value_parser = ["llamacpp", "magnitude", "oktin"])]
    pub runtime: Option<String>,

    /// Emit machine-readable JSON.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `helix models`.
#[derive(Debug, Args)]
pub struct ModelsArgs {
    /// Emit machine-readable JSON.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub action: ModelsAction,
}

/// `helix models` subcommands.
#[derive(Debug, Subcommand)]
pub enum ModelsAction {
    /// Rank catalog models for this machine.
    List,
    /// Sync bundled manifest and live trending Hugging Face GGUF models.
    Sync,
    /// Search Hugging Face GGUF repositories live (or cached local catalog with `--local-only`).
    Search {
        /// Search query string (e.g. `qwen4`, `gemma 4`).
        query: String,
        /// Search only the local cached catalog (no Hugging Face API requests).
        #[arg(long)]
        local_only: bool,
        /// Query the live Hugging Face Hub API (default when online; kept for compatibility).
        #[arg(long)]
        remote: bool,
        /// Pick a numbered search result interactively and download it immediately.
        #[arg(short = 'p', long)]
        pull: bool,
    },
    /// Show the Hugging Face orchestration spec for a model.
    Inspect {
        /// Hugging Face repository id, e.g. `unsloth/Qwen3.5-4B-GGUF`.
        repo_id: String,
    },
    /// List every `.gguf` quantization in a Hugging Face repo with fit and compatibility hints.
    Quants {
        /// Hugging Face repository id, e.g. `unsloth/Qwen3.5-4B-GGUF`.
        repo_id: String,
        /// Include auxiliary `.gguf` artifacts (`mmproj`, `vision`, `draft`, etc.).
        #[arg(long)]
        include_aux: bool,
    },
    /// Read, update, or reset 3-tier offload configuration (`offload_config.json`).
    Offload(OffloadArgs),
    /// Download any Hugging Face GGUF repo (`<org>/<repo>[:quant]`) after disk-safety check.
    Pull {
        /// Hugging Face repository id, optionally with `:quant` suffix.
        repo_id: String,
        /// Optional quantization override (defaults to hardware-selected quant).
        #[arg(long)]
        quant: Option<String>,
    },
    /// Compute a 3-tier VRAM / RAM / NVMe SSD offload plan and runtime flags.
    Plan {
        /// Model repo id or partial name (e.g. `unsloth/Qwen4-35B-A3B-GGUF`).
        model: String,
        /// Offload preset: `auto`, `gpu`, `ram`, or `ssd`.
        #[arg(long, default_value = "auto")]
        preset: String,
    },
    /// Generate an updated `model_catalog.json` seed manifest from live HF Hub discovery.
    GenerateSeed {
        /// Output JSON file path.
        #[arg(long, default_value = "crates/helix-core/data/model_catalog.json")]
        out: std::path::PathBuf,
        /// Minimum verified GGUF models required before writing the manifest.
        #[arg(long, default_value_t = 10)]
        min_models: usize,
    },
    /// Measure live tokens/second against the local runtime.
    Bench {
        /// Model name/id served by the local runtime.
        repo_id: String,
    },
}
