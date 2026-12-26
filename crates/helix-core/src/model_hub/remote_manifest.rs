//! Self-updating remote model manifest sync with ETag revalidation & SWR background refresh.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde_json::Value;

use crate::network::CheckedRequest;

use super::catalog::{ModelCatalog, ModelRecord};
use super::hf_discovery::{ForceSync, sync_catalog_with_discovery};

/// Default raw GitHub URL for the self-updating model catalog manifest.
pub const DEFAULT_REMOTE_CATALOG_URL: &str = "https://raw.githubusercontent.com/Omprakash-p06/helix-cli/main/crates/helix-core/data/model_catalog.json";
/// Environment override for the remote catalog URL.
pub const CATALOG_URL_ENV: &str = "HELIX_CATALOG_URL";
/// Minimum valid model entries required before accepting a remote manifest update.
pub const MIN_VALID_MANIFEST_ENTRIES: usize = 5;
/// Source key for remote manifest sync timestamps and ETags.
pub const SOURCE_REMOTE_MANIFEST: &str = "remote_manifest";
/// Source key for HF trending discovery timestamps.
pub const SOURCE_HF_TRENDING: &str = "hf_trending";
/// 24-hour stale-while-revalidate TTL.
pub const SWR_TTL_SECS: u64 = 24 * 60 * 60;
/// 15-minute backoff after a failed sync attempt.
pub const FAILURE_BACKOFF_SECS: u64 = 15 * 60;

static SWR_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Resolve the configured remote manifest URL (`HELIX_CATALOG_URL` or default raw GitHub URL).
pub fn remote_catalog_url() -> String {
    std::env::var(CATALOG_URL_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_REMOTE_CATALOG_URL.to_string())
}

/// Outcome of a remote manifest conditional sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestSyncOutcome {
    Updated { count: usize, etag: Option<String> },
    NotModified,
    Rejected { reason: String },
    Offline,
}

/// Parse and validate a remote manifest JSON payload (supports raw JSON array or `{ models: [...] }`).
pub fn validate_remote_manifest(raw: &str) -> Result<Vec<ModelRecord>, String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|err| format!("Malformed manifest JSON: {err}"))?;
    let list_val = if val.is_array() {
        val
    } else if let Some(models) = val.get("models").filter(|m| m.is_array()) {
        models.clone()
    } else {
        return Err("Manifest must be a JSON array or object with 'models' array".to_string());
    };
    let parsed: Vec<ModelRecord> = serde_json::from_value(list_val)
        .map_err(|err| format!("Manifest schema validation failed: {err}"))?;

    let valid: Vec<ModelRecord> = parsed
        .into_iter()
        .filter(|r| {
            !r.repo_id.trim().is_empty()
                && r.param_count_b > 0.0
                && !r.quant_sizes_gb.is_empty()
                && r.quant_sizes_gb.values().all(|&s| s.is_finite() && s > 0.0)
        })
        .map(|mut r| {
            r.source = Some(SOURCE_REMOTE_MANIFEST.to_string());
            r
        })
        .collect();

    if valid.len() < MIN_VALID_MANIFEST_ENTRIES {
        return Err(format!(
            "Manifest rejected: only {} valid entries (minimum {MIN_VALID_MANIFEST_ENTRIES} required)",
            valid.len()
        ));
    }
    Ok(valid)
}

/// Fetch `url` with conditional `If-None-Match` ETag and merge valid entries into `catalog`.
pub async fn sync_remote_manifest(
    catalog: &ModelCatalog,
    url: &str,
) -> Result<ManifestSyncOutcome> {
    if crate::network::offline() {
        return Ok(ManifestSyncOutcome::Offline);
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;

    let mut req = client.get(url);
    if let Ok(Some(etag)) = catalog.get_meta("remote_manifest_etag")
        && !etag.is_empty()
    {
        req = req.header(IF_NONE_MATCH, etag);
    }

    let resp = match req.send_checked().await {
        Ok(r) => r,
        Err(err) => {
            drop(catalog.record_sync_failure(SOURCE_REMOTE_MANIFEST));
            return Err(err);
        }
    };

    if resp.status() == StatusCode::NOT_MODIFIED {
        catalog.record_sync_success(SOURCE_REMOTE_MANIFEST)?;
        return Ok(ManifestSyncOutcome::NotModified);
    }

    if !resp.status().is_success() {
        let code = resp.status();
        drop(catalog.record_sync_failure(SOURCE_REMOTE_MANIFEST));
        return Ok(ManifestSyncOutcome::Rejected {
            reason: format!("HTTP {code}"),
        });
    }

    let new_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let body = resp.text().await?;

    match validate_remote_manifest(&body) {
        Ok(records) => {
            let count = catalog.merge_remote_manifest(&records, new_etag.as_deref())?;
            catalog.record_sync_success(SOURCE_REMOTE_MANIFEST)?;
            Ok(ManifestSyncOutcome::Updated {
                count,
                etag: new_etag,
            })
        }
        Err(reason) => {
            drop(catalog.record_sync_failure(SOURCE_REMOTE_MANIFEST));
            Ok(ManifestSyncOutcome::Rejected { reason })
        }
    }
}

/// Run a single non-blocking stale-while-revalidate refresh across remote manifest + HF discovery.
/// Returns `Ok(true)` if any source updated the catalog, `Ok(false)` if skipped/fresh/offline.
pub async fn revalidate_if_stale(catalog: &ModelCatalog) -> Result<bool> {
    if crate::network::offline() {
        return Ok(false);
    }
    if SWR_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(false);
    }

    let result = async {
        let mut updated = false;
        if catalog.needs_refresh(SOURCE_REMOTE_MANIFEST, SWR_TTL_SECS, FAILURE_BACKOFF_SECS) {
            let url = remote_catalog_url();
            if let Ok(ManifestSyncOutcome::Updated { .. }) =
                sync_remote_manifest(catalog, &url).await
            {
                updated = true;
            }
        }
        if catalog.needs_refresh(SOURCE_HF_TRENDING, SWR_TTL_SECS, FAILURE_BACKOFF_SECS) {
            match sync_catalog_with_discovery(catalog, ForceSync::ForceNow).await {
                Ok(_) => {
                    drop(catalog.record_sync_success(SOURCE_HF_TRENDING));
                    updated = true;
                }
                Err(_) => {
                    drop(catalog.record_sync_failure(SOURCE_HF_TRENDING));
                }
            }
        }
        Ok(updated)
    }
    .await;

    SWR_IN_FLIGHT.store(false, Ordering::Release);
    result
}
