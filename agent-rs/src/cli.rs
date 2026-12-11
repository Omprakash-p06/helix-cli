//! Command-line surface for the `helix-agent` binary.

use agent_rs::tui::api::TuiLayoutMode;
use clap::Parser;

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

    /// Initial TUI layout.
    #[arg(
        long,
        value_name = "MODE",
        value_parser = ["wide", "compact"],
        default_value = "wide"
    )]
    pub layout: String,
}

impl Cli {
    pub fn layout_mode(&self) -> TuiLayoutMode {
        TuiLayoutMode::from_str_or_default(&self.layout)
    }
}
