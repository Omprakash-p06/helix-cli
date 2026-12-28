use super::*;
impl App {
    pub fn open_file(&mut self, name: String) {
        self.panes.hide_right = false;
        self.inspector.selected.clone_from(&name);
        self.inspector.content.clear();
        self.inspector.error.clear();
        if let Some(j) = &self.jobs {
            let bus = j.bus.clone();
            let root = self.repo.root.clone();
            j.rt.spawn(async move {
                let path = name.to_owned();
                let result = tokio::task::spawn_blocking(move || Document::load_in(&root, path))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                bus.send(Event::Opened(name, result)).await;
            });
        }
    }
    pub fn rollback_snapshot(&mut self, snapshot_id: String) {
        let Some(j) = &self.jobs else { return };
        let bus = j.bus.clone();
        j.rt.spawn(async move {
            let snap = snapshot_id.to_owned();
            let res = tokio::task::spawn_blocking(move || {
                bridge::snapshot_store::restore_file_snapshot(&snap)
            })
            .await;
            match res {
                Ok(Ok(_)) => {
                    bus.send(Event::Chat(RuntimeUiEvent::RepoChanged)).await;
                }
                Ok(Err(err)) => {
                    bus.send(Event::Failure(err)).await;
                }
                Err(err) => {
                    bus.send(Event::Failure(err.to_string())).await;
                }
            }
        });
    }
    pub fn submit(&mut self, tx: &mut rune::Tx) {
        let prompt = self.filters.draft.text.trim().to_owned();
        if self.overlays.top().is_some() {
            return;
        }
        if prompt.is_empty() || self.session.cancel.is_some() {
            return;
        }
        if let Some((a, _, _)) = crate::kernel::commands::COMMANDS
            .iter()
            .find(|(_, n, _)| prompt.strip_prefix('/') == Some(n))
        {
            self.filters.draft.clear();
            self.panes.draft.clear();
            self.command(*a, tx);
            return;
        }
        let Some(j) = &self.jobs else { return };
        if self.endpoint.is_empty() || !matches!(*self.status, RuntimeStatus::Ready(_)) {
            self.command(crate::kernel::commands::Action::Models, tx);
            return;
        }
        self.filters.draft.clear();
        self.panes.draft.clear();
        let s = &mut *self.session;
        s.error.clear();
        s.detached = false;
        let thread = &mut s.threads[s.index];
        thread.updated = Some(Instant::now());
        thread.settled = false;
        thread.turns.push(TurnRecord {
            role: "user".into(),
            text: prompt,
            ..Default::default()
        });
        let turn = Turn {
            endpoint: self.endpoint.clone(),
            model: self.model.to_string(),
            messages: thread
                .turns
                .iter()
                .map(|t| TurnRecord {
                    role: t.role.to_owned(),
                    text: t.text.to_owned(),
                    ..Default::default()
                })
                .collect(),
            web: *self.web,
            tools: ToolsMode::Auto,
            repo: Arc::clone(&self.repo),
        };
        thread.turns.push(TurnRecord {
            role: "assistant".into(),
            ..Default::default()
        });
        self.derived.reset_stream();
        let token = CancellationToken::new();
        s.cancel = Some(token.clone());
        s.started = Some(Instant::now());
        let bus = j.bus.clone();
        j.rt.spawn(async move {
            let mut rx = bridge::start(turn, token);
            while let Some(ev) = rx.recv().await {
                bus.send(Event::Chat(ev)).await;
            }
        });
    }
}
