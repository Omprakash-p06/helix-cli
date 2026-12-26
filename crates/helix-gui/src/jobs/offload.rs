use super::*;
use helix_core::model_hub::{
    FitMode, HardwareProfile, MagnitudeAvailability, ModelSpec, OffloadStore, compute_offload_plan,
    detect_storage_class,
};

impl App {
    pub fn load_offload_config(&mut self) {
        let model_id = self.model.to_string();
        let store = OffloadStore::load();
        if let Some(m) = self.slots.get_mut(&self.catalog) {
            m.offload.config = store.config_for(&model_id);
            m.offload.storage = detect_storage_class();
        }
    }

    pub fn apply_offload_and_reload(&mut self) {
        let model_id = self.model.to_string();
        let Some(m) = self.slots.get_mut(&self.catalog) else {
            return;
        };
        let cfg = m.offload.config.clone();
        let storage = m.offload.storage;
        let hw = m
            .hardware
            .as_ref()
            .map(HardwareGovernor::headroom)
            .unwrap_or(HardwareProfile {
                cpu_cores: 8,
                ram_gb: 24.0,
                vram_gb: 4.0,
                free_disk_gb: 40.0,
                on_battery: false,
            });
        let active_row = m
            .rows
            .iter()
            .find(|r| r.name == model_id && r.local_path.is_some())
            .cloned();
        m.busy = Some("Applying offload plan…".into());
        m.error.clear();
        let Some(j) = &mut self.jobs else {
            m.busy = None;
            return;
        };
        let bus = j.bus.clone();
        if active_row.is_some() {
            j.server = None;
            *self.status = RuntimeStatus::Starting(model_id.to_owned());
        }
        j.rt.spawn(async move {
            let save_res = tokio::task::spawn_blocking(move || {
                let mut store = OffloadStore::load();
                if model_id.is_empty() || model_id == "local" {
                    store.default = cfg.clone();
                } else {
                    store.per_model.insert(model_id.to_owned(), cfg.clone());
                }
                store.save().map(|()| (model_id, cfg))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));

            let Ok((saved_model, saved_cfg)) = save_res else {
                bus.send(Event::Failure(
                    "Failed to persist offload_config.json".into(),
                ))
                .await;
                return;
            };

            if let Some(row) = active_row
                && let Some(path) = row.local_path
            {
                let is_moe = matches!(row.fit_mode, FitMode::MoeExpertOffload | FitMode::SsdEngram);
                let spec = ModelSpec {
                    repo_id: saved_model.to_owned(),
                    quant: row.quant.to_owned(),
                    size_gb: row.size,
                    param_count_b: (row.size * 1.6).max(1.0),
                    active_params_b: is_moe.then_some(3.0),
                    is_moe,
                    has_ple_or_engram: row.fit_mode == FitMode::SsdEngram,
                    context_length: 16_384,
                };
                let plan = compute_offload_plan(
                    &hw,
                    &spec,
                    &saved_cfg,
                    storage,
                    MagnitudeAvailability::NotInstalled,
                );
                let mut server = LlamaServer::with_model_path(path)
                    .with_fit_mode(row.fit_mode)
                    .with_offload_plan(plan);
                match server.ensure_running().await {
                    Ok(()) => bus.send(Event::Started(saved_model, server)).await,
                    Err(err) => bus.send(Event::Failure(err.to_string())).await,
                }
            } else {
                let list = tokio::task::spawn_blocking(catalog)
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                bus.send(
                    list.map_or_else(Event::Failure, |(rows, label)| Event::Catalog(rows, label)),
                )
                .await;
            }
        });
    }
}
