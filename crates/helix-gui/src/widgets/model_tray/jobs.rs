use super::*;
impl ModelTray {
    pub fn run(&mut self, job: &'static str, row: Option<ModelRow>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if job == "Load" {
            let probe = rt.spawn(helix_core::runtime::sidecar::live_endpoints());
            cx.spawn(async move |this, cx| match probe.await {
                Ok(endpoints) => {
                    if let Err(e) = this.update(cx, |s, cx| {
                        s.endpoints = endpoints;
                        cx.notify()
                    }) {
                        tracing::debug!("{e}")
                    }
                }
                Err(e) => tracing::warn!("{e}"),
            })
            .detach();
        }
        self.busy = true;
        self.progress = None;
        self.status = format!("{job}…");
        let cancel = if job == "Pull" {
            let token = CancellationToken::new();
            let child = token.child_token();
            self.cancel = Some(token);
            Some(child)
        } else {
            self.cancel = None;
            None
        };
        cx.notify();
        let model = if job == "Probe" {
            self.owner
                .upgrade()
                .map(|c| c.read(cx).model.to_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let (progress_tx, mut progress_rx) = mpsc::channel::<DownloadProgress>(32);
        let task = rt.spawn(async move {
            match job {
                "Install Runtime" => {
                    install_llama_server().await.map_err(|e| e.to_string())?;
                }
                "Update llama.cpp" => {
                    update_llama_server().await.map_err(|e| e.to_string())?;
                }
                "Probe" => {
                    let report = verify_tool_calling("http://127.0.0.1:10100", &model)
                        .await
                        .map_err(|e| e.to_string())?;
                    let db = ModelCatalog::open().map_err(|e| e.to_string())?;
                    report.persist(&db).map_err(|e| e.to_string())?;
                }
                "Pull" => {
                    if let Some(row) = row {
                        let request = tokio::task::spawn_blocking(move || {
                            let db = ModelCatalog::open().map_err(|e| e.to_string())?;
                            if db.list_models().map_err(|e| e.to_string())?.is_empty() {
                                db.seed_bundled().map_err(|e| e.to_string())?;
                            }
                            if let Some(record) =
                                db.get_model(&row.name).map_err(|e| e.to_string())?
                            {
                                DownloadRequest::from_record(&record, &row.quant)
                                    .map_err(|e| e.to_string())
                            } else {
                                Ok(DownloadRequest::new(row.name, row.quant, row.size))
                            }
                        })
                        .await
                        .map_err(|e| e.to_string())??;
                        let token = cancel.unwrap_or_default();
                        download_model(
                            request,
                            move |update| {
                                if let Err(err) = progress_tx.try_send(update) {
                                    tracing::debug!("ModelTray progress skipped: {err}");
                                }
                            },
                            token,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    }
                }
                _ => {
                    let db = ModelCatalog::open().map_err(|e| e.to_string())?;
                    if job == "Sync Catalog"
                        || db.list_models().map_err(|e| e.to_string())?.is_empty()
                    {
                        db.seed_bundled().map_err(|e| e.to_string())?;
                    }
                }
            }
            tokio::task::spawn_blocking(load)
                .await
                .map_err(|e| e.to_string())?
        });
        cx.spawn(async move |this, cx| {
            while let Some(update) = progress_rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        s.progress = Some(update);
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            if let Err(e) = this.update(cx, |s, cx| {
                s.busy = false;
                s.cancel = None;
                s.progress = None;
                match result {
                    Ok(rows) => {
                        s.rows = rows;
                        s.status = if job == "Load" {
                            String::new()
                        } else {
                            format!("{job} complete")
                        }
                    }
                    Err(e) => s.status = e,
                }
                cx.notify()
            }) {
                tracing::debug!("{e}")
            }
        })
        .detach()
    }
}
