//! Remote model pull and safe local model deletion jobs for `ModelTray`.

use super::*;
use helix_core::model_hub::{
    fetch_arbitrary_repo, hf_base_url, hf_token, resolve_repo_ggufs_from_tree, select_quant,
};

use super::models::{begin_pull, spawn_with_bus};

impl App {
    pub fn arm_delete_model(&mut self, i: usize) {
        if let Some(m) = self.slots.get_mut(&self.catalog)
            && let Some(row) = m.rows.get(i)
            && row.local_path.is_some()
        {
            let name = row.name.to_owned();
            m.arm_delete(&name);
        }
    }

    pub fn cancel_delete_model(&mut self) {
        if let Some(m) = self.slots.get_mut(&self.catalog) {
            m.cancel_delete();
        }
    }

    pub fn confirm_delete_model(&mut self, i: usize) {
        let Some((name, path)) = self.models().and_then(|m| {
            let row = m.rows.get(i)?;
            Some((row.name.to_owned(), row.local_path.as_ref()?.to_path_buf()))
        }) else {
            return;
        };
        if self.models().is_some_and(|m| m.busy.is_some()) || self.session.cancel.is_some() {
            return;
        }
        let was_active = self.model.eq_ignore_ascii_case(&name);
        if was_active {
            if let Some(j) = &mut self.jobs {
                j.server = None;
            }
            *self.status = RuntimeStatus::Offline;
            *self.model = "local".into();
            self.endpoint.clear();
        }
        if let Some(m) = self.slots.get_mut(&self.catalog) {
            m.confirm_delete = None;
            m.error.clear();
            m.busy = Some(format!("Deleting {name}…"));
        }
        let Some(j) = &self.jobs else { return };
        spawn_with_bus(j, move |bus| async move {
            if was_active {
                // Allow Windows OS file handle from stopped llama-server to release cleanly.
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let res = tokio::task::spawn_blocking(move || {
                inventory::delete_local_model(&path)?;
                catalog()
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            bus.send(res.map_or_else(Event::Failure, |(rows, label)| Event::Catalog(rows, label)))
                .await;
        });
    }

    pub fn pull_remote_row(&mut self, index: usize) {
        let Some(row) = self
            .models()
            .and_then(|m| m.remote.results.get(index))
            .cloned()
        else {
            return;
        };
        if row.action == "Low Disk"
            || self.models().is_some_and(|m| m.busy.is_some())
            || self.session.cancel.is_some()
        {
            return;
        }
        let Some(m) = self.slots.get_mut(&self.catalog) else {
            return;
        };
        let cancel = begin_pull(m, &row.name, &row.quant, format!("Resolving {}…", row.name));
        let Some(j) = &self.jobs else { return };
        spawn_with_bus(j, move |bus| async move {
            let result: Result<Event, String> = async {
                let mut target_row = row;
                let base = hf_base_url();
                let tok = hf_token();
                if let Ok(tree_quants) =
                    resolve_repo_ggufs_from_tree(&base, tok.as_deref(), &target_row.name).await
                    && !tree_quants.is_empty()
                {
                    let hw =
                        tokio::task::spawn_blocking(|| HardwareGovernor::probe().ranking_profile())
                            .await
                            .map_err(|e| e.to_string())?;
                    if let Some((q, s)) = helix_core::model_hub::hf_discovery::auto_select_quant(
                        &tree_quants,
                        &hw,
                        helix_core::model_hub::hf_discovery::ModelTopology::Dense,
                    ) {
                        target_row.quant = q;
                        target_row.size = s;
                    } else if let Some(min_gb) = tree_quants.values().copied().reduce(f32::min) {
                        return Err(format!(
                            "{} does not fit on disk (smallest quant is {:.1} GB; {:.1} GB free with 5 GB buffer required)",
                            target_row.name, min_gb, hw.free_disk_gb
                        ));
                    }
                }
                fetch(target_row, bus.clone(), cancel).await
            }
            .await;
            bus.send(result.unwrap_or_else(Event::Failure)).await;
        });
    }

    pub fn pull_custom_repo(&mut self, raw_spec: String) {
        let Some(m) = self.slots.get_mut(&self.catalog) else {
            return;
        };
        if m.busy.is_some() || self.session.cancel.is_some() {
            return;
        }
        let cancel = begin_pull(m, &raw_spec, "", format!("Resolving {raw_spec}…"));
        let Some(j) = &self.jobs else { return };
        spawn_with_bus(j, move |bus| async move {
            let result: Result<Event, String> = async {
                let (repo_id, suffix) = match raw_spec.split_once(':') {
                    Some((r, q)) if !q.trim().is_empty() => {
                        (r.trim().to_owned(), Some(q.trim().to_owned()))
                    }
                    _ => (raw_spec.trim().to_owned(), None),
                };
                let rec = fetch_arbitrary_repo(&repo_id)
                    .await
                    .map_err(|e| e.to_string())?;
                let hw =
                    tokio::task::spawn_blocking(|| HardwareGovernor::probe().ranking_profile())
                        .await
                        .map_err(|e| e.to_string())?;
                let (quant, size) = match suffix {
                    Some(q) => {
                        let s = rec.size_for_quant(&q).unwrap_or(4.0);
                        (q, s)
                    }
                    None => select_quant(&rec, &hw).unwrap_or_else(|| ("Q4_K_M".into(), 4.0)),
                };
                let row = ModelRow::from_record(&rec, &hw, quant, size, inventory::Cache::Remote);
                drop(
                    tokio::task::spawn_blocking(move || {
                        if let Ok(db) = ModelCatalog::open() {
                            drop(db.upsert_model(&rec));
                        }
                    })
                    .await,
                );
                fetch(row, bus.clone(), cancel).await
            }
            .await;
            bus.send(result.unwrap_or_else(Event::Failure)).await;
        });
    }
}
