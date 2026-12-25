use super::*;
impl ChatPanel {
    pub fn start_local_model(&mut self, model_path: PathBuf, cx: &mut Context<Self>) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        self.server = None;
        let model_name = self.short_model_name().to_owned();
        self.status = if find_runtime_binary(LLAMA_SERVER_BIN).is_none() {
            format!("Installing llama.cpp and starting {model_name}…")
        } else {
            format!("Starting local llama.cpp for {model_name}…")
        };
        cx.notify();
        let task = rt.spawn(async move {
            if find_runtime_binary(LLAMA_SERVER_BIN).is_none() {
                install_llama_server().await.map_err(|e| e.to_string())?;
            }
            let mut server = LlamaServer::with_model_path(model_path);
            server.ensure_running().await.map_err(|e| e.to_string())?;
            Ok::<LlamaServer, String>(server)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            if let Err(e) = this.update(cx, |s, cx| {
                match result {
                    Ok(server) => {
                        let endpoint = server.endpoint().to_string();
                        s.server = Some(server);
                        s.telemetry.update(cx, |t, cx| {
                            t.endpoint = Some(endpoint);
                            cx.notify();
                        });
                        s.status.clear();
                    }
                    Err(err) => s.status = format!("Could not start local runtime: {err}"),
                }
                cx.notify();
            }) {
                tracing::debug!("{e}");
            }
        })
        .detach();
    }

    pub(super) fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.cancel.is_some() || self.tray.is_some() {
            return;
        }
        let prompt = self.input.read(cx).value().trim().to_owned();
        if prompt.is_empty() {
            return;
        }
        if prompt.starts_with('/') {
            match prompt.as_str() {
                "/models" => self.toggle(Tray::Models, w, cx),
                "/web" => self.cycle(cx),
                "/tools" => self.cycle_tools(cx),
                "/open" => w.dispatch_action(Box::new(OpenWorkspace), cx),
                "/new" => w.dispatch_action(Box::new(NewThread), cx),
                _ => w.dispatch_action(Box::new(Palette), cx),
            }
            self.input.update(cx, |s, cx| s.set_value("", w, cx));
            return;
        }
        let Some(endpoint) = self.telemetry.read(cx).endpoint.clone() else {
            if let Some(path) = discover_sidecar_model() {
                self.start_local_model(path, cx);
                self.status =
                    "Starting your local model… send again once the runtime dot turns green."
                        .into();
            } else {
                self.status =
                    "No local model running. Click the model pill (Ctrl+M) to download or start one."
                        .into();
            }
            cx.notify();
            return;
        };
        self.input.update(cx, |s, cx| s.set_value("", w, cx));
        let cancel = self.begin_turn(prompt, cx);
        let mut rx = bridge::start(
            Turn {
                endpoint,
                model: self.model.to_owned(),
                messages: self.history().turns.to_vec(),
                web: self.web,
                tools: self.tools,
                repo: std::sync::Arc::clone(self.workspace.read(cx).active()),
            },
            cancel,
        );

        let stream = self.stream.downgrade();
        let scroll = self.scroll.clone();
        cx.spawn_in(w, async move |this, cx| {
            while let Some(event) = rx.recv().await {
                use RuntimeUiEvent::*;
                let result = match event {
                    TokenDelta(_) | ThinkingDelta(_) | ResearchProgress(_) => {
                        stream.update(cx, |s, cx| {
                            match event {
                                TokenDelta(t) => s.push(&t, Delta::Answer),
                                ThinkingDelta(t) => s.push(&t, Delta::Thought),
                                ResearchProgress(b) => s.research = b,
                                _ => return,
                            }
                            let end = scroll.item_count();
                            if end > 0 {
                                scroll.remeasure_items(end - 1..end);
                            }
                            cx.notify()
                        })
                    }
                    _ => this.update_in(cx, |s, w, cx| s.dispatch(event, w, cx)),
                };
                if result.is_err() {
                    break;
                }
            }
        })
        .detach()
    }

    pub fn request_approval(
        &mut self,
        req: crate::widgets::tool_card::Request,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ToolCard> {
        let card = cx.new(|cx| ToolCard::new(req, self.inspector.clone(), cx));
        w.focus(&card.read(cx).focus.clone(), cx);
        self.stream.update(cx, |s, cx| {
            s.cards.push(card.clone());
            cx.notify()
        });
        self.jump(cx);
        cx.notify();
        card
    }
    fn dispatch(&mut self, event: RuntimeUiEvent, w: &mut Window, cx: &mut Context<Self>) {
        match event {
            RuntimeUiEvent::ToolCallRequested(req) => {
                self.request_approval(req, w, cx);
            }
            RuntimeUiEvent::ToolResult(ok, out) => {
                if let Some(card) = self.stream.read(cx).cards.last().cloned() {
                    card.update(cx, |s, cx| {
                        s.complete(if ok { Ok(out) } else { Err(out) }, cx)
                    })
                }
                return;
            }
            RuntimeUiEvent::TurnFinalized(result) => {
                self.cancel = None;
                if let Err(e) = result {
                    for card in self.stream.read(cx).cards.clone() {
                        if matches!(
                            card.read(cx).state,
                            ToolState::PendingApproval | ToolState::Running
                        ) {
                            card.update(cx, |s, cx| s.complete(Err(e.to_owned()), cx))
                        }
                    }
                    self.status = e;
                }
                self.stream.update(cx, |s, cx| {
                    s.finish();
                    cx.notify()
                });
                let next = cx.new(|_| ActiveStreamEntity::new(&self.inspector));
                let finished = std::mem::replace(&mut self.stream, next);
                self.sessions[self.session].history.commit(finished, cx);
                if self.auto_scroll {
                    self.scroll.scroll_to_end()
                }
                self.input.update(cx, |s, cx| s.focus(w, cx));
            }
            _ => return,
        }
        cx.notify()
    }
}
