//! `helix-agent models quants <org/repo>` handler.

use anyhow::Result;
use helix_core::model_hub::governor::HardwareGovernor;
use helix_core::model_hub::{IncludeAux, fetch_repo_quant_files, recommended_pull_entry};
use serde_json::json;

use super::models::Output;

pub(super) async fn quants(repo_id: &str, include_aux: IncludeAux, output: Output) -> Result<()> {
    let hw = HardwareGovernor::probe().ranking_profile();
    let entries = fetch_repo_quant_files(repo_id, &hw, include_aux).await?;

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "repo_id": repo_id,
                "hardware": hw,
                "quants": entries,
            }))?
        );
        return Ok(());
    }

    if entries.is_empty() {
        println!("No GGUF files found in '{repo_id}'.");
        return Ok(());
    }

    println!(
        "{:<44} {:<11} {:>7} {:<10} {:>6}  notes",
        "filename", "quant", "size_gb", "fit", "tok/s"
    );
    for entry in &entries {
        let note = entry.compat_note.as_deref().unwrap_or("");
        println!(
            "{:<44} {:<11} {:>7.2} {:<10} {:>6.1}  {}",
            truncate_left(&entry.filename, 44),
            entry.quant,
            entry.size_gb,
            entry.fit_mode.badge(),
            entry.est_tok_per_sec,
            note,
        );
    }
    if let Some(best) = recommended_pull_entry(&entries) {
        println!("\nPull command: {}", best.pull_command);
    }
    Ok(())
}

fn truncate_left(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let skip = count.saturating_sub(max_chars.saturating_sub(1));
    let tail: String = s.chars().skip(skip).collect();
    format!("…{tail}")
}
