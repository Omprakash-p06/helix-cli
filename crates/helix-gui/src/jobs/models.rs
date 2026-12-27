use super::*;
use helix_core::model_hub::{
    ForceSync, fetch_arbitrary_repo, hf_base_url, hf_token, remote_catalog_url,
    resolve_repo_ggufs_from_tree, revalidate_if_stale, search_remote_gguf, select_quant,
    sync_catalog_with_discovery, sync_remote_manifest,
};

fn begin_pull(m: &mut Models, repo_id: &str, quant: &str, busy_msg: String) -> CancellationToken {
    let cancel = CancellationToken::new();
    m.error.clear();
    m.busy = Some(busy_msg);
    m.active_pull = Some(PullStatus {
        repo_id: repo_id.to_owned(),
        quant: quant.to_owned(),
        downloaded_bytes: 0,
        total_bytes: 0,
    });
    m.pull_cancel = Some(cancel.child_token());
    cancel
}

fn spawn_with_bus<F, Fut>(j: &Jobs, task: F)
where
    F: FnOnce(Bus) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let bus = j.bus.clone();
    j.rt.spawn(async move { task(bus).await });
}

impl App {
    pub fn refresh_models(&mut self) {
        if let Some(j) = &self.jobs
            && self.models().is_some_and(|m| m.busy.is_none())
        {
            if let Some(m) = self.slots.get_mut(&self.catalog) {
                m.busy = Some("Reading model catalog".into());
                m.error.clear()
            }
            spawn_with_bus(j, move |bus| async move {
                let list = tokio::task::spawn_blocking(catalog)
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                bus.send(
                    list.map_or_else(Event::Failure, |(rows, label)| Event::Catalog(rows, label)),
                )
                .await;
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
            spawn_with_bus(j, move |bus| async move {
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

    pub fn dispatch_remote_search(&mut self, seq: u64, query: String) {
        if helix_core::network::offline() {
            return;
        }
        let Some(j) = &self.jobs else { return };
        spawn_with_bus(j, move |bus| async move {
            let res: Result<Vec<ModelRow>, String> = async {
                let records = search_remote_gguf(&query)
                    .await
                    .map_err(|e| e.to_string())?;
                let hw =
                    tokio::task::spawn_blocking(|| HardwareGovernor::probe().ranking_profile())
                        .await
                        .map_err(|e| e.to_string())?;
                let rows = records
                    .iter()
                    .map(|rec| {
                        let (quant, size) = select_quant(rec, &hw)
                            .or_else(|| {
                                rec.quant_sizes_gb
                                    .iter()
                                    .min_by(|a, b| a.1.total_cmp(b.1))
                                    .map(|(q, s)| (q.to_owned(), *s))
                            })
                            .unwrap_or_else(|| ("Q4_K_M".into(), 4.0));
                        ModelRow::from_record(rec, &hw, quant, size, inventory::Cache::Remote)
                    })
                    .collect();
                Ok(rows)
            }
            .await;
            bus.send(Event::RemoteSearch(seq, res)).await;
        });
    }

    pub fn trigger_remote_search_now(&mut self) {
        let query = self.filters.models.text.to_owned();
        let net = if helix_core::network::offline() {
            NetworkMode::Offline
        } else {
            NetworkMode::Online
        };
        let due = self
            .slots
            .get_mut(&self.catalog)
            .and_then(|m| m.trigger_search_now(&query, net));
        if let Some((seq, q)) = due {
            self.dispatch_remote_search(seq, q);
        }
    }

    pub fn cancel_model_pull(&mut self) {
        if let Some(m) = self.slots.get_mut(&self.catalog) {
            if let Some(tok) = m.pull_cancel.take() {
                tok.cancel();
            }
            m.active_pull = None;
            m.busy = None;
        }
    }

    pub fn dismiss_model_error(&mut self) {
        if let Some(m) = self.slots.get_mut(&self.catalog) {
            m.dismiss_error();
        }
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
        let cancel = if row.local_path.is_some() {
            j.server = None;
            *self.status = RuntimeStatus::Starting(row.name.to_owned());
            m.busy = Some(format!("{} {}", row.action, row.name));
            m.error.clear();
            CancellationToken::new()
        } else {
            begin_pull(
                m,
                &row.name,
                &row.quant,
                format!("{} {}", row.action, row.name),
            )
        };
        spawn_with_bus(j, move |bus| async move {
            let result = fetch(row, bus.clone(), cancel).await;
            bus.send(result.unwrap_or_else(Event::Failure)).await;
        });
    }

    pub fn activate_downloaded_model(&mut self, repo_id: &str) {
        let found_idx = self.models().and_then(|m| {
            m.rows
                .iter()
                .position(|r| r.name.eq_ignore_ascii_case(repo_id) && r.local_path.is_some())
                .or_else(|| {
                    let needle = repo_id
                        .rsplit('/')
                        .next()
                        .unwrap_or(repo_id)
                        .trim_end_matches("-GGUF")
                        .to_ascii_lowercase();
                    m.rows.iter().position(|r| {
                        r.local_path.is_some() && r.name.to_ascii_lowercase().contains(&needle)
                    })
                })
        });
        if let Some(idx) = found_idx {
            self.select_model(idx);
        }
    }
}
