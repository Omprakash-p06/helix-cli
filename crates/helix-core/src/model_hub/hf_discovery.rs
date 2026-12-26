//! Zero-auth live Hugging Face Hub GGUF discovery and arbitrary repo lookup.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::network::CheckedRequest;

use super::catalog::{ModelCatalog, ModelRecord};
use super::downloader::{hf_base_url, hf_token};

pub use super::hf_parse::{parse_hf_models_json, parse_single_hf_repo};
pub use super::hf_quant::{ModelTopology, adoption_score, auto_select_quant};

/// Trusted quantizer namespaces queried alongside global trending GGUF models.
pub const TRUSTED_QUANTIZERS: &[&str] = &["unsloth", "ggml-org", "bartowski"];

const EXPAND_PARAMS: &str = "expand[]=gguf&expand[]=downloads&expand[]=likes&expand[]=trendingScore&expand[]=gated&expand[]=lastModified&expand[]=siblings";

/// Build the exact HF Hub API URL for GGUF discovery using `filter=gguf`.
pub fn discovery_url(base_url: &str, author: Option<&str>, limit: usize) -> String {
    let base = base_url.trim_end_matches('/');
    match author {
        Some(org) => format!(
            "{base}/api/models?filter=gguf&author={org}&sort=trendingScore&direction=-1&limit={limit}&{EXPAND_PARAMS}"
        ),
        None => format!(
            "{base}/api/models?filter=gguf&sort=trendingScore&direction=-1&limit={limit}&{EXPAND_PARAMS}"
        ),
    }
}

/// Build the exact HF Hub API URL for remote search using `filter=gguf`.
pub fn remote_search_url(base_url: &str, query: &str, limit: usize) -> String {
    let base = base_url.trim_end_matches('/');
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("filter", "gguf")
        .append_pair("search", query)
        .append_pair("sort", "trendingScore")
        .append_pair("direction", "-1")
        .append_pair("limit", &limit.to_string())
        .finish();
    format!("{base}/api/models?{encoded}&{EXPAND_PARAMS}")
}

/// Build the single-repo HF Hub metadata URL for arbitrary `<org>/<repo>` pulls.
pub fn single_repo_url(base_url: &str, repo_id: &str) -> String {
    let base = base_url.trim_end_matches('/');
    format!("{base}/api/models/{repo_id}?{EXPAND_PARAMS}")
}

async fn fetch_json(url: &str) -> Result<Value> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()?;
    let mut req = client.get(url);
    if let Some(token) = hf_token() {
        req = req.bearer_auth(token);
    }
    let body = req
        .send_checked()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await
        .context("Hugging Face discovery response is not valid JSON")?;
    Ok(body)
}

/// Fetch live trending GGUF models from trusted quantizers + global HF trending feed.
pub async fn fetch_trending_models() -> Result<Vec<ModelRecord>> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: live Hugging Face discovery disabled"
    );
    let base = hf_base_url();
    let mut urls = Vec::with_capacity(TRUSTED_QUANTIZERS.len() + 1);
    for &org in TRUSTED_QUANTIZERS {
        urls.push(discovery_url(&base, Some(org), 20));
    }
    urls.push(discovery_url(&base, None, 40));

    let mut merged: HashMap<String, ModelRecord> = HashMap::new();
    for url in urls {
        if let Ok(json) = fetch_json(&url).await {
            for rec in parse_hf_models_json(&json) {
                merged.entry(rec.repo_id.clone()).or_insert(rec);
            }
        }
    }
    let mut list: Vec<ModelRecord> = merged.into_values().collect();
    list.sort_by(|a, b| {
        b.trending_score
            .unwrap_or(0.0)
            .total_cmp(&a.trending_score.unwrap_or(0.0))
    });
    Ok(list)
}

/// Search Hugging Face GGUF models remotely by free-text query.
pub async fn search_remote_models(query: &str, limit: usize) -> Result<Vec<ModelRecord>> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: remote Hugging Face search disabled"
    );
    let url = remote_search_url(&hf_base_url(), query, limit.clamp(1, 40));
    let json = fetch_json(&url).await?;
    Ok(parse_hf_models_json(&json))
}

/// Fetch metadata for any arbitrary `<org>/<repo>` GGUF repo on Hugging Face.
pub async fn fetch_arbitrary_repo(repo_id: &str) -> Result<ModelRecord> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: cannot resolve remote repository {repo_id}"
    );
    let url = single_repo_url(&hf_base_url(), repo_id);
    let json = fetch_json(&url).await?;
    parse_single_hf_repo(&json)
        .with_context(|| format!("{repo_id} is gated, unsupported, or has no GGUF metadata"))
}

/// Controls whether `sync_catalog_with_discovery` obeys the 24-hour discovery TTL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceSync {
    RespectTtl,
    ForceNow,
}

/// Sync bundled seed catalog + live HF Hub discovery (with 24h TTL and graceful offline fallback).
pub async fn sync_catalog_with_discovery(
    catalog: &ModelCatalog,
    force: ForceSync,
) -> Result<usize> {
    let mut total = catalog.seed_bundled()?;
    if crate::network::offline() {
        return Ok(total);
    }
    if force == ForceSync::RespectTtl && catalog.discovery_is_fresh().unwrap_or(false) {
        return Ok(catalog.list_models()?.len());
    }
    if let Ok(discovered) = fetch_trending_models().await
        && !discovered.is_empty()
    {
        total = catalog.merge_discovered(&discovered)?;
    }
    Ok(total)
}

/// Peek the first 256 KiB of a remote GGUF URL via a single HTTP `Range` request.
pub async fn probe_remote_gguf(
    url: &str,
    token: Option<&str>,
) -> Result<super::gguf_probe::GgufHeaderFacts> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: remote GGUF header peek disabled"
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let mut req = client.get(url).header(
        reqwest::header::RANGE,
        format!("bytes=0-{}", super::gguf_probe::GGUF_PEEK_BYTES - 1),
    );
    if let Some(tok) = token {
        req = req.bearer_auth(tok);
    }
    let resp = req.send_checked().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    super::gguf_probe::parse_gguf_header(&bytes)
}
