use super::*;
use bridge::RuntimeUiEvent::*;
use helix_core::tokens::count_tokens;
use kernel::scheduler::{Phase::*, Stage};
pub fn build() -> Result<LifecycleScheduler<App>, String> {
    LifecycleScheduler::build(vec![
        Stage::new("events", Ingest, ingest),
        Stage::new("derive", Derive, derive).after("events"),
        Stage::new("publish", React, react).after("derive"),
        Stage::new("save", Persist, persist).after("publish"),
    ])
}
pub fn poll(app: &mut App, now: f64, tx: &mut Tx) -> bool {
    app.save.now = now;
    let mut dirty = false;
    if let Some(p) = PIPE.get() {
        for stage in &p.0 {
            dirty |= (stage.run)(app, tx)
        }
    }
    if app.session.cancel.is_some()
        && app
            .session
            .current()
            .turns
            .last()
            .is_some_and(|t| t.text.is_empty() && t.thought.is_empty() && t.cards.is_empty())
    {
        tx.wake_after(std::time::Duration::from_millis(120));
        return true;
    }
    dirty
}
fn ingest(s: &mut App, tx: &mut Tx) -> bool {
    if let Some(j) = &mut s.jobs {
        while let Ok(e) = j.rx.try_recv() {
            s.pending.push(e);
            if s.pending.len() == 256 {
                tx.request_poll();
                break;
            }
        }
    }
    false
}
#[derive(Default)]
pub struct Derived {
    parser: Parser,
    delta: TurnRecord,
    status: Option<RuntimeStatus>,
    endpoint: Option<String>,
}
impl Derived {
    pub fn reset_stream(&mut self) {
        self.parser = Parser::default();
        self.delta = TurnRecord::default();
    }
}
fn derive(s: &mut App, _: &mut Tx) -> bool {
    let derived = &mut s.derived;
    for event in &s.pending {
        match event {
            Event::Chat(TokenDelta(t)) => derived.parser.push(t, &mut derived.delta),
            Event::Chat(ThinkingDelta(t)) => derived.delta.thought.push_str(t),
            Event::Chat(ResetTurnDraft) => derived.reset_stream(),
            Event::Chat(TurnFinalized(_)) => {
                derived.parser.finish(&mut derived.delta);
                if let Some(start) = s.session.started
                    && matches!(*s.status, RuntimeStatus::Ready(_))
                    && let Some(turn) = s.session.current().turns.last()
                {
                    let n = count_tokens(&format!(
                        "{}{}{}{}",
                        turn.thought, derived.delta.thought, turn.text, derived.delta.text
                    ));
                    let rate = f32::from(u16::try_from(n).unwrap_or(u16::MAX))
                        / start.elapsed().as_secs_f32().max(0.001);
                    derived.status = Some(RuntimeStatus::Ready(rate));
                }
            }
            Event::Probe(_, urls, _) if !matches!(*s.status, RuntimeStatus::Starting(_)) => {
                let selected = s
                    .jobs
                    .as_ref()
                    .and_then(|j| j.server.as_ref())
                    .map(|v| v.endpoint().to_owned())
                    .filter(|url| urls.contains(url))
                    .or_else(|| urls.first().cloned())
                    .unwrap_or_default();
                if selected != s.endpoint {
                    derived.status = Some(if selected.is_empty() {
                        RuntimeStatus::Offline
                    } else {
                        RuntimeStatus::Ready(0.)
                    });
                    derived.endpoint = Some(selected);
                }
            }
            _ => {}
        }
    }
    for event in &mut s.pending {
        if let Event::Repo(repo) = event {
            repo.added = repo.changes.iter().map(|f| f.added).sum();
            repo.removed = repo.changes.iter().map(|f| f.removed).sum();
        }
    }
    false
}
fn react(s: &mut App, tx: &mut Tx) -> bool {
    if s.pending.is_empty() {
        return false;
    }
    let derived = &mut s.derived;
    if let Some(status) = derived.status.take() {
        Tracked::set(&mut s.status, status);
    }
    if let Some(url) = derived.endpoint.take() {
        s.endpoint = url;
    }
    if (!derived.delta.text.is_empty() || !derived.delta.thought.is_empty())
        && let Some(turn) = s.session.active()
    {
        let delta = std::mem::take(&mut derived.delta);
        if !delta.thought.is_empty() {
            if turn.thought.is_empty() {
                let trimmed = delta.thought.trim_start();
                if !trimmed.is_empty() {
                    turn.expanded = true;
                    turn.thought.push_str(trimmed);
                }
            } else {
                turn.thought.push_str(&delta.thought);
            }
        }
        if !delta.text.is_empty() {
            if turn.text.is_empty() {
                let trimmed = delta.text.trim_start();
                if !trimmed.is_empty() {
                    turn.expanded = false;
                    turn.text.push_str(trimmed);
                }
            } else {
                turn.text.push_str(&delta.text);
            }
        }
    }
    let mut auto_activate: Option<String> = None;
    for event in s.pending.drain(..) {
        match event {
            Event::Repo(repo) => {
                if repo.files != s.repo.files
                    || repo.changes != s.repo.changes
                    || repo.branch != s.repo.branch
                    || repo.name != s.repo.name
                {
                    *s.repo = Arc::new(repo)
                }
            }
            Event::Probe(hw, urls, local_models) => {
                if let Some(m) = s.slots.get_mut(&s.catalog) {
                    m.hardware = Some(hw);
                    m.endpoints = urls;
                    m.local_models = local_models;
                }
            }
            Event::Chat(e) => {
                let session = &mut *s.session;
                let index = session.index;
                let Some(turn) = session.threads[index].turns.last_mut() else {
                    continue;
                };
                match e {
                    TokenDelta(_) | ThinkingDelta(_) => {}
                    ResetTurnDraft => {
                        turn.thought.clear();
                        turn.text.clear();
                        turn.expanded = false;
                    }
                    ResearchProgress(r) => turn.research = r,
                    RepoChanged => {
                        if let Some(j) = &s.jobs {
                            j.refresh_repo(s.repo.root.clone());
                        }
                    }
                    ToolCallRequested(req) => {
                        let target = req.args["absolutePath"]
                            .as_str()
                            .or(req.args["path"].as_str())
                            .or(req.args["action"].as_str())
                            .or(req.args["url"].as_str())
                            .unwrap_or_default()
                            .to_string();
                        turn.cards.push(Card {
                            name: req.name.clone(),
                            target,
                            snapshot_id: req.snapshot_id.clone(),
                            state: "Pending approval",
                            output: String::new(),
                        });
                        session.pending = Some(req);
                        tx.focus_when_shown("approve", false)
                    }
                    ToolResult(ok, out) => {
                        if let Some(card) = turn.cards.last_mut() {
                            card.state = if ok { "Completed" } else { "Failed" };
                            card.output = out
                        }
                    }
                    TurnFinalized(result) => {
                        if let Err(e) = result {
                            session.error = e;
                            if let Some(card) = turn.cards.last_mut()
                                && matches!(card.state, "Running" | "Pending approval")
                            {
                                card.state = "Failed"
                            }
                        }
                        session.started = None;
                        session.pending = None;
                        session.cancel = None;
                    }
                }
            }
            Event::Opened(path, result) => {
                if path == s.inspector.selected {
                    match result {
                        Ok(doc) => {
                            s.inspector.content = if doc.patch.is_empty() || s.inspector.files {
                                doc.text
                            } else {
                                doc.patch
                            }
                        }
                        Err(e) => s.inspector.error = e,
                    }
                }
            }
            Event::SavedError(e) => s.session.error = e,
            other => {
                if let Some(m) = s.slots.get_mut(&s.catalog) {
                    match other {
                        Event::Catalog(rows, label) => {
                            m.rows = rows;
                            m.synced_label = label;
                            m.busy = None;
                            m.active_pull = None;
                            m.pull_cancel = None;
                        }
                        Event::RemoteSearch(seq, res) => {
                            m.apply_remote_results(seq, res);
                        }
                        Event::PullProgress(p) => {
                            m.apply_pull_progress(&p);
                        }
                        Event::Pulled(repo_id, rows, label) => {
                            m.rows = rows;
                            m.synced_label = label;
                            m.busy = None;
                            m.active_pull = None;
                            m.pull_cancel = None;
                            m.tab = ModelTab::Installed;
                            m.remote
                                .results
                                .retain(|r| !r.name.eq_ignore_ascii_case(&repo_id));
                            auto_activate = Some(repo_id);
                        }
                        Event::Failure(e) => {
                            m.apply_pull_error(e);
                            if matches!(*s.status, RuntimeStatus::Starting(_)) {
                                *s.status = RuntimeStatus::Offline;
                                s.endpoint.clear()
                            }
                        }
                        Event::Started(name, server) => {
                            s.endpoint = server.endpoint().into();
                            if let Some(j) = &mut s.jobs {
                                j.server = Some(server)
                            }
                            *s.model = name;
                            *s.status = RuntimeStatus::Ready(0.);
                            m.busy = None;
                            m.active_pull = None;
                            m.pull_cancel = None;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if let Some(repo_id) = auto_activate {
        s.activate_downloaded_model(&repo_id);
    }
    true
}
fn persist(s: &mut App, tx: &mut Tx) -> bool {
    if s.overlays.top() == Some(crate::kernel::overlays::Overlay::ModelTray) {
        let query = s.filters.models.text.clone();
        let now = s.save.now;
        let net = if helix_core::network::offline() {
            NetworkMode::Offline
        } else {
            NetworkMode::Online
        };
        let (schedule_wake, due) = match s.slots.get_mut(&s.catalog) {
            Some(m) => {
                let w = m.on_search_input(&query, now, net);
                let d = m.take_due_search(now);
                (w, d)
            }
            None => (false, None),
        };
        if schedule_wake {
            tx.wake_after(std::time::Duration::from_millis(310));
        }
        if let Some((seq, q)) = due {
            s.dispatch_remote_search(seq, q);
        }
    }
    let Some(j) = &s.jobs else { return false };
    if s.panes.draft != s.filters.draft.text {
        s.panes.draft.clone_from(&s.filters.draft.text);
    }
    let version = Tracked::version(&s.panes);
    if version != s.save.version {
        s.save.version = version;
        s.save.due = Some(s.save.now + persist::DELAY.as_secs_f64());
        tx.wake_after(persist::DELAY)
    }
    if s.save.due.is_some_and(|t| t <= s.save.now) {
        s.save.due = None;
        let snapshot = (*s.panes).clone();
        let bus = j.bus.clone();
        j.rt.spawn(async move {
            match tokio::task::spawn_blocking(move || persist::write(&snapshot)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => bus.send(Event::SavedError(e.to_string())).await,
                Err(e) => bus.send(Event::SavedError(e.to_string())).await,
            }
        });
    }
    false
}
