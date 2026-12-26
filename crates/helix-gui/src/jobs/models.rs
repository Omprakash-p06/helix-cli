use super::*;
use helix_core::model_hub::{
    ForceSync, fetch_arbitrary_repo, remote_catalog_url, revalidate_if_stale, select_quant,
    sync_catalog_with_discovery, sync_remote_manifest,
};

impl App {
    pub fn refresh_models(&mut self) {
        if let Some(j) = &self.jobs
            && self.models().is_some_and(|m| m.busy.is_none())
        {
            if let Some(m) = self.slots.get_mut(&self.catalog) {
                m.busy = Some("Reading model catalog".into());
                m.error.clear()
            }
            let bus = j.bus.clone();
            j.rt.spawn(async move {
                let list = tokio::task::spawn_blocking(catalog)
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                bus.send(
                    list.map_or_else(Event::Failure, |(rows, label)| Event::Catalog(rows, label)),
                )
                .await;
                // Stale-while-revalidate silently in background without blocking UI render.
                if !helix_core::network::offline()
                    && let Ok(Ok(db)) = tokio::task::spawn_blocking(ModelCatalog::open).await
                    && let Ok(true) = revalidate_if_stale(&db).await
                {
                    drop(db);
                    if let Ok(Ok((rows, label))) = tokio::task::spawn_blocking(catalog).await {
                        bus.send(Event::Catalog(rows, label)).await;
                    }
                }
            });
        }
    }

    pub fn sync_hub_models(&mut self) {
        if let Some(j) = &self.jobs
            && self.models().is_some_and(|m| m.busy.is_none())
        {
            if let Some(m) = self.slots.get_mut(&self.catalog) {
                m.busy = Some("Syncing remote manifest & HF Hub…".into());
                m.error.clear();
            }
            let bus = j.bus.clone();
            j.rt.spawn(async move {
                let synced: Result<(Vec<ModelRow>, Option<String>), String> = async {
                    let db = tokio::task::spawn_blocking(ModelCatalog::open)
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    let url = remote_catalog_url();
                    drop(sync_remote_manifest(&db, &url).await);
                    sync_catalog_with_discovery(&db, ForceSync::ForceNow)
                        .await
                        .map_err(|e| e.to_string())?;
                    drop(db);
                    tokio::task::spawn_blocking(catalog)
                        .await
                        .map_err(|e| e.to_string())?
                }
                .await;
                bus.send(
                    synced.map_or_else(Event::Failure, |(rows, label)| Event::Catalog(rows, label)),
                )
                .await;
            });
        }
    }

    pub fn pull_custom_repo(&mut self, raw_spec: String) {
        let Some(m) = self.slots.get_mut(&self.catalog) else {
            return;
        };
        if m.busy.is_some() || self.session.cancel.is_some() {
            return;
        }
        let Some(j) = &self.jobs else { return };
        m.busy = Some(format!("Resolving {raw_spec}…"));
        m.error.clear();
        let bus = j.bus.clone();
        j.rt.spawn(async move {
            let result: Result<Event, String> = async {
                let (repo_id, suffix) = match raw_spec.split_once(':') {
                    Some((r, q)) if !q.trim().is_empty() => {
                        (r.trim().to_string(), Some(q.trim().to_string()))
                    }
                    _ => (raw_spec.trim().to_string(), None),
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
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(db) = ModelCatalog::open() {
                        drop(db.upsert_model(&rec));
                    }
                })
                .await;
                let fetch_bus = bus.clone();
                fetch(row, fetch_bus).await
            }
            .await;
            bus.send(result.unwrap_or_else(Event::Failure)).await;
        });
    }

    pub fn select_model(&mut self, i: usize) {
        let Some(m) = self.slots.get_mut(&self.catalog) else {
            return;
        };
        let Some(row) = m.rows.get(i).cloned() else {
            return;
        };
        if row.action == "Low Disk" || m.busy.is_some() || self.session.cancel.is_some() {
            return;
        }
        let Some(j) = &mut self.jobs else { return };
        if row.local_path.is_some() {
            j.server = None;
            *self.status = RuntimeStatus::Starting(row.name.to_owned())
        }
        m.busy = Some(format!("{} {}", row.action, row.name));
        m.error.clear();
        let bus = j.bus.clone();
        j.rt.spawn(async move {
            let fetch_bus = bus.clone();
            let result = fetch(row, fetch_bus).await;
            bus.send(result.unwrap_or_else(Event::Failure)).await;
        });
    }
}
