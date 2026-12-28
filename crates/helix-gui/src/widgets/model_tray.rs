use crate::{
    actions::*,
    panels::chat::{ChatPanel, Tray},
    widgets::{
        button,
        skeleton::{COLUMNS, ModelTraySkeleton},
    },
};
use gpui_kit::{
    base::Disableable,
    component::{
        ActiveTheme,
        button::ButtonVariants,
        input::{Input, InputEvent, InputState},
        popover::Popover,
    },
    prelude::FluentBuilder,
    *,
};
use helix_core::{
    model_hub::{
        DownloadProgress, DownloadRequest, HardwareProfile, ModelCatalog, ModelRecord,
        catalog::data_dir,
        download_model,
        ranker::{DISK_SAFETY_BUFFER_GB, estimate_tok_per_sec, rank_catalog},
    },
    runtime::{install_llama_server, update_llama_server, verify_tool_calling},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
#[derive(Clone, Debug)]
pub struct ModelRow {
    pub name: String,
    pub quant: String,
    pub size: f32,
    pub fit: &'static str,
    pub speed: f64,
    measured: bool,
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
        let fit = if size <= hw.vram_gb {
            "GPU"
        } else if r.is_moe() && size > hw.vram_gb + hw.ram_gb {
            if hw.on_battery {
                "⚡ SSD MoE"
            } else {
                "SSD MoE"
            }
        } else {
            "Hybrid"
        };
        let action = if cached == Cache::Local {
            "Use"
        } else if size > 0. && size + DISK_SAFETY_BUFFER_GB <= hw.free_disk_gb {
            "Pull"
        } else {
            "Low Disk"
        };
        Self {
            name: r.repo_id.clone(),
            quant,
            size,
            fit,
            speed: f64::from(estimate_tok_per_sec(r, hw)),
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

fn load() -> Result<Vec<ModelRow>, String> {
    let catalog = ModelCatalog::open().map_err(|e| e.to_string())?;
    let hw = helix_core::model_hub::detect_hardware();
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
#[derive(Debug)]
pub struct ModelTray {
    pub search: Entity<InputState>,
    pub rows: Vec<ModelRow>,
    pub selected: usize,
    filter: &'static str,
    owner: WeakEntity<ChatPanel>,
    pub status: String,
    pub progress: Option<DownloadProgress>,
    cancel: Option<CancellationToken>,
    busy: bool,
}
impl ModelTray {
    pub fn new(owner: WeakEntity<ChatPanel>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Search models"));
        cx.subscribe(&search, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.selected = 0;
                cx.notify()
            }
        })
        .detach();
        Self {
            owner,
            search,
            rows: vec![],
            selected: 0,
            filter: "All",
            status: String::new(),
            progress: None,
            cancel: None,
            busy: false,
        }
    }
    pub fn cancel_download(&mut self, cx: &mut Context<Self>) {
        if let Some(token) = self.cancel.take() {
            token.cancel();
            self.status = "Cancelling download…".into();
            cx.notify();
        }
    }
    fn filtered(&self, cx: &App) -> Vec<usize> {
        let query = self.search.read(cx).value().to_lowercase();
        let mut rows = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let matches_query = r.name.to_lowercase().contains(&query);
                let matches_filter = self.filter != "Downloaded" || r.action == "Use";
                (matches_query && matches_filter).then_some(i)
            })
            .collect::<Vec<_>>();
        match self.filter {
            "Coding" => rows.sort_by(|&a, &b| self.rows[b].code.total_cmp(&self.rows[a].code)),
            "Math" => rows.sort_by(|&a, &b| self.rows[b].math.total_cmp(&self.rows[a].math)),
            _ => {}
        }
        rows
    }
    pub fn run(&mut self, job: &'static str, row: Option<ModelRow>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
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
    fn row(&self, index: usize, position: usize, cx: &Context<Self>) -> Stateful<Div> {
        let r = &self.rows[index];
        let color = match r.fit {
            "GPU" => cx.theme().success,
            "Hybrid" => cx.theme().primary,
            _ => cx.theme().warning,
        };
        let tooltip = if r.action == "Low Disk" {
            format!(
                "{} requires {:.1} GB including the 5 GB reserve",
                r.name,
                r.size + DISK_SAFETY_BUFFER_GB
            )
        } else {
            format!("{} {}", r.action, r.name)
        };
        let action = button(SharedString::from(r.name.clone()), r.action)
            .accessibility_label(format!("{} {}", r.action, r.name))
            .tooltip(tooltip)
            .disabled(r.action == "Low Disk" || self.busy)
            .on_click(cx.listener(move |s, _, w, cx| s.choose(index, w, cx)));
        div()
            .id(("model", index))
            .role(Role::ListItem)
            .aria_label(format!("{} {} {}", r.name, r.quant, r.fit))
            .flex()
            .items_center()
            .gap_2()
            .h(px(36.))
            .text_xs()
            .when(position == self.selected, |v| v.bg(cx.theme().secondary))
            .child(
                div()
                    .w(px(COLUMNS[0]))
                    .min_w_0()
                    .overflow_hidden()
                    .child(r.name.split('/').next_back().unwrap_or_default().to_owned())
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{} · {:.1} GB", r.quant, r.size)),
                    ),
            )
            .child(div().w(px(COLUMNS[1])).text_color(color).child(r.fit))
            .child(div().w(px(COLUMNS[2])).child(format!(
                "{}{:.0} t/s",
                if r.measured { "" } else { "~" },
                r.speed
            )))
            .child(
                div()
                    .w(px(COLUMNS[3]))
                    .child(format!("C {:.0} · M {:.0}", r.code, r.math)),
            )
            .child(div().w(px(COLUMNS[4])).child(action))
    }
    fn choose(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else {
            return;
        };
        if row.action == "Pull" {
            self.run("Pull", Some(row), cx)
        } else if row.action == "Use"
            && let Some(chat) = self.owner.upgrade()
        {
            chat.update(cx, |s, cx| {
                s.model = row.name;
                s.set_tray(None, w, cx);
                if let Some(path) = row.local_path {
                    s.start_local_model(path, cx);
                }
            })
        }
    }
}
impl Render for ModelTray {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.filtered(cx);
        let len = rows.len();
        let mut controls = div()
            .flex()
            .items_center()
            .gap_1()
            .child(Input::new(&self.search).aria_label("Search models"));
        for label in ["All", "Downloaded", "Coding", "Math"] {
            controls = controls.child(
                button(label, label)
                    .aria_selected(self.filter == label)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.filter = label;
                        s.selected = 0;
                        cx.notify()
                    })),
            )
        }
        let mut view = div()
            .id("model-tray")
            .role(Role::Dialog)
            .aria_label("Select model")
            .key_context("Tray")
            .w(px(560.))
            .max_h(px(460.))
            .p_3()
            .gap_2()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .on_action(cx.listener(|s, _: &NextModel, _, cx| {
                s.selected = (s.selected + 1).min(s.filtered(cx).len().saturating_sub(1));
                cx.notify()
            }))
            .on_action(cx.listener(|s, _: &PreviousModel, _, cx| {
                s.selected = s.selected.saturating_sub(1);
                cx.notify()
            }))
            .on_action(cx.listener(|s, _: &ChooseModel, w, cx| {
                if let Some(row) = s.filtered(cx).get(s.selected) {
                    s.choose(*row, w, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &CloseTray, w, cx| {
                if let Some(chat) = s.owner.upgrade() {
                    chat.update(cx, |c, cx| c.set_tray(None, w, cx))
                }
            }))
            .child(controls);
        if let Some(chat) = self.owner.upgrade() {
            let t = chat.read(cx).telemetry.read(cx);
            if let Some(endpoint) = &t.endpoint {
                view = view.child(
                    div()
                        .text_color(cx.theme().success)
                        .child(format!("● {endpoint}")),
                )
            }
        }
        if self.busy && len == 0 {
            view = view.child(ModelTraySkeleton::rows())
        } else if len == 0 {
            view = view.child("No matching models. Clear the search or sync the catalog.")
        } else {
            view = view.child(
                uniform_list(
                    "ranked-models",
                    len,
                    cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| s.row(rows[i], i, cx)).collect()
                    }),
                )
                .h(px(36. * f32::from(u16::try_from(len.min(8)).unwrap_or(8))))
                .max_h(px(280.))
                .min_h_0(),
            )
        }
        let mut footer = div().flex().items_center().gap_2();
        for job in ["Sync Catalog", "Update llama.cpp", "Probe"] {
            footer = footer.child(
                button(job, job)
                    .disabled(self.busy)
                    .on_click(cx.listener(move |s, _, _, cx| s.run(job, None, cx))),
            )
        }
        if self.cancel.is_some() {
            footer = footer.child(div().flex_1()).child(
                button("cancel-pull", "Cancel Download")
                    .danger()
                    .on_click(cx.listener(|s, _, _, cx| s.cancel_download(cx))),
            )
        }
        if let Some(p) = &self.progress {
            let pct = (p.fraction() * 100.0).round();
            let done_mb = p.downloaded_bytes / (1024 * 1024);
            let total_mb = p.total_bytes / (1024 * 1024);
            let label = if p.total_bytes > 0 {
                format!(
                    "Downloading {} · {done_mb} / {total_mb} MB ({pct:.0}%)",
                    p.file
                )
            } else {
                format!("Downloading {}…", p.repo_id)
            };
            view = view.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .w_full()
                            .h_1()
                            .rounded_full()
                            .bg(cx.theme().muted)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(p.fraction()))
                                    .bg(cx.theme().primary),
                            ),
                    ),
            );
        }
        view.child(footer).when(!self.status.is_empty(), |v| {
            v.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.status.to_owned()),
            )
        })
    }
}
pub(crate) fn pill(chat: &ChatPanel, cx: &mut Context<ChatPanel>) -> impl IntoElement {
    let tray = chat.models.clone();
    let short_name = chat
        .model
        .split('/')
        .next_back()
        .unwrap_or(&chat.model)
        .to_owned();
    Popover::new("model-menu")
        .trigger(
            button("models", format!("{short_name} ▾")).icon(gpui_kit::component::IconName::Bot),
        )
        .open(chat.tray == Some(Tray::Models))
        .on_open_change(
            cx.listener(|s, open: &bool, w, cx| s.set_tray(open.then_some(Tray::Models), w, cx)),
        )
        .content(move |_, _, _| tray.clone())
}
