//! `helix models` handlers: list, sync, inspect, generate-seed, and bench.

use std::time::Instant;

use anyhow::{Context, Result};
use helix_core::model_hub::ranker::rank_catalog;
use helix_core::model_hub::{
    ForceSync, IncludeAux, ModelCatalog, ModelRecord, fetch_orchestration_spec,
    fetch_trending_models, governor::HardwareGovernor, hf_token, read_curated_seed_file,
    remote_catalog_url, sync_catalog_with_discovery, sync_remote_manifest,
    write_seed_manifest_file,
};
use helix_core::network::CheckedRequest;
use serde_json::{Value, json};

use crate::cli::{ModelsAction, ModelsArgs};

use super::models_search::{LocalityFlag, PullOption, plan_model, pull, search};

/// Default local runtime endpoint used by `bench`.
const DEFAULT_RUNTIME_URL: &str = "http://127.0.0.1:10100";

/// Output format for a `helix models` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Human,
    Json,
}

impl Output {
    pub(super) fn is_json(self) -> bool {
        matches!(self, Self::Json)
    }
}

/// Dispatch a `helix models` subcommand.
pub async fn run(args: ModelsArgs) -> Result<()> {
    let output = if args.json {
        Output::Json
    } else {
        Output::Human
    };
    match args.action {
        ModelsAction::List => list(output),
        ModelsAction::Sync => sync(output).await,
        ModelsAction::Search {
            query,
            local_only,
            remote: _,
            pull: do_pull,
        } => {
            let locality = if local_only {
                LocalityFlag::LocalOnly
            } else {
                LocalityFlag::DefaultLive
            };
            let pull_opt = if do_pull {
                PullOption::InteractivePull
            } else {
                PullOption::DisplayOnly
            };
            search(&query, locality, pull_opt, output).await
        }
        ModelsAction::Inspect { repo_id } => inspect(&repo_id, output).await,
        ModelsAction::Quants {
            repo_id,
            include_aux,
        } => {
            let aux = if include_aux {
                IncludeAux::IncludeAll
            } else {
                IncludeAux::MainOnly
            };
            super::models_quants::quants(&repo_id, aux, output).await
        }
        ModelsAction::Offload(offload_args) => super::models_offload::run(offload_args, output),
        ModelsAction::Pull { repo_id, quant } => pull(&repo_id, quant.as_deref(), output).await,
        ModelsAction::Plan { model, preset } => plan_model(&model, &preset, output),
        ModelsAction::GenerateSeed { out, min_models } => {
            generate_seed(&out, min_models, output).await
        }
        ModelsAction::Bench { repo_id } => bench(&repo_id, output).await,
    }
}

pub(super) fn load_catalog() -> Result<ModelCatalog> {
    let catalog = ModelCatalog::open()?;
    catalog.ensure_seed_current()?;
    Ok(catalog)
}

fn list(output: Output) -> Result<()> {
    let catalog = load_catalog()?;
    let records = catalog.list_models()?;
    let hardware = HardwareGovernor::probe().ranking_profile();
    let ranked = rank_catalog(&hardware, &records);

    if output.is_json() {
        let payload = json!({
            "catalog": catalog.path(),
            "hardware": hardware,
            "models": ranked,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    println!(
        "Hardware: {} cores | {:.1} GB RAM | {:.1} GB VRAM | {:.1} GB free disk | {}",
        hardware.cpu_cores,
        hardware.ram_gb,
        hardware.vram_gb,
        hardware.free_disk_gb,
        if hardware.on_battery {
            "battery"
        } else {
            "AC power"
        }
    );
    println!(
        "{:<42} {:>7} {:>7} {:>10} {:>10} {:>6}",
        "repo_id", "score", "size_gb", "quant", "fit", "tok/s"
    );
    for model in &ranked {
        println!(
            "{:<42} {:>7.2} {:>7.1} {:>10} {:>10} {:>6.1}",
            model.repo_id,
            model.score,
            model.size_gb,
            model.quant,
            model.fit_mode.badge(),
            model.est_tok_per_sec,
        );
    }
    Ok(())
}

async fn sync(output: Output) -> Result<()> {
    let catalog = ModelCatalog::open()?;
    let remote_url = remote_catalog_url();
    if let Err(err) = sync_remote_manifest(&catalog, &remote_url).await {
        eprintln!("[models] Remote manifest sync skipped ({err}); continuing with local/HF sync.");
    }
    let count = sync_catalog_with_discovery(&catalog, ForceSync::ForceNow).await?;
    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "synced": count,
                "catalog": catalog.path(),
                "remote_url": remote_url,
            }))?
        );
    } else {
        println!(
            "Synced {count} catalog models into {}",
            catalog.path().display()
        );
    }
    Ok(())
}

async fn generate_seed(out: &std::path::Path, min_models: usize, output: Output) -> Result<()> {
    let out_read = out.to_path_buf();
    let curated = tokio::task::spawn_blocking(move || read_curated_seed_file(&out_read)).await?;
    let mut merged = std::collections::BTreeMap::<String, ModelRecord>::new();
    for rec in curated {
        merged.insert(rec.repo_id.clone(), rec);
    }
    let discovered = fetch_trending_models().await?;
    for rec in discovered.into_iter().take(24) {
        merged.entry(rec.repo_id.clone()).or_insert(rec);
    }
    let records: Vec<ModelRecord> = merged.into_values().collect();
    anyhow::ensure!(
        records.len() >= min_models,
        "Refusing to overwrite seed manifest: only {} verified models found (minimum {min_models})",
        records.len()
    );
    let out_write = out.to_path_buf();
    let count = records.len();
    tokio::task::spawn_blocking(move || write_seed_manifest_file(&out_write, &records)).await??;
    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "written": count,
                "path": out,
            }))?
        );
    } else {
        println!("Wrote {count} verified GGUF models to {}", out.display());
    }
    Ok(())
}

async fn inspect(repo_id: &str, output: Output) -> Result<()> {
    let catalog = ModelCatalog::open()?;
    let profile = match fetch_orchestration_spec(repo_id, hf_token().as_deref()).await {
        Ok(profile) => {
            catalog.store_spec(&profile)?;
            profile
        }
        Err(err) => match catalog.get_spec(repo_id)? {
            Some(cached) => {
                eprintln!("[models] Network fetch failed ({err}); using cached spec.");
                cached
            }
            None => {
                return Err(
                    err.context(format!("could not fetch orchestration spec for {repo_id}"))
                );
            }
        },
    };

    if output.is_json() {
        println!("{}", serde_json::to_string_pretty(&profile)?);
    } else {
        println!("repo_id:       {}", profile.repo_id);
        println!("max_context:   {}", profile.max_context);
        println!("is_moe:        {}", profile.is_moe);
        println!("tool_format:   {:?}", profile.tool_format);
        println!("temperature:   {:.2}", profile.temperature);
        println!("top_p:         {:.2}", profile.top_p);
    }
    Ok(())
}

async fn bench(repo_id: &str, output: Output) -> Result<()> {
    let base_url =
        std::env::var("HELIX_RUNTIME_URL").unwrap_or_else(|_| DEFAULT_RUNTIME_URL.to_string());
    let url = format!("{}/v1/chat/completions", base_url.trim_end_matches('/'));
    let client = reqwest::Client::new();

    let request = json!({
        "model": repo_id,
        "messages": [{ "role": "user", "content": "Reply with the single word: ready" }],
        "max_tokens": 32,
        "temperature": 0.0,
        "stream": false
    });

    let started = Instant::now();
    let response = client
        .post(&url)
        .json(&request)
        .timeout(std::time::Duration::from_secs(120))
        .send_checked()
        .await
        .with_context(|| {
            format!(
                "runtime not reachable at {base_url}; start `magnitude serve` or run `helix doctor`"
            )
        })?;
    let elapsed_s = started.elapsed().as_secs_f32();
    let body: Value = response.error_for_status()?.json().await?;
    let tok_per_sec = tokens_per_second(&body, elapsed_s);

    if let Ok(catalog) = ModelCatalog::open() {
        let report = json!({
            "repo_id": repo_id,
            "tok_per_sec": tok_per_sec,
            "elapsed_s": elapsed_s,
            "measured_at": chrono::Utc::now().to_rfc3339(),
        });
        if let Err(err) = catalog.store_probe(repo_id, &report) {
            eprintln!("[models] Could not persist probe: {err}");
        }
    }

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "repo_id": repo_id,
                "tok_per_sec": tok_per_sec,
                "elapsed_s": elapsed_s,
            }))?
        );
    } else {
        println!("{repo_id}: {tok_per_sec:.1} tok/s over {elapsed_s:.2}s");
    }
    Ok(())
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Completion token counts are far below f32's exact integer range"
)]
fn tokens_per_second(body: &Value, elapsed_s: f32) -> f32 {
    let completion_tokens = body["usage"]["completion_tokens"].as_f64().unwrap_or(0.0);
    if elapsed_s <= 0.0 {
        return 0.0;
    }
    completion_tokens as f32 / elapsed_s
}
