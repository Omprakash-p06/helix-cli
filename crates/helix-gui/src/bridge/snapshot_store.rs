//! File-level pre-execution snapshots for GUI `write_file` mutations and rollback.

use std::fs;
use std::path::{Path, PathBuf};

use helix_core::model_hub::catalog::data_dir;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Serialize, Deserialize)]
struct FileSnapshotMeta {
    original_path: PathBuf,
    existed: bool,
}

fn snapshots_dir() -> PathBuf {
    data_dir().join("snapshots")
}

/// Capture a file-level snapshot before a `write_file` mutation so the user can roll back.
pub fn capture_file_snapshot(repo_root: &Path, args: &Value) -> Option<String> {
    let rel = args
        .get("path")
        .or_else(|| args.get("file_path"))
        .and_then(Value::as_str)?;
    let target = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        repo_root.join(rel)
    };
    let dir = snapshots_dir();
    fs::create_dir_all(&dir).ok()?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let id = format!("file-snap-{ts}");
    let existed = target.is_file();
    if existed {
        fs::copy(&target, dir.join(format!("{id}.bak"))).ok()?;
    }
    let meta = FileSnapshotMeta {
        original_path: target,
        existed,
    };
    let raw = serde_json::to_string_pretty(&meta).ok()?;
    fs::write(dir.join(format!("{id}.json")), raw).ok()?;
    Some(id)
}

/// Restore a previously captured file snapshot (or remove a newly created file).
pub fn restore_file_snapshot(snapshot_id: &str) -> Result<String, String> {
    let dir = snapshots_dir();
    let meta_path = dir.join(format!("{snapshot_id}.json"));
    let raw = fs::read_to_string(&meta_path)
        .map_err(|e| format!("snapshot '{snapshot_id}' metadata not found: {e}"))?;
    let meta: FileSnapshotMeta =
        serde_json::from_str(&raw).map_err(|e| format!("corrupt snapshot metadata: {e}"))?;
    if meta.existed {
        let bak_path = dir.join(format!("{snapshot_id}.bak"));
        fs::copy(&bak_path, &meta.original_path)
            .map_err(|e| format!("failed to restore {}: {e}", meta.original_path.display()))?;
        Ok(format!("Restored {}", meta.original_path.display()))
    } else {
        if meta.original_path.exists() {
            fs::remove_file(&meta.original_path)
                .map_err(|e| format!("failed to remove {}: {e}", meta.original_path.display()))?;
        }
        Ok(format!(
            "Removed newly created {}",
            meta.original_path.display()
        ))
    }
}
