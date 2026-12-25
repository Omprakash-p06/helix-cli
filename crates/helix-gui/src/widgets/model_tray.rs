mod jobs;
mod rows;
use crate::{
    actions::*,
    panels::chat::{ChatPanel, Tray},
    widgets::{
        button,
        skeleton::{COLUMNS, MODEL_ROW, ModelTraySkeleton},
    },
};
use gpui_kit::{
    base::Disableable,
    component::{
        ActiveTheme,
        button::ButtonVariants,
        input::{Input, InputEvent, InputState},
        popover::Popover,
        scroll::ScrollableElement,
    },
    prelude::FluentBuilder,
    *,
};
pub use helix_core::model_hub::inventory::{Cache, ModelRow, match_local_gguf};
use helix_core::{
    model_hub::{
        DownloadProgress, DownloadRequest, ModelCatalog, download_model, inventory::load,
        ranker::DISK_SAFETY_BUFFER_GB,
    },
    runtime::{install_llama_server, update_llama_server, verify_tool_calling},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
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
    endpoints: Vec<String>,
    scroll: UniformListScrollHandle,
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
            endpoints: vec![],
            scroll: UniformListScrollHandle::new(),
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
        for endpoint in &self.endpoints {
            view = view.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().success)
                    .child(format!("\u{25cf} {endpoint}")),
            );
        }
        if self.busy && len == 0 {
            view = view.child(ModelTraySkeleton::rows())
        } else if len == 0 {
            view = view.child("No matching models. Clear the search or sync the catalog.")
        } else {
            view = view.child(
                div()
                    .id("catalog-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .h(px(MODEL_ROW * 8.))
                    .child(
                        uniform_list(
                            "ranked-models",
                            len,
                            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                                range.map(|i| s.row(rows[i], i, cx)).collect()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .flex_1()
                        .min_h_0(),
                    )
                    .vertical_scrollbar(&self.scroll.0.borrow().base_handle),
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
