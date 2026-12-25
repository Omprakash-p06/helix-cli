use super::{
    HardwareProfile, ModelCatalog, ModelRecord, catalog::data_dir, governor::HardwareGovernor,
    ranker::rank_catalog,
};
#[derive(Clone, Debug)]
pub struct ModelRow {
    pub name: String,
    pub quant: String,
    pub size: f32,
    pub fit: &'static str,
    pub speed: f64,
    pub measured: bool,
    pub code: f32,
    pub math: f32,
    pub action: &'static str,
    pub local_path: Option<std::path::PathBuf>,
}
#[derive(Debug, PartialEq)]
pub enum Cache {
    Local,
    Remote,
}
impl ModelRow {
    pub fn from_record(
        r: &ModelRecord,
        hw: &HardwareProfile,
        quant: String,
        size: f32,
        cached: Cache,
    ) -> Self {
        let candidate = super::ranker::ModelCandidate::for_size(r, hw, size);
        let fit = if size <= hw.vram_gb {
            "GPU"
        } else if candidate.requires_ssd_offload {
            if HardwareGovernor::battery_warning(hw, &candidate) {
                "⚡ SSD MoE"
            } else {
                "SSD MoE"
            }
        } else {
            "Hybrid"
        };
        let action = if cached == Cache::Local {
            "Use"
        } else if size > 0. && HardwareGovernor::fits_disk(size, hw.free_disk_gb) {
            "Pull"
        } else {
            "Low Disk"
        };
        Self {
            name: candidate.repo_id,
            quant,
            size,
            fit,
            speed: f64::from(candidate.est_tok_per_sec),
            measured: false,
            code: r.coding_score,
            math: r.math_score,
            action,
            local_path: None,
        }
    }
}
#[expect(
    clippy::cast_precision_loss,
    reason = "File sizes in GB are display values; f32 precision is sufficient"
)]
fn scan_local_ggufs(dir: &std::path::Path) -> Vec<(String, f32)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.to_lowercase().ends_with(".gguf") {
                return None;
            }
            let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let gb = bytes as f32 / 1_000_000_000.0;
            Some((name, gb))
        })
        .collect()
}

pub fn match_local_gguf(
    model_name: &str,
    quants: &std::collections::BTreeMap<String, f32>,
    local_files: &[(String, f32)],
) -> Option<(String, f32, usize)> {
    let needle = model_name.to_lowercase();
    for (idx, (filename, file_gb)) in local_files.iter().enumerate() {
        let lower = filename.to_lowercase();
        if !lower.ends_with(".gguf") || !lower.contains(&needle) {
            continue;
        }
        let matched_quant = quants
            .keys()
            .find(|q| lower.contains(&q.to_lowercase()))
            .cloned()
            .unwrap_or_else(|| "local".to_string());
        let size = if *file_gb > 0.01 {
            *file_gb
        } else {
            quants.get(&matched_quant).copied().unwrap_or(0.0)
        };
        return Some((matched_quant, size, idx));
    }
    None
}

pub fn load() -> Result<Vec<ModelRow>, String> {
    let catalog = ModelCatalog::open().map_err(|e| e.to_string())?;
    let hw = HardwareGovernor::probe().headroom();
    let records = catalog.list_models().map_err(|e| e.to_string())?;
    let models_dir = data_dir().join("models");
    let local_files = scan_local_ggufs(&models_dir);
    let mut matched_indices = std::collections::HashSet::new();
    let mut rows: Vec<ModelRow> = rank_catalog(&hw, &records)
        .into_iter()
        .filter_map(|m| {
            let r = records.iter().find(|r| r.repo_id == m.repo_id)?;
            let name = m.repo_id.split('/').next_back()?;
            let (quant, size, cache, local_path) = if let Some((local_q, local_gb, idx)) =
                match_local_gguf(name, &r.quant_sizes_gb, &local_files)
            {
                matched_indices.insert(idx);
                let path = models_dir.join(&local_files[idx].0);
                (local_q, local_gb, Cache::Local, Some(path))
            } else if m.fits_disk {
                (m.quant, m.size_gb, Cache::Remote, None)
            } else {
                let (q, s) = r
                    .quant_sizes_gb
                    .iter()
                    .min_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(q, s)| (q.to_owned(), *s))?;
                (q, s, Cache::Remote, None)
            };
            let mut row = ModelRow::from_record(r, &hw, quant, size, cache);
            row.local_path = local_path;
            if let Ok(Some(probe)) = catalog.get_probe(&m.repo_id)
                && let Some(speed) = probe["tok_per_sec"].as_f64()
            {
                row.speed = speed;
                row.measured = true
            }
            Some(row)
        })
        .collect();
    // Also surface any local GGUF files not present in the bundled catalog.
    for (idx, (filename, file_gb)) in local_files.iter().enumerate() {
        if matched_indices.contains(&idx) {
            continue;
        }
        let stem = filename
            .strip_suffix(".gguf")
            .or_else(|| filename.strip_suffix(".GGUF"))
            .unwrap_or(filename);
        let fit = if *file_gb <= hw.vram_gb {
            "GPU"
        } else {
            "Hybrid"
        };
        rows.push(ModelRow {
            name: stem.to_owned(),
            quant: "local".to_owned(),
            size: *file_gb,
            fit,
            speed: 0.0,
            measured: false,
            code: 0.0,
            math: 0.0,
            action: "Use",
            local_path: Some(models_dir.join(filename)),
        });
    }
    // Pin downloaded ("Use") models to the top while preserving rank order.
    rows.sort_by_key(|r| r.action != "Use");
    Ok(rows)
}
