//! Zero-auth live Hugging Face Hub GGUF discovery, keyword search, and safe redirect lookup.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::StatusCode;
use serde_json::Value;
use url::Url;

use crate::network::CheckedRequest;

use super::catalog::{ModelCatalog, ModelRecord};
use super::downloader::{hf_base_url, hf_token};

pub use super::gguf_remote::probe_remote_gguf;
pub use super::hf_parse::{
    parse_hf_models_json, parse_hf_models_json_for_query, parse_single_hf_repo,
};
pub use super::hf_quant::{
    ModelTopology, TRUSTED_RANKING_ORGS, adoption_score, auto_select_quant,
    is_low_quality_noise_repo, is_trusted_org,
};

/// Trusted quantizer namespaces queried alongside global trending GGUF models.
pub const TRUSTED_QUANTIZERS: &[&str] = &["unsloth", "ggml-org", "bartowski"];

const EXPAND_PARAMS: &str = "expand[]=gguf&expand[]=downloads&expand[]=likes&expand[]=trendingScore&expand[]=gated&expand[]=lastModified&expand[]=siblings";
const MAX_REDIRECT_HOPS: usize = 5;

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

/// Build the exact HF Hub API URL for live keyword GGUF search sorted by downloads.
pub fn remote_search_url(base_url: &str, query: &str, limit: usize) -> String {
    let base = base_url.trim_end_matches('/');
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("search", query)
        .append_pair("filter", "gguf")
        .append_pair("sort", "downloads")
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

/// Return `true` only when `target` is allowed to receive `Authorization: Bearer <HF_TOKEN>`.
pub(crate) fn may_send_hf_token(initial_url: &str, current_url: &str) -> bool {
    let Ok(cur) = Url::parse(current_url) else {
        return false;
    };
    let Some(cur_host) = cur.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    if cur_host == "huggingface.co" || cur_host.ends_with(".huggingface.co") {
        return true;
    }
    let Ok(init) = Url::parse(initial_url) else {
        return false;
    };
    init.host_str()
        .map(str::to_ascii_lowercase)
        .is_some_and(|h| h == cur_host)
        && init.port_or_known_default() == cur.port_or_known_default()
}

/// Perform an HTTP GET following redirects manually so `HF_TOKEN` is ONLY sent to
/// `huggingface.co` (or the initial origin) and NEVER leaked across Xet/CDN redirects.
pub async fn get_following_redirects_safe(
    client: &reqwest::Client,
    initial_url: &str,
    token: Option<&str>,
) -> Result<reqwest::Response> {
    let mut current_url = initial_url.to_string();
    for _ in 0..=MAX_REDIRECT_HOPS {
        let mut req = client.get(&current_url);
        if let Some(tok) = token
            && may_send_hf_token(initial_url, &current_url)
        {
            req = req.bearer_auth(tok);
        }
        let resp = req.send_checked().await?;
        let status = resp.status();
        if status.is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .context("Redirect missing Location header")?;
            current_url = Url::parse(&current_url)?.join(loc)?.to_string();
            continue;
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            bail!(
                "401/403 Gated or private repo — set HF_TOKEN in your environment to access this model"
            );
        }
        return Ok(resp.error_for_status()?);
    }
    bail!("Exceeded {MAX_REDIRECT_HOPS} redirect hops for {initial_url}")
}

fn no_redirect_client(timeout_secs: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(timeout_secs))
        .build()?)
}

async fn fetch_json(url: &str) -> Result<Value> {
    let client = no_redirect_client(12)?;
    let resp = get_following_redirects_safe(&client, url, hf_token().as_deref()).await?;
    resp.json::<Value>()
        .await
        .context("Hugging Face discovery response is not valid JSON")
}

/// Lazily resolve actual `.gguf` quantizations & sizes via `/api/models/<repo>/tree/main?recursive=true`.
pub async fn resolve_repo_ggufs_from_tree(
    base_url: &str,
    token: Option<&str>,
    repo_id: &str,
) -> Result<BTreeMap<String, f32>> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: remote repository tree lookup disabled"
    );
    let url = format!(
        "{}/api/models/{repo_id}/tree/main?recursive=true",
        base_url.trim_end_matches('/')
    );
    let client = no_redirect_client(12)?;
    let resp = get_following_redirects_safe(&client, &url, token).await?;
    let tree: Value = resp
        .json()
        .await
        .context("Hugging Face tree response is not valid JSON")?;
    let mut quants = BTreeMap::new();
    if let Some(entries) = tree.as_array() {
        for entry in entries {
            let Some(path) = entry.get("path").and_then(Value::as_str) else {
                continue;
            };
            let Some(quant) = super::hf_quant::detect_quant_tag(path) else {
                continue;
            };
            let size_bytes = entry
                .get("size")
                .and_then(Value::as_u64)
                .or_else(|| entry.pointer("/lfs/size").and_then(Value::as_u64))
                .unwrap_or(0);
            if super::hf_quant::is_tiny_non_model_gguf(size_bytes) || size_bytes == 0 {
                continue;
            }
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "Model file size in GB is a heuristic display value"
            )]
            let gb = (size_bytes as f64 / 1_000_000_000.0) as f32;
            *quants.entry(quant).or_insert(0.0) += gb;
        }
    }
    Ok(quants)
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

/// Search Hugging Face GGUF models remotely by plain keyword query (default limit 25).
pub async fn search_remote_gguf(query: &str) -> Result<Vec<ModelRecord>> {
    search_remote_models(query, 25).await
}

/// Search Hugging Face GGUF models remotely by free-text query with explicit limit,
/// resolving real `/tree/main` file sizes concurrently for top results when `siblings` omitted them.
pub async fn search_remote_models(query: &str, limit: usize) -> Result<Vec<ModelRecord>> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: remote Hugging Face search disabled"
    );
    let base = hf_base_url();
    let token = hf_token();
    let url = remote_search_url(&base, query, limit.clamp(1, 40));
    let json = fetch_json(&url).await?;
    let mut records = parse_hf_models_json_for_query(&json, query);

    // `/api/models?search=...` often omits `siblings[].size`, causing heuristic fallback sizes.
    // Concurrently resolve real `.gguf` sizes from `/tree/main` for the top 10 results.
    let resolve_n = records.len().min(10);
    let mut tasks = tokio::task::JoinSet::new();
    for (idx, rec) in records.iter().take(resolve_n).enumerate() {
        let base_c = base.clone();
        let tok_c = token.clone();
        let repo_c = rec.repo_id.clone();
        tasks.spawn(async move {
            let res = tokio::time::timeout(
                Duration::from_secs(5),
                resolve_repo_ggufs_from_tree(&base_c, tok_c.as_deref(), &repo_c),
            )
            .await;
            (idx, res)
        });
    }
    while let Some(Ok((idx, Ok(Ok(tree_quants))))) = tasks.join_next().await {
        if !tree_quants.is_empty()
            && let Some(rec) = records.get_mut(idx)
        {
            if rec.active_params_b.is_none()
                && let Some(min_gb) = tree_quants.values().copied().reduce(f32::min)
            {
                rec.min_vram_gb = min_gb;
            }
            rec.quant_sizes_gb = tree_quants;
        }
    }
    Ok(records)
}

/// Fetch metadata for any arbitrary `<org>/<repo>` GGUF repo on Hugging Face,
/// lazily resolving `/tree/main?recursive=true` if `siblings` lacked file sizes.
pub async fn fetch_arbitrary_repo(repo_id: &str) -> Result<ModelRecord> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: cannot resolve remote repository {repo_id}"
    );
    let base = hf_base_url();
    let token = hf_token();
    let url = single_repo_url(&base, repo_id);
    let json = fetch_json(&url).await?;
    if super::hf_parse::is_gated_entry(&json) && token.is_none() {
        bail!("403 Gated repo — set HF_TOKEN in your environment to download {repo_id}");
    }
    let mut rec = parse_single_hf_repo(&json)
        .with_context(|| format!("{repo_id} is gated, unsupported, or has no GGUF metadata"))?;
    let missing_sizes = json
        .get("siblings")
        .and_then(Value::as_array)
        .is_none_or(|arr| {
            arr.is_empty()
                || arr
                    .iter()
                    .all(|s| s.get("size").is_none() && s.pointer("/lfs/size").is_none())
        });
    if missing_sizes
        && let Ok(tree_quants) =
            resolve_repo_ggufs_from_tree(&base, token.as_deref(), repo_id).await
        && !tree_quants.is_empty()
    {
        rec.quant_sizes_gb = tree_quants;
    }
    Ok(rec)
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
