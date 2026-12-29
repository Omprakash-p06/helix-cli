//! In-process model downloads from Hugging Face with progress and cancellation.
//!
//! Both the CLI (`helix models pull`) and the desktop GUI share this module so
//! downloads work without an external `helix-agent` binary on `PATH`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use futures_util::stream::StreamExt;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::catalog::{ModelRecord, default_catalog_path};
use super::profiler::free_disk_gb_for;
use super::ranker::DISK_SAFETY_BUFFER_GB;

/// Progress emitted while streaming one or more GGUF files.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadProgress {
    pub repo_id: String,
    pub file: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

impl DownloadProgress {
    /// Fraction of the total download completed in `0.0..=1.0`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "Byte counts are UI progress values; f32 precision is sufficient"
    )]
    pub fn fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            let done = self.downloaded_bytes.min(self.total_bytes) as f32;
            done / self.total_bytes as f32
        }
    }
}

/// Outcome of a completed model download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadOutcome {
    pub repo_id: String,
    pub gguf_repo: String,
    pub quant: String,
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
}

/// Everything needed to resolve and download one quantization.
#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub repo_id: String,
    pub candidates: Vec<String>,
    pub quant: String,
    pub size_gb: f32,
}

impl DownloadRequest {
    /// Build a request for a catalog record, validating that the quant exists.
    pub fn from_record(record: &ModelRecord, quant: &str) -> Result<Self> {
        let size_gb = record
            .size_for_quant(quant)
            .with_context(|| format!("{} has no '{quant}' quantization", record.repo_id))?;
        Ok(Self {
            repo_id: record.repo_id.clone(),
            candidates: record.gguf_candidates(),
            quant: quant.to_string(),
            size_gb,
        })
    }

    /// Build a request from an explicit repo id and expected size.
    pub fn new(repo_id: impl Into<String>, quant: impl Into<String>, size_gb: f32) -> Self {
        let repo_id = repo_id.into();
        let mut candidates = vec![repo_id.clone()];
        if !repo_id.ends_with("-GGUF") {
            candidates.push(format!("{repo_id}-GGUF"));
        }
        Self {
            repo_id,
            candidates,
            quant: quant.into(),
            size_gb,
        }
    }
}

/// A file exposed by the Hugging Face repository tree API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub path: String,
    pub size: u64,
}

/// Directory that stores downloaded GGUF files.
pub fn models_dir() -> PathBuf {
    default_catalog_path()
        .parent()
        .map(|parent| parent.join("models"))
        .unwrap_or_else(|| PathBuf::from("models"))
}

/// Base URL for Hugging Face requests (`HELIX_HF_BASE_URL` override).
pub fn hf_base_url() -> String {
    std::env::var("HELIX_HF_BASE_URL")
        .unwrap_or_else(|_| "https://huggingface.co".to_string())
        .trim_end_matches('/')
        .to_string()
}

/// Optional bearer token from `HF_TOKEN`.
pub fn hf_token() -> Option<String> {
    std::env::var("HF_TOKEN")
        .ok()
        .filter(|token| !token.is_empty())
}

/// Pick the files that make up one quantization.
///
/// A single-file GGUF is preferred; when the quant is only published split into
/// shards, only the shards belonging to the single chosen shard group are returned
/// (never mixing shards from different quantizations).
pub fn select_gguf_files(files: Vec<RemoteFile>) -> Vec<RemoteFile> {
    if let Some(single) = files
        .iter()
        .filter(|file| !file.path.contains("-of-"))
        .max_by_key(|file| file.size)
        .map(|file| RemoteFile {
            path: file.path.to_owned(),
            size: file.size,
        })
    {
        return vec![single];
    }
    let mut groups: std::collections::BTreeMap<String, Vec<RemoteFile>> =
        std::collections::BTreeMap::new();
    for file in files {
        let prefix = file
            .path
            .rsplit_once("-of-")
            .and_then(|(left, _)| left.rsplit_once('-').map(|(stem, _)| stem.to_string()))
            .unwrap_or_else(|| file.path.to_owned());
        groups.entry(prefix).or_default().push(file);
    }
    let mut best = groups.into_values().next().unwrap_or_default();
    best.sort_by(|a, b| a.path.cmp(&b.path));
    best
}

/// List GGUF files in `repo_id` whose path contains `quant`.
pub async fn list_gguf_files(
    client: &reqwest::Client,
    base_url: &str,
    token: Option<&str>,
    repo_id: &str,
    quant: &str,
) -> Result<Vec<RemoteFile>> {
    let url = format!("{base_url}/api/models/{repo_id}/tree/main?recursive=true");
    let tree: Value = super::hf_discovery::get_following_redirects_safe(client, &url, token)
        .await?
        .json()
        .await
        .context("Hugging Face repository tree is not valid JSON")?;

    let quant_marker = quant.to_lowercase();
    let all_main: Vec<RemoteFile> = tree
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let path = entry["path"].as_str()?;
                    if super::hf_quant::is_auxiliary_gguf_filename(path) {
                        return None;
                    }
                    Some(RemoteFile {
                        path: path.to_string(),
                        size: entry["size"]
                            .as_u64()
                            .or_else(|| entry.pointer("/lfs/size").and_then(Value::as_u64))
                            .unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let exact: Vec<RemoteFile> = all_main
        .iter()
        .filter(|f| f.path.to_lowercase().contains(&quant_marker))
        .cloned()
        .collect();
    if !exact.is_empty() {
        return Ok(exact);
    }
    // Fallback when search payload lacked siblings and default quant name wasn't present:
    // pick the best available main GGUF file in the repo instead of failing.
    Ok(all_main)
}

/// Download one quantization of a model into the local models directory.
///
/// Enforces the 5 GB free-disk safety buffer before and during the transfer,
/// writes each file through a temporary `.part` file, and removes partial data
/// on failure or cancellation.
pub async fn download_model<F>(
    request: DownloadRequest,
    mut on_progress: F,
    cancel: CancellationToken,
) -> Result<DownloadOutcome>
where
    F: FnMut(DownloadProgress) + Send,
{
    if cancel.is_cancelled() {
        bail!("Download cancelled");
    }
    let dest_dir = models_dir();
    ensure_disk_headroom(&dest_dir, request.size_gb)?;

    let token = hf_token();
    let spec_result = tokio::select! {
        () = cancel.cancelled() => bail!("Download cancelled"),
        result = super::spec_reader::fetch_orchestration_spec(&request.repo_id, token.as_deref()) => result,
    };
    let mut has_spec = false;
    match spec_result {
        Ok(spec) => {
            super::ModelCatalog::open()?.store_spec(&spec)?;
            has_spec = true;
        }
        Err(err) if err.to_string().contains("404") => {
            // Pure GGUF repos (e.g. unsloth/*-GGUF) do not host Transformers config.json;
            // metadata will be probed from the remote GGUF header before downloading weights.
        }
        Err(err) => return Err(err),
    }
    let base_url = hf_base_url();
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut errors = Vec::new();
    let mut found: Option<(String, Vec<RemoteFile>)> = None;
    for candidate in &request.candidates {
        match list_gguf_files(
            &client,
            &base_url,
            token.as_deref(),
            candidate,
            &request.quant,
        )
        .await
        {
            Ok(files) => {
                let selection = select_gguf_files(files);
                if !selection.is_empty() {
                    found = Some((candidate.clone(), selection));
                    break;
                }
            }
            Err(err) => errors.push(format!("{candidate}: {err}")),
        }
        if cancel.is_cancelled() {
            bail!("Download cancelled");
        }
    }
    let (source_repo, files) = found.with_context(|| {
        format!(
            "no '{}' GGUF file found; tried {}{}",
            request.quant,
            request.candidates.join(", "),
            if errors.is_empty() {
                String::new()
            } else {
                format!(" ({})", errors.join("; "))
            }
        )
    })?;

    if !has_spec {
        let catalog = super::ModelCatalog::open()?;
        let gguf_url = files
            .first()
            .map(|f| format!("{base_url}/{source_repo}/resolve/main/{}", f.path));
        let profile = if let Some(url) = gguf_url {
            match super::gguf_remote::probe_remote_gguf(&url, token.as_deref()).await {
                Ok(facts) => {
                    if let Some(fname) = files.first().and_then(|f| f.path.rsplit('/').next()) {
                        drop(catalog.store_gguf_facts(&request.repo_id, fname, &facts));
                    }
                    super::spec_reader::orchestration_profile_from_gguf(&request.repo_id, &facts)
                }
                Err(_) => {
                    let rec = catalog.get_model(&request.repo_id).ok().flatten();
                    super::spec_reader::orchestration_profile_from_record(
                        &request.repo_id,
                        rec.as_ref(),
                    )
                }
            }
        } else {
            let rec = catalog.get_model(&request.repo_id).ok().flatten();
            super::spec_reader::orchestration_profile_from_record(&request.repo_id, rec.as_ref())
        };
        catalog.store_spec(&profile)?;
    }

    tokio::fs::create_dir_all(&dest_dir)
        .await
        .with_context(|| format!("could not create {}", dest_dir.display()))?;
    let total_bytes: u64 = files.iter().map(|file| file.size).sum();
    if total_bytes > 0 {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "Disk safety headroom check uses approximate GB"
        )]
        let actual_gb = (total_bytes as f64 / 1_000_000_000.0) as f32;
        ensure_disk_headroom(&dest_dir, actual_gb)?;
    }
    let mut downloaded = 0u64;
    let mut last_emit = 0u64;
    let mut last_disk_check = 0u64;
    let mut paths = Vec::with_capacity(files.len());

    on_progress(DownloadProgress {
        repo_id: request.repo_id.clone(),
        file: String::new(),
        downloaded_bytes: 0,
        total_bytes,
    });

    for file in &files {
        if cancel.is_cancelled() {
            bail!("Download cancelled");
        }
        let filename = file
            .path
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("model.gguf");
        let destination = dest_dir.join(filename);
        let temp = dest_dir.join(format!("{filename}.part"));
        on_progress(DownloadProgress {
            repo_id: request.repo_id.clone(),
            file: filename.to_string(),
            downloaded_bytes: downloaded,
            total_bytes,
        });

        let result = download_one(
            &client,
            &base_url,
            token.as_deref(),
            &source_repo,
            &file.path,
            &temp,
            &cancel,
            &dest_dir,
            &mut downloaded,
            &mut last_disk_check,
            &mut |bytes| {
                if bytes.saturating_sub(last_emit) >= PROGRESS_STEP_BYTES || bytes == total_bytes {
                    last_emit = bytes;
                    on_progress(DownloadProgress {
                        repo_id: request.repo_id.clone(),
                        file: filename.to_string(),
                        downloaded_bytes: bytes,
                        total_bytes,
                    });
                }
            },
        )
        .await;
        if let Err(err) = result {
            remove_file_best_effort(&temp).await;
            return Err(err);
        }
        if tokio::fs::try_exists(&destination).await.unwrap_or(false) {
            remove_file_best_effort(&destination).await;
        }
        if let Err(err) = tokio::fs::rename(&temp, &destination).await {
            remove_file_best_effort(&temp).await;
            return Err(err).with_context(|| {
                format!("could not move download into {}", destination.display())
            });
        }
        paths.push(destination);
    }

    on_progress(DownloadProgress {
        repo_id: request.repo_id.clone(),
        file: String::new(),
        downloaded_bytes: total_bytes,
        total_bytes,
    });
    Ok(DownloadOutcome {
        repo_id: request.repo_id,
        gguf_repo: source_repo,
        quant: request.quant,
        paths,
        bytes: total_bytes,
    })
}

const PROGRESS_STEP_BYTES: u64 = 256 * 1024;
const DISK_CHECK_BYTES: u64 = 32 * 1024 * 1024;

#[expect(clippy::too_many_arguments, reason = "Internal download loop state")]
async fn download_one<F>(
    client: &reqwest::Client,
    base_url: &str,
    token: Option<&str>,
    repo_id: &str,
    remote_path: &str,
    temp: &Path,
    cancel: &CancellationToken,
    dest_dir: &Path,
    downloaded: &mut u64,
    last_disk_check: &mut u64,
    on_bytes: &mut F,
) -> Result<()>
where
    F: FnMut(u64),
{
    let url = format!("{base_url}/{repo_id}/resolve/main/{remote_path}");
    let response = tokio::select! {
        () = cancel.cancelled() => bail!("Download cancelled"),
        response = super::hf_discovery::get_following_redirects_safe(client, &url, token) => response?,
    };
    let mut file = tokio::fs::File::create(temp)
        .await
        .with_context(|| format!("could not create {}", temp.display()))?;
    let mut stream = response.bytes_stream();
    loop {
        let next = tokio::select! {
            () = cancel.cancelled() => {
                drop(file);
                remove_file_best_effort(temp).await;
                bail!("Download cancelled");
            }
            next = stream.next() => next,
        };
        let Some(chunk) = next else {
            break;
        };
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        *downloaded = downloaded.saturating_add(bytes.len() as u64);
        if downloaded.saturating_sub(*last_disk_check) >= DISK_CHECK_BYTES {
            *last_disk_check = *downloaded;
            if let Err(err) = ensure_headroom_only(dest_dir) {
                drop(file);
                remove_file_best_effort(temp).await;
                return Err(err);
            }
        }
        on_bytes(*downloaded);
    }
    file.flush().await?;
    Ok(())
}

async fn remove_file_best_effort(path: &Path) {
    if let Err(err) = tokio::fs::remove_file(path).await
        && err.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("[model_hub] Could not remove {}: {err}", path.display());
    }
}

fn ensure_disk_headroom(dest_dir: &Path, size_gb: f32) -> Result<()> {
    let free_gb = free_disk_gb_for(dest_dir);
    if !super::governor::HardwareGovernor::fits_disk(size_gb, free_gb) {
        bail!(
            "refusing to download {size_gb:.1} GB: it would leave less than \
             {DISK_SAFETY_BUFFER_GB:.0} GB free ({free_gb:.1} GB available)"
        );
    }
    Ok(())
}

fn ensure_headroom_only(dest_dir: &Path) -> Result<()> {
    let free_gb = free_disk_gb_for(dest_dir);
    if free_gb < DISK_SAFETY_BUFFER_GB {
        bail!(
            "aborting download: only {free_gb:.1} GB free, below the \
             {DISK_SAFETY_BUFFER_GB:.0} GB safety buffer"
        );
    }
    Ok(())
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

    #[test]
    fn progress_fraction_is_bounded() {
        let p = DownloadProgress {
            repo_id: "a/b".into(),
            file: "m.gguf".into(),
            downloaded_bytes: 50,
            total_bytes: 200,
        };
        assert!((p.fraction() - 0.25).abs() < f32::EPSILON);
        let empty = DownloadProgress {
            total_bytes: 0,
            ..p.clone()
        };
        assert!(empty.fraction().abs() < f32::EPSILON);
        let over = DownloadProgress {
            downloaded_bytes: 999,
            ..p
        };
        assert!((over.fraction() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn download_request_dedupes_gguf_sibling() {
        let request = DownloadRequest::new("acme/Tiny-1B-GGUF", "q4_k_m", 0.5);
        assert_eq!(request.candidates, vec!["acme/Tiny-1B-GGUF"]);
        let request = DownloadRequest::new("acme/Tiny-1B", "q4_k_m", 0.5);
        assert_eq!(
            request.candidates,
            vec!["acme/Tiny-1B", "acme/Tiny-1B-GGUF"]
        );
    }

    #[tokio::test]
    async fn oversized_download_is_rejected_before_network() {
        let request = DownloadRequest::new("acme/Tiny-1B", "q4_k_m", 1_000_000.0);
        let result = download_model(request, |_| {}, CancellationToken::new()).await;
        let err = result.expect_err("oversized download must be refused");
        assert!(err.to_string().contains("refusing to download"));
    }

    #[tokio::test]
    async fn cancelled_download_stops_before_network() {
        let request = DownloadRequest::new("acme/Tiny-1B", "q4_k_m", 0.0);
        let cancel = CancellationToken::new();
        cancel.cancel();
        let result = download_model(request, |_| {}, cancel).await;
        let err = result.expect_err("cancelled download must stop");
        assert!(err.to_string().contains("cancelled"));
    }
}
