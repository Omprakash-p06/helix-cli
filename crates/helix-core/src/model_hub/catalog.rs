//! Pure-Rust `redb` cache for the model catalog, HF specs, and local probes.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::spec_reader::OrchestrationProfile;

/// Catalog records keyed by `repo_id`.
pub const CATALOG_MODELS: TableDefinition<&str, &str> = TableDefinition::new("catalog_models");
/// Fetch-time-stamped orchestration specs keyed by `repo_id`.
pub const ORCHESTRATION_SPECS: TableDefinition<&str, &str> =
    TableDefinition::new("orchestration_specs");
/// Locally measured probe reports keyed by `repo_id`.
pub const LOCAL_PROBES: TableDefinition<&str, &str> = TableDefinition::new("local_probes");

/// Cached orchestration specs expire after one week.
pub const SPEC_TTL_SECS: u64 = 7 * 24 * 60 * 60;
/// Live HF Hub discovery cache expires after 24 hours.
pub const DISCOVERY_TTL_SECS: u64 = 24 * 60 * 60;
/// Metadata table tracking last discovery sync timestamps and seed version.
pub const DISCOVERY_META: TableDefinition<&str, &str> = TableDefinition::new("discovery_meta");
/// Bundled seed catalog version; bumping this automatically migrates existing `catalog.redb` files.
pub const BUNDLED_SEED_VERSION: &str = "2026.2";

const BUNDLED_CATALOG_JSON: &str = include_str!("../../data/model_catalog.json");

/// Recommended sampling parameters for a model family.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendedSampling {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: Option<u32>,
}

/// One curated or discovered open-weight model entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRecord {
    pub repo_id: String,
    /// Repository that carries this model's GGUF quantizations.
    #[serde(default)]
    pub gguf_repo: Option<String>,
    /// Optional fallback GGUF mirrors tried in order.
    #[serde(default)]
    pub fallback_gguf_repos: Vec<String>,
    pub family: String,
    pub param_count_b: f32,
    #[serde(default)]
    pub active_params_b: Option<f32>,
    #[serde(default)]
    pub is_moe: bool,
    #[serde(default)]
    pub supports_ssd_engram: bool,
    #[serde(default)]
    pub context_length: Option<usize>,
    #[serde(default)]
    pub reasoning_format: Option<String>,
    #[serde(default)]
    pub recommended_sampling: Option<RecommendedSampling>,
    pub quant_sizes_gb: std::collections::BTreeMap<String, f32>,
    pub coding_score: f32,
    pub math_score: f32,
    pub min_vram_gb: f32,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub trending_score: Option<f64>,
    #[serde(default)]
    pub last_modified_epoch: Option<u64>,
    #[serde(default)]
    pub source: Option<String>,
}

impl ModelRecord {
    /// Download size in GB for a named quantization (case-insensitive fallback).
    pub fn size_for_quant(&self, quant: &str) -> Option<f32> {
        self.quant_sizes_gb.get(quant).copied().or_else(|| {
            self.quant_sizes_gb
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(quant))
                .map(|(_, &v)| v)
        })
    }

    /// Repositories to try, in order, when looking for a GGUF file.
    pub fn gguf_candidates(&self) -> Vec<String> {
        let mut candidates = Vec::with_capacity(4);
        let mut push = |candidate: String| {
            if !candidate.is_empty() && !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        };
        if let Some(mirror) = &self.gguf_repo {
            push(mirror.clone());
        }
        for fallback in &self.fallback_gguf_repos {
            push(fallback.clone());
        }
        push(self.repo_id.clone());
        if !self.repo_id.ends_with("-GGUF") {
            push(format!("{}-GGUF", self.repo_id));
        }
        candidates
    }

    /// True when the record describes a mixture-of-experts model.
    pub fn is_moe(&self) -> bool {
        self.is_moe || (self.active_params_b.is_some() && !self.supports_ssd_engram)
    }

    /// True when the entry is tagged purely for tiny smoke testing.
    pub fn is_smoke_test(&self) -> bool {
        self.tags.iter().any(|t| t == "smoke_test")
    }

    /// True when the entry came from live HF Hub trending discovery.
    pub fn is_trending(&self) -> bool {
        self.source.as_deref() == Some("hf_discovery") || self.tags.iter().any(|t| t == "trending")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSpec {
    fetched_at: u64,
    profile: OrchestrationProfile,
}

/// Handle to the cached catalog database.
pub struct ModelCatalog {
    pub(super) db: Database,
    path: PathBuf,
}

impl std::fmt::Debug for ModelCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelCatalog")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl ModelCatalog {
    /// Open (creating if needed) the default catalog database.
    pub fn open() -> anyhow::Result<Self> {
        Self::open_at(default_catalog_path())
    }

    /// Open (creating if needed) a catalog database at an explicit path.
    pub fn open_at(path: PathBuf) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let db = Database::create(&path)?;
        Ok(Self { db, path })
    }

    /// Path of the backing database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Insert every record from the bundled seed catalog and record the bundled version.
    /// Removes obsolete curated rows from older bundled versions while preserving HF-discovered entries.
    pub fn seed_bundled(&self) -> anyhow::Result<usize> {
        let records: Vec<ModelRecord> = serde_json::from_str(BUNDLED_CATALOG_JSON)?;
        let bundled_ids: std::collections::HashSet<&str> =
            records.iter().map(|r| r.repo_id.as_str()).collect();
        let existing = self.list_models().unwrap_or_default();
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CATALOG_MODELS)?;
            for old in &existing {
                if old.source.as_deref() != Some("hf_discovery")
                    && !bundled_ids.contains(old.repo_id.as_str())
                {
                    table.remove(old.repo_id.as_str())?;
                }
            }
            for record in &records {
                let encoded = serde_json::to_string(record)?;
                table.insert(record.repo_id.as_str(), encoded.as_str())?;
            }
            let mut meta = write_txn.open_table(DISCOVERY_META)?;
            meta.insert("seed_version", BUNDLED_SEED_VERSION)?;
        }
        write_txn.commit()?;
        Ok(records.len())
    }

    /// Ensure the bundled 2026 seed catalog is up-to-date in `catalog.redb`.
    pub fn ensure_seed_current(&self) -> anyhow::Result<()> {
        let current = {
            let read_txn = self.db.begin_read()?;
            match read_txn.open_table(DISCOVERY_META) {
                Ok(table) => table
                    .get("seed_version")?
                    .is_some_and(|v| v.value() == BUNDLED_SEED_VERSION),
                Err(redb::TableError::TableDoesNotExist(_)) => false,
                Err(err) => return Err(err.into()),
            }
        };
        if !current || self.list_models()?.is_empty() {
            self.seed_bundled()?;
        }
        Ok(())
    }

    /// Upsert a single model record into `redb` (used for arbitrary HF repo pulls).
    pub fn upsert_model(&self, record: &ModelRecord) -> anyhow::Result<()> {
        let encoded = serde_json::to_string(record)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CATALOG_MODELS)?;
            table.insert(record.repo_id.as_str(), encoded.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Current Unix timestamp in seconds.
    pub(super) fn now_epoch_secs() -> u64 {
        now_secs()
    }

    /// Merge live HF-discovered records without overwriting curated or remote-manifest metadata.
    pub fn merge_discovered(&self, discovered: &[ModelRecord]) -> anyhow::Result<usize> {
        let existing = self.list_models()?;
        let protected_ids: std::collections::HashSet<String> = existing
            .iter()
            .filter(|r| matches!(r.source.as_deref(), Some("curated" | "remote_manifest")))
            .map(|r| r.repo_id.clone())
            .collect();
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CATALOG_MODELS)?;
            for rec in discovered {
                if protected_ids.contains(&rec.repo_id) {
                    continue;
                }
                let encoded = serde_json::to_string(rec)?;
                table.insert(rec.repo_id.as_str(), encoded.as_str())?;
            }
            let mut meta = write_txn.open_table(DISCOVERY_META)?;
            let now = now_secs().to_string();
            meta.insert("last_sync_secs", now.as_str())?;
            meta.insert("last_synced_epoch:hf_trending", now.as_str())?;
        }
        write_txn.commit()?;
        Ok(self.list_models()?.len())
    }

    /// True if live discovery synced within the 24-hour TTL.
    pub fn discovery_is_fresh(&self) -> anyhow::Result<bool> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(DISCOVERY_META) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(false),
            Err(err) => return Err(err.into()),
        };
        let Some(val) = table.get("last_sync_secs")? else {
            return Ok(false);
        };
        let last = val.value().parse::<u64>().unwrap_or(0);
        Ok(now_secs().saturating_sub(last) < DISCOVERY_TTL_SECS)
    }

    /// Read every catalog record.
    pub fn list_models(&self) -> anyhow::Result<Vec<ModelRecord>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(CATALOG_MODELS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };

        let mut records = Vec::new();
        for entry in table.iter()? {
            let (_, value) = entry?;
            records.push(serde_json::from_str::<ModelRecord>(value.value())?);
        }
        records.sort_by(|a, b| a.repo_id.cmp(&b.repo_id));
        Ok(records)
    }

    /// Read one catalog record by repository id.
    pub fn get_model(&self, repo_id: &str) -> anyhow::Result<Option<ModelRecord>> {
        Ok(self
            .list_models()?
            .into_iter()
            .find(|record| record.repo_id == repo_id))
    }

    /// Cache an orchestration profile with its fetch timestamp.
    pub fn store_spec(&self, profile: &OrchestrationProfile) -> anyhow::Result<()> {
        let stored = StoredSpec {
            fetched_at: now_secs(),
            profile: profile.clone(),
        };
        let encoded = serde_json::to_string(&stored)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(ORCHESTRATION_SPECS)?;
            table.insert(profile.repo_id.as_str(), encoded.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Read a cached orchestration profile, ignoring entries past the TTL.
    pub fn get_spec(&self, repo_id: &str) -> anyhow::Result<Option<OrchestrationProfile>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(ORCHESTRATION_SPECS) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let Some(value) = table.get(repo_id)? else {
            return Ok(None);
        };
        let stored: StoredSpec = serde_json::from_str(value.value())?;
        if now_secs().saturating_sub(stored.fetched_at) > SPEC_TTL_SECS {
            return Ok(None);
        }
        Ok(Some(stored.profile))
    }

    /// Persist a probe report for a model.
    pub fn store_probe(&self, repo_id: &str, report: &Value) -> anyhow::Result<()> {
        let encoded = serde_json::to_string(report)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(LOCAL_PROBES)?;
            table.insert(repo_id, encoded.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Read the last probe report for a model.
    pub fn get_probe(&self, repo_id: &str) -> anyhow::Result<Option<Value>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(LOCAL_PROBES) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let Some(value) = table.get(repo_id)? else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_str(value.value())?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostPlatform {
    Windows,
    Unix,
}

/// Per-user data directory.
///
/// Precedence: `HELIX_DATA_DIR`, then platform-specific storage
/// (`LOCALAPPDATA/helix` on Windows, `$XDG_DATA_HOME/helix` elsewhere), then
/// `~/.local/share/helix` using `USERPROFILE` on Windows and `HOME` elsewhere.
pub fn data_dir() -> PathBuf {
    let platform = if cfg!(target_os = "windows") {
        HostPlatform::Windows
    } else {
        HostPlatform::Unix
    };
    let home = match platform {
        HostPlatform::Windows => std::env::var("USERPROFILE")
            .ok()
            .or_else(|| std::env::var("HOME").ok()),
        HostPlatform::Unix => std::env::var("HOME").ok(),
    };
    resolve_data_dir(
        std::env::var("HELIX_DATA_DIR").ok(),
        std::env::var("XDG_DATA_HOME").ok(),
        home,
        std::env::var("LOCALAPPDATA").ok(),
        platform,
    )
}

fn resolve_data_dir(
    override_dir: Option<String>,
    xdg_data_home: Option<String>,
    home: Option<String>,
    local_app_data: Option<String>,
    platform: HostPlatform,
) -> PathBuf {
    if let Some(dir) = override_dir.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    match platform {
        HostPlatform::Windows => {
            if let Some(dir) = local_app_data.filter(|dir| !dir.is_empty()) {
                return PathBuf::from(dir).join("helix");
            }
        }
        HostPlatform::Unix => {
            if let Some(dir) = xdg_data_home.filter(|dir| !dir.is_empty()) {
                return PathBuf::from(dir).join("helix");
            }
        }
    }
    if let Some(home) = home.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("helix");
    }
    PathBuf::from(".local").join("share").join("helix")
}

/// Default catalog path: `HELIX_DATA_DIR`, `XDG_DATA_HOME`, or `~/.local/share`.
pub fn default_catalog_path() -> PathBuf {
    data_dir().join("catalog.redb")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(repo: &str, mirror: Option<&str>) -> ModelRecord {
        ModelRecord {
            repo_id: repo.to_string(),
            gguf_repo: mirror.map(str::to_string),
            fallback_gguf_repos: Vec::new(),
            family: "test".to_string(),
            param_count_b: 1.0,
            active_params_b: None,
            is_moe: false,
            supports_ssd_engram: false,
            context_length: None,
            reasoning_format: None,
            recommended_sampling: None,
            quant_sizes_gb: std::collections::BTreeMap::new(),
            coding_score: 0.0,
            math_score: 0.0,
            min_vram_gb: 0.0,
            tags: Vec::new(),
            trending_score: None,
            last_modified_epoch: None,
            source: None,
        }
    }

    #[test]
    fn gguf_candidates_prefer_the_curated_mirror() {
        let candidates = record(
            "Qwen/Qwen2.5-Coder-7B-Instruct",
            Some("Qwen/Qwen2.5-Coder-7B-Instruct-GGUF"),
        )
        .gguf_candidates();
        // The mirror is first; the conventional `<repo>-GGUF` sibling is the
        // same string, so it is not repeated.
        assert_eq!(
            candidates,
            vec![
                "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF".to_string(),
                "Qwen/Qwen2.5-Coder-7B-Instruct".to_string(),
            ]
        );
    }

    #[test]
    fn gguf_candidates_fall_back_to_the_conventional_sibling() {
        let candidates = record("acme/Tiny-1B", None).gguf_candidates();
        assert_eq!(
            candidates,
            vec!["acme/Tiny-1B".to_string(), "acme/Tiny-1B-GGUF".to_string()]
        );
    }

    #[test]
    fn gguf_candidates_never_repeat_the_same_repo() {
        let candidates = record("acme/Tiny-1B-GGUF", Some("acme/Tiny-1B-GGUF")).gguf_candidates();
        assert_eq!(candidates, vec!["acme/Tiny-1B-GGUF".to_string()]);
    }

    #[test]
    fn data_dir_prefers_explicit_override() {
        let resolved = resolve_data_dir(
            Some("C:/isolated".into()),
            Some("C:/xdg".into()),
            Some("C:/Users/demo".into()),
            Some("C:/Local".into()),
            HostPlatform::Windows,
        );
        assert_eq!(resolved, PathBuf::from("C:/isolated"));
    }

    #[test]
    fn windows_data_dir_uses_local_app_data() {
        let resolved = resolve_data_dir(
            None,
            Some("C:/xdg".into()),
            Some("C:/Users/demo".into()),
            Some("C:/Users/demo/AppData/Local".into()),
            HostPlatform::Windows,
        );
        assert_eq!(resolved, PathBuf::from("C:/Users/demo/AppData/Local/helix"));
    }

    #[test]
    fn windows_data_dir_falls_back_to_user_profile() {
        let resolved = resolve_data_dir(
            None,
            None,
            Some("C:/Users/demo".into()),
            None,
            HostPlatform::Windows,
        );
        assert_eq!(resolved, PathBuf::from("C:/Users/demo/.local/share/helix"));
    }

    #[test]
    fn unix_data_dir_uses_xdg_then_home() {
        let xdg = resolve_data_dir(
            None,
            Some("/home/demo/.local/share".into()),
            Some("/home/demo".into()),
            None,
            HostPlatform::Unix,
        );
        assert_eq!(xdg, PathBuf::from("/home/demo/.local/share/helix"));
        let home = resolve_data_dir(
            None,
            None,
            Some("/home/demo".into()),
            None,
            HostPlatform::Unix,
        );
        assert_eq!(home, PathBuf::from("/home/demo/.local/share/helix"));
    }
}
