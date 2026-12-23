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
    /// Repository that carries this model's GGUF quantizations.
    ///
    /// Curated upstream repos usually ship safetensors only, so downloads come
    /// from a separate GGUF mirror (official when the org publishes one,
    /// otherwise a well-known community conversion).
    #[serde(default)]
    pub gguf_repo: Option<String>,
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

    /// Repositories to try, in order, when looking for a GGUF file.
    ///
    /// Prefers the curated mirror, then the model repo itself (some orgs ship
    /// both), then the conventional `<repo>-GGUF` sibling.
    pub fn gguf_candidates(&self) -> Vec<String> {
        let mut candidates = Vec::with_capacity(3);
        let mut push = |candidate: String| {
            if !candidate.is_empty() && !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        };
        if let Some(mirror) = &self.gguf_repo {
            push(mirror.clone());
        }
        push(self.repo_id.clone());
        if !self.repo_id.ends_with("-GGUF") {
            push(format!("{}-GGUF", self.repo_id));
        }
        candidates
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
            family: "test".to_string(),
            param_count_b: 1.0,
            active_params_b: None,
            quant_sizes_gb: std::collections::BTreeMap::new(),
            coding_score: 0.0,
            math_score: 0.0,
            min_vram_gb: 0.0,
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
