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

const BUNDLED_CATALOG_JSON: &str = include_str!("../../data/model_catalog.json");

/// One curated open-weight model entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRecord {
    pub repo_id: String,
    pub family: String,
    pub param_count_b: f32,
    pub active_params_b: Option<f32>,
    pub quant_sizes_gb: std::collections::BTreeMap<String, f32>,
    pub coding_score: f32,
    pub math_score: f32,
    pub min_vram_gb: f32,
}

impl ModelRecord {
    /// Download size in GB for a named quantization.
    pub fn size_for_quant(&self, quant: &str) -> Option<f32> {
        self.quant_sizes_gb.get(quant).copied()
    }

    /// True when the record describes a mixture-of-experts model.
    pub fn is_moe(&self) -> bool {
        self.active_params_b.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSpec {
    fetched_at: u64,
    profile: OrchestrationProfile,
}

/// Handle to the cached catalog database.
pub struct ModelCatalog {
    db: Database,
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

    /// Insert every record from the bundled seed catalog.
    pub fn seed_bundled(&self) -> anyhow::Result<usize> {
        let records: Vec<ModelRecord> = serde_json::from_str(BUNDLED_CATALOG_JSON)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CATALOG_MODELS)?;
            for record in &records {
                let encoded = serde_json::to_string(record)?;
                table.insert(record.repo_id.as_str(), encoded.as_str())?;
            }
        }
        write_txn.commit()?;
        Ok(records.len())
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

/// Default catalog path: `HELIX_DATA_DIR`, `XDG_DATA_HOME`, or `~/.local/share`.
pub fn default_catalog_path() -> PathBuf {
    if let Ok(dir) = std::env::var("HELIX_DATA_DIR") {
        return PathBuf::from(dir).join("catalog.redb");
    }
    if let Ok(dir) = std::env::var("XDG_DATA_HOME") {
        return PathBuf::from(dir).join("helix").join("catalog.redb");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("helix")
        .join("catalog.redb")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}
