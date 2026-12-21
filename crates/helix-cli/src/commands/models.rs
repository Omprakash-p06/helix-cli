//! `helix models` handlers: list, sync, inspect, pull, and bench.

use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio::io::AsyncWriteExt;

use anyhow::{Context, Result};
use futures_util::stream::StreamExt;
use helix_core::model_hub::catalog::default_catalog_path;
use helix_core::model_hub::ranker::rank_catalog;
use helix_core::model_hub::{ModelCatalog, detect_hardware, fetch_orchestration_spec};
use serde_json::{Value, json};

use crate::cli::{ModelsAction, ModelsArgs};

/// Default local runtime endpoint used by `bench`.
const DEFAULT_RUNTIME_URL: &str = "http://127.0.0.1:10100";
/// Free-space floor enforced before and during downloads.
const DISK_SAFETY_BUFFER_GB: f32 = 5.0;

/// Output format for a `helix models` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output {
    Human,
    Json,
}

impl Output {
    fn is_json(self) -> bool {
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
        ModelsAction::Sync => sync(output),
        ModelsAction::Inspect { repo_id } => inspect(&repo_id, output).await,
        ModelsAction::Pull { repo_id, quant } => pull(&repo_id, &quant, output).await,
        ModelsAction::Bench { repo_id } => bench(&repo_id, output).await,
    }
}

fn load_catalog() -> Result<ModelCatalog> {
    let catalog = ModelCatalog::open()?;
    if catalog.list_models()?.is_empty() {
        catalog.seed_bundled()?;
    }
    Ok(catalog)
}

fn list(output: Output) -> Result<()> {
    let catalog = load_catalog()?;
    let records = catalog.list_models()?;
    let hardware = detect_hardware();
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
        "{:<52} {:>7} {:>7} {:>8} {:>7}",
        "repo_id", "score", "size_gb", "quant", "fits"
    );
    for model in &ranked {
        println!(
            "{:<52} {:>7.2} {:>7.1} {:>8} {:>7}",
            model.repo_id,
            model.score,
            model.size_gb,
            model.quant,
            if model.fits_disk { "yes" } else { "no" }
        );
    }
    Ok(())
}

fn sync(output: Output) -> Result<()> {
    let catalog = ModelCatalog::open()?;
    let count = catalog.seed_bundled()?;
    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "synced": count,
                "catalog": catalog.path(),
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

async fn pull(repo_id: &str, quant: &str, output: Output) -> Result<()> {
    let catalog = load_catalog()?;
    let record = catalog
        .get_model(repo_id)?
        .with_context(|| format!("{repo_id} is not in the catalog; run `helix models sync`"))?;
    let size_gb = record
        .size_for_quant(quant)
        .with_context(|| format!("{repo_id} has no '{quant}' quantization"))?;

    let hardware = detect_hardware();
    if size_gb + DISK_SAFETY_BUFFER_GB > hardware.free_disk_gb {
        anyhow::bail!(
            "refusing to download {size_gb:.1} GB: it would leave less than \
             {DISK_SAFETY_BUFFER_GB:.0} GB free ({:.1} GB available)",
            hardware.free_disk_gb
        );
    }

    let candidates = record.gguf_candidates();
    let mut found: Option<(String, Vec<RemoteFile>)> = None;
    for candidate in &candidates {
        let files = match list_gguf_files(candidate, quant).await {
            Ok(files) => files,
            Err(err) => {
                // A missing or gated mirror must not abort the search.
                eprintln!("  [.] {candidate}: {err}");
                continue;
            }
        };
        let selection = select_gguf_files(files);
        if !selection.is_empty() {
            found = Some((candidate.clone(), selection));
            break;
        }
    }
    let (source_repo, files) = found.with_context(|| {
        format!(
            "no '{quant}' GGUF file found; tried {}",
            candidates.join(", ")
        )
    })?;

    let dest_dir = models_dir();
    tokio::fs::create_dir_all(&dest_dir).await?;
    let mut destinations = Vec::with_capacity(files.len());
    for file in &files {
        let filename = file
            .path
            .rsplit('/')
            .next()
            .unwrap_or("model.gguf")
            .to_string();
        let destination = dest_dir.join(&filename);
        download_file(&source_repo, &file.path, &destination).await?;
        destinations.push(destination);
    }
    let total_bytes: u64 = files.iter().map(|file| file.size).sum();

    if output.is_json() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "repo_id": repo_id,
                "gguf_repo": source_repo,
                "quant": quant,
                "path": destinations.first(),
                "paths": destinations,
                "bytes": total_bytes,
            }))?
        );
    } else {
        println!(
            "Downloaded {} ({:.1} GB) to {}",
            repo_id,
            bytes_as_gb(total_bytes),
            dest_dir.display()
        );
    }
    Ok(())
}

/// Choose the files that make up one quantization.
///
/// A single-file GGUF is preferred; when the quant is only published split into
/// shards, every shard is needed for the model to load, so all are downloaded.
fn select_gguf_files(files: Vec<RemoteFile>) -> Vec<RemoteFile> {
    let single = files
        .iter()
        .filter(|file| !file.path.contains("-of-"))
        .max_by_key(|file| file.size)
        .cloned();
    if let Some(file) = single {
        return vec![file];
    }
    let mut shards = files;
    shards.sort_by(|a, b| a.path.cmp(&b.path));
    shards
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
        .send()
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

#[derive(Debug, Clone)]
struct RemoteFile {
    path: String,
    size: u64,
}

async fn list_gguf_files(repo_id: &str, quant: &str) -> Result<Vec<RemoteFile>> {
    let base = hf_base_url();
    let url = format!("{base}/api/models/{repo_id}/tree/main");
    let mut request = reqwest::Client::new().get(url);
    if let Some(token) = hf_token() {
        request = request.bearer_auth(token);
    }

    let tree: Value = request
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("Hugging Face repository tree is not valid JSON")?;

    let quant_marker = quant.to_lowercase();
    let files: Vec<RemoteFile> = tree
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let path = entry["path"].as_str()?;
                    let lower = path.to_lowercase();
                    if !lower.ends_with(".gguf") || !lower.contains(&quant_marker) {
                        return None;
                    }
                    Some(RemoteFile {
                        path: path.to_string(),
                        size: entry["size"].as_u64().unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(files)
}

async fn download_file(repo_id: &str, remote_path: &str, destination: &Path) -> Result<()> {
    let url = format!(
        "{}/{repo_id}/resolve/main/{remote_path}",
        hf_base_url().trim_end_matches('/')
    );
    let mut request = reqwest::Client::new().get(url);
    if let Some(token) = hf_token() {
        request = request.bearer_auth(token);
    }

    let response = request.send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(destination).await?;
    let mut stream = response.bytes_stream();

    let transferred = async {
        while let Some(chunk) = stream.next().await {
            ensure_disk_headroom()?;
            let bytes = chunk?;
            file.write_all(&bytes).await?;
        }
        file.flush().await?;
        Ok::<(), anyhow::Error>(())
    }
    .await;

    drop(file);
    if transferred.is_err()
        && let Err(err) = tokio::fs::remove_file(destination).await
    {
        eprintln!("  [!] Could not remove partial download: {err}");
    }
    transferred
}

fn ensure_disk_headroom() -> Result<()> {
    let free_gb = free_disk_gb();
    if free_gb < DISK_SAFETY_BUFFER_GB {
        anyhow::bail!(
            "aborting download: only {free_gb:.1} GB free, below the {DISK_SAFETY_BUFFER_GB:.0} GB safety buffer"
        );
    }
    Ok(())
}

/// Free space on the volume that receives the download.
fn free_disk_gb() -> f32 {
    helix_core::model_hub::profiler::free_disk_gb_for(&models_dir())
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Download sizes are display values; f64 precision is sufficient"
)]
fn bytes_as_gb(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000_000.0
}

fn hf_base_url() -> String {
    std::env::var("HELIX_HF_BASE_URL").unwrap_or_else(|_| "https://huggingface.co".to_string())
}

fn hf_token() -> Option<String> {
    std::env::var("HF_TOKEN")
        .ok()
        .filter(|token| !token.is_empty())
}

fn models_dir() -> PathBuf {
    default_catalog_path()
        .parent()
        .map(|parent| parent.join("models"))
        .unwrap_or_else(|| PathBuf::from("models"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64) -> RemoteFile {
        RemoteFile {
            path: path.to_string(),
            size,
        }
    }

    #[test]
    fn a_single_gguf_beats_a_shard_set() {
        let selection = select_gguf_files(vec![
            file("m-q4_k_m-00001-of-00002.gguf", 3_900),
            file("m-q4_k_m.gguf", 4_700),
            file("m-q4_k_m-00002-of-00002.gguf", 800),
        ]);
        assert_eq!(selection.len(), 1);
        assert_eq!(selection[0].path, "m-q4_k_m.gguf");
    }

    #[test]
    fn a_sharded_quant_downloads_every_shard_in_order() {
        let selection = select_gguf_files(vec![
            file("m-q4_k_m-00002-of-00002.gguf", 800),
            file("m-q4_k_m-00001-of-00002.gguf", 3_900),
        ]);
        assert_eq!(selection.len(), 2);
        assert_eq!(selection[0].path, "m-q4_k_m-00001-of-00002.gguf");
        assert_eq!(selection[1].path, "m-q4_k_m-00002-of-00002.gguf");
    }
}
