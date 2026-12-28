//! `helix models search`, `pull`, and `plan` handlers.

use std::io::{IsTerminal, Write};

use anyhow::{Context, Result};
use helix_core::model_hub::ranker::rank_catalog;
use helix_core::model_hub::{
    DownloadRequest, MagnitudeAvailability, ModelSpec, OffloadPreset, OffloadStore,
    compute_offload_plan, detect_storage_class, download_model, fetch_arbitrary_repo,
    governor::HardwareGovernor, models_dir, search_remote_gguf, select_quant,
};
use serde_json::json;

use super::models::{Output, load_catalog};

/// Effective search backend resolved from CLI flags and offline mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    Local,
    Remote,
}

/// Interactive pull mode for `helix models search --pull`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullOption {
    DisplayOnly,
    InteractivePull,
}

/// CLI locality preference for `helix models search`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalityFlag {
    DefaultLive,
    LocalOnly,
}

/// Runtime network state for `resolve_search_scope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkState {
    Online,
    Offline,
}

/// Resolve whether `models search` queries live Hugging Face or stays local-only.
///
/// Online defaults to live Hugging Face search unless `--local-only` or `--offline` is set.
pub fn resolve_search_scope(locality: LocalityFlag, net: NetworkState) -> SearchScope {
    match (locality, net) {
        (LocalityFlag::LocalOnly, _) | (_, NetworkState::Offline) => SearchScope::Local,
        (LocalityFlag::DefaultLive, NetworkState::Online) => SearchScope::Remote,
    }
}

pub(super) async fn search(
    query: &str,
    locality: LocalityFlag,
    pull_opt: PullOption,
    output: Output,
) -> Result<()> {
    let net = if helix_core::network::offline() {
        NetworkState::Offline
    } else {
        NetworkState::Online
    };
    let scope = resolve_search_scope(locality, net);
    let hardware = HardwareGovernor::probe().ranking_profile();
    let records = match scope {
        SearchScope::Remote => search_remote_gguf(query).await?,
        SearchScope::Local => {
            let needle = query.to_ascii_lowercase();
            load_catalog()?
                .list_models()?
                .into_iter()
                .filter(|r| {
                    r.repo_id.to_ascii_lowercase().contains(&needle)
                        || r.family.to_ascii_lowercase().contains(&needle)
                })
                .collect()
        }
    };
    let ranked = rank_catalog(&hardware, &records);
    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "query": query,
                "remote": scope == SearchScope::Remote,
                "models": ranked,
            }))?
        );
        return Ok(());
    }
    if ranked.is_empty() {
        println!("No models matched '{query}'.");
        return Ok(());
    }
    for (idx, model) in ranked.iter().enumerate() {
        println!(
            "[{:>2}] {:<42} {:>10} {:>6.1} GB  {}",
            idx + 1,
            model.repo_id,
            model.quant,
            model.size_gb,
            model.fit_mode.badge()
        );
    }
    if let Some(first) = ranked.first() {
        println!(
            "\nHint: download any model with `helix-agent models pull {}`",
            first.repo_id
        );
    }

    if pull_opt == PullOption::InteractivePull {
        if !std::io::stdin().is_terminal() {
            if let Some(first) = ranked.first() {
                println!(
                    "Non-interactive stdin detected; run: helix-agent models pull {}",
                    first.repo_id
                );
            }
            return Ok(());
        }
        let max_n = ranked.len();
        let choice = tokio::task::spawn_blocking(move || prompt_selection(max_n)).await??;
        if let Some(idx) = choice
            && let Some(selected) = ranked.get(idx)
        {
            let quant = (selected.quant != "n/a").then_some(selected.quant.as_str());
            pull(&selected.repo_id, quant, output).await?;
        }
    }
    Ok(())
}

fn prompt_selection(max_n: usize) -> Result<Option<usize>> {
    print!("Select model number [1-{max_n}] to download (or 'q' to cancel): ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("q") {
        println!("Cancelled.");
        return Ok(None);
    }
    let picked = trimmed
        .parse::<usize>()
        .ok()
        .filter(|&n| n >= 1 && n <= max_n)
        .with_context(|| format!("invalid selection '{trimmed}'; expected 1..={max_n}"))?;
    Ok(Some(picked - 1))
}

pub(super) async fn pull(raw_spec: &str, quant_flag: Option<&str>, output: Output) -> Result<()> {
    let (repo_id, suffix_quant) = match raw_spec.split_once(':') {
        Some((repo, q)) if !q.trim().is_empty() => (repo.trim(), Some(q.trim())),
        _ => (raw_spec.trim(), None),
    };
    let desired_quant = quant_flag.or(suffix_quant);

    let catalog = load_catalog()?;
    let hw = HardwareGovernor::probe().ranking_profile();
    let record = match catalog.get_model(repo_id)? {
        Some(existing) => existing,
        None => {
            let discovered = fetch_arbitrary_repo(repo_id).await?;
            catalog.upsert_model(&discovered)?;
            discovered
        }
    };

    let selected_quant = match desired_quant {
        Some(q) => q.to_string(),
        None => select_quant(&record, &hw)
            .map(|(q, _)| q)
            .unwrap_or_else(|| "Q4_K_M".to_string()),
    };

    let request = match DownloadRequest::from_record(&record, &selected_quant) {
        Ok(req) => req,
        Err(_) => DownloadRequest::new(record.repo_id.clone(), selected_quant, 4.0),
    };
    drop(catalog);
    let outcome = download_model(request, |_| {}, Default::default()).await?;

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "repo_id": outcome.repo_id,
                "gguf_repo": outcome.gguf_repo,
                "quant": outcome.quant,
                "path": outcome.paths.first(),
                "paths": outcome.paths,
                "bytes": outcome.bytes,
            }))?
        );
    } else {
        println!(
            "Downloaded {} ({:.1} GB) to {}",
            outcome.repo_id,
            bytes_as_gb(outcome.bytes),
            models_dir().display()
        );
    }
    Ok(())
}

pub(super) fn plan_model(model_query: &str, preset_raw: &str, output: Output) -> Result<()> {
    let preset = OffloadPreset::parse(preset_raw)
        .with_context(|| format!("invalid --preset '{preset_raw}'; use auto, gpu, ram, or ssd"))?;
    let catalog = load_catalog()?;
    let records = catalog.list_models()?;
    let needle = model_query.to_ascii_lowercase();
    let record = records
        .iter()
        .find(|r| r.repo_id.eq_ignore_ascii_case(model_query))
        .or_else(|| {
            records
                .iter()
                .find(|r| r.repo_id.to_ascii_lowercase().contains(&needle))
        })
        .with_context(|| format!("model '{model_query}' not found in catalog"))?;

    let hw = HardwareGovernor::probe().ranking_profile();
    let (quant, size_gb) = select_quant(record, &hw).unwrap_or_else(|| ("Q4_K_M".into(), 4.0));
    let spec = ModelSpec::from_record(record, quant, size_gb);
    let mut cfg = OffloadStore::load().config_for(&record.repo_id);
    cfg.preset = preset;
    let mag =
        if helix_core::runtime::find_runtime_binary(helix_core::runtime::MAGNITUDE_BIN).is_some() {
            MagnitudeAvailability::Installed
        } else {
            MagnitudeAvailability::NotInstalled
        };
    let plan = compute_offload_plan(&hw, &spec, &cfg, detect_storage_class(), mag);

    if output.is_json() {
        println!("{}", serde_json::to_string_pretty(&plan)?);
        return Ok(());
    }

    println!(
        "Model:    {} ({}, {:.1} GB)",
        spec.repo_id, spec.quant, spec.size_gb
    );
    println!(
        "Backend:  {} ({})",
        plan.active_backend.label(),
        plan.effective_preset.label()
    );
    println!("Storage:  {}", plan.storage_class.label());
    println!(
        "Split:    VRAM {} MiB | RAM {} MiB | SSD {} MiB | ~{:.1} tok/s",
        plan.vram_mib, plan.ram_mib, plan.ssd_mib, plan.estimated_tok_s
    );
    for w in &plan.warnings {
        println!("Warning:  {}", w.message());
    }
    println!("Command:  {}", plan.preview_command);
    Ok(())
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Download sizes are display values; f64 precision is sufficient"
)]
fn bytes_as_gb(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_scope_defaults_to_live_online_and_respects_local_only_and_offline() {
        assert_eq!(
            resolve_search_scope(LocalityFlag::DefaultLive, NetworkState::Online),
            SearchScope::Remote
        );
        assert_eq!(
            resolve_search_scope(LocalityFlag::LocalOnly, NetworkState::Online),
            SearchScope::Local
        );
        assert_eq!(
            resolve_search_scope(LocalityFlag::DefaultLive, NetworkState::Offline),
            SearchScope::Local
        );
        assert_eq!(
            resolve_search_scope(LocalityFlag::LocalOnly, NetworkState::Offline),
            SearchScope::Local
        );
    }
}
