//! Catalog metadata, ETag/SWR timestamps, remote manifest merging, and GGUF header cache.

use redb::{ReadableDatabase, ReadableTable, TableDefinition};

use super::catalog::{CATALOG_MODELS, DISCOVERY_META, ModelCatalog, ModelRecord};
use super::gguf_probe::GgufHeaderFacts;

/// Cached GGUF binary header facts keyed by `"{repo_id}::{filename}"`.
pub const GGUF_HEADERS: TableDefinition<&str, &str> = TableDefinition::new("gguf_headers");

impl ModelCatalog {
    /// Read a metadata key from `DISCOVERY_META`.
    pub fn get_meta(&self, key: &str) -> anyhow::Result<Option<String>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(DISCOVERY_META) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        Ok(table.get(key)?.map(|v| v.value().to_string()))
    }

    /// Write a metadata key into `DISCOVERY_META`.
    pub fn set_meta(&self, key: &str, value: &str) -> anyhow::Result<()> {
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(DISCOVERY_META)?;
            table.insert(key, value)?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Record a successful sync epoch for `source` (e.g. `remote_manifest`, `hf_trending`).
    pub fn record_sync_success(&self, source: &str) -> anyhow::Result<()> {
        let now = Self::now_epoch_secs().to_string();
        self.set_meta(&format!("last_synced_epoch:{source}"), &now)
    }

    /// Record a failed sync epoch for `source` to enforce 15-minute failure backoff.
    pub fn record_sync_failure(&self, source: &str) -> anyhow::Result<()> {
        let now = Self::now_epoch_secs().to_string();
        self.set_meta(&format!("last_failed_epoch:{source}"), &now)
    }

    /// Read the last successful sync epoch for `source`.
    pub fn last_synced_epoch(&self, source: &str) -> Option<u64> {
        self.get_meta(&format!("last_synced_epoch:{source}"))
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u64>().ok())
    }

    /// Read the last failed sync epoch for `source`.
    pub fn last_failed_epoch(&self, source: &str) -> Option<u64> {
        self.get_meta(&format!("last_failed_epoch:{source}"))
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u64>().ok())
    }

    /// True if `source` is older than `ttl_secs` and outside the failure backoff window.
    pub fn needs_refresh(&self, source: &str, ttl_secs: u64, backoff_secs: u64) -> bool {
        let now = Self::now_epoch_secs();
        if let Some(failed) = self.last_failed_epoch(source)
            && now.saturating_sub(failed) < backoff_secs
        {
            return false;
        }
        match self.last_synced_epoch(source) {
            Some(synced) => now.saturating_sub(synced) >= ttl_secs,
            None => true,
        }
    }

    /// Human-readable freshness string for the desktop `ModelTray` (e.g. `"Synced 2h ago"`).
    pub fn last_synced_age_label(&self) -> Option<String> {
        let latest = ["remote_manifest", "hf_trending"]
            .iter()
            .filter_map(|s| self.last_synced_epoch(s))
            .max()?;
        let age = Self::now_epoch_secs().saturating_sub(latest);
        let text = if age < 60 {
            "Synced just now".to_string()
        } else if age < 3600 {
            format!("Synced {}m ago", age / 60)
        } else if age < 86_400 {
            format!("Synced {}h ago", age / 3600)
        } else {
            format!("Synced {}d ago", age / 86_400)
        };
        Some(text)
    }

    /// Merge validated remote manifest entries with higher priority than the compiled seed,
    /// while preserving live HF-discovered records that are not in the remote manifest.
    pub fn merge_remote_manifest(
        &self,
        records: &[ModelRecord],
        etag: Option<&str>,
    ) -> anyhow::Result<usize> {
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CATALOG_MODELS)?;
            for rec in records {
                let encoded = serde_json::to_string(rec)?;
                table.insert(rec.repo_id.as_str(), encoded.as_str())?;
            }
            if let Some(tag) = etag {
                let mut meta = write_txn.open_table(DISCOVERY_META)?;
                meta.insert("remote_manifest_etag", tag)?;
            }
        }
        write_txn.commit()?;
        Ok(records.len())
    }

    /// Cache probed `GgufHeaderFacts` keyed by `(repo_id, filename)`.
    pub fn store_gguf_facts(
        &self,
        repo_id: &str,
        filename: &str,
        facts: &GgufHeaderFacts,
    ) -> anyhow::Result<()> {
        let key = format!("{repo_id}::{filename}");
        let encoded = serde_json::to_string(facts)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(GGUF_HEADERS)?;
            table.insert(key.as_str(), encoded.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Look up cached `GgufHeaderFacts` for `(repo_id, filename)`.
    pub fn get_gguf_facts(
        &self,
        repo_id: &str,
        filename: &str,
    ) -> anyhow::Result<Option<GgufHeaderFacts>> {
        let key = format!("{repo_id}::{filename}");
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(GGUF_HEADERS) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let Some(val) = table.get(key.as_str())? else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_str(val.value())?))
    }

    /// Look up the first cached `GgufHeaderFacts` matching `repo_id`.
    pub fn find_gguf_facts_for_repo(&self, repo_id: &str) -> Option<GgufHeaderFacts> {
        let prefix = format!("{repo_id}::");
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(GGUF_HEADERS).ok()?;
        for entry in table.iter().ok()? {
            let Ok((k, v)) = entry else { continue };
            if k.value().starts_with(&prefix)
                && let Ok(facts) = serde_json::from_str::<GgufHeaderFacts>(v.value())
            {
                return Some(facts);
            }
        }
        None
    }
}

/// Read existing curated records from a seed JSON file (sync helper for CLI `generate-seed`).
pub fn read_curated_seed_file(path: &std::path::Path) -> Vec<ModelRecord> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<ModelRecord>>(&raw).ok())
        .map(|list| {
            list.into_iter()
                .filter(|r| r.source.as_deref() == Some("curated"))
                .collect()
        })
        .unwrap_or_default()
}

/// Write a validated seed manifest JSON file atomically.
pub fn write_seed_manifest_file(
    path: &std::path::Path,
    records: &[ModelRecord],
) -> anyhow::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(records)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
