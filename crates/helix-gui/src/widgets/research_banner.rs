use crate::{bridge::RuntimeUiEvent, widgets::button};
use gpui_kit::{
    base::{Spring, spring},
    component::{ActiveTheme, hover_card::HoverCard},
    prelude::FluentBuilder,
    *,
};
use helix_core::agent_core::web_research::{EvidenceStore, WebResearchPipeline};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, mpsc};
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum WebMode {
    #[default]
    Auto,
    On,
    Off,
}
impl WebMode {
    pub fn cycle(&mut self) {
        *self = match self {
            Self::Auto => Self::On,
            Self::On => Self::Off,
            Self::Off => Self::Auto,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Source {
    pub url: String,
    pub domain: String,
    pub title: String,
    pub snippet: String,
}
impl Source {
    pub fn new(url: String, title: String, snippet: String) -> Option<Self> {
        let parsed = url::Url::parse(&url).ok()?;
        if !matches!(parsed.scheme(), "https" | "http") {
            return None;
        }
        Some(Self {
            domain: parsed.domain()?.into(),
            url,
            title,
            snippet,
        })
    }
}
#[derive(Default, Clone, Debug)]
pub struct ResearchBanner {
    pub sources: Vec<Source>,
    pub queries: Vec<String>,
    pub total: usize,
    pub elapsed: Option<Duration>,
    pub expanded: bool,
}
impl ResearchBanner {
    pub fn linkify(&self, mut text: String) -> String {
        for (i, s) in self.sources.iter().enumerate() {
            let token = format!("[{}]", i + 1);
            text = text.replace(&token, &format!("[{token}](<{}>)", s.url))
        }
        text
    }
    pub fn render(
        &self,
        w: &mut Window,
        cx: &mut Context<crate::state::stream_entity::ActiveStreamEntity>,
    ) -> Div {
        let mut row = div().flex().flex_col().gap_1();
        if self.total == 0 {
            return row;
        }
        let n = self.sources.len();
        if let Some(elapsed) = self.elapsed {
            row = row.child(
                button(
                    "sources",
                    format!(
                        "{} Used {n} verified web sources ({:.1}s)",
                        if self.expanded { "▾" } else { "▸" },
                        elapsed.as_secs_f32()
                    ),
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.research.expanded = !s.research.expanded;
                    cx.notify()
                })),
            );
        } else {
            let progress = spring(
                "web-progress",
                f32::from(u16::try_from(n).unwrap_or_default())
                    / f32::from(u16::try_from(self.total).unwrap_or(1)),
                Spring::new(Duration::from_millis(200)),
                w,
                cx,
            );
            row = row
                .child(format!(
                    "Searching web · {n}/{} sources sanitized",
                    self.total
                ))
                .child(div().h_1().w(relative(progress)).bg(cx.theme().primary));
        }
        row.when(self.expanded || self.elapsed.is_none(), |v| {
            v.children(self.queries.iter().cloned().map(|q| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(q)
            }))
        })
        .child(div().flex().gap_1().flex_wrap().children(
            self.sources.iter().enumerate().map(|(i, s)| {
                let info = format!("{}\n{}\n{}", s.title, s.domain, s.snippet);
                let url = s.url.clone();
                HoverCard::new(SharedString::from(format!("citation-{url}")))
                    .trigger(
                        button(
                            ("cite", i),
                            if self.expanded || self.elapsed.is_none() {
                                format!("✓ [{}] {}", i + 1, s.domain)
                            } else {
                                format!("[{}]", i + 1)
                            },
                        )
                        .accessibility_label(format!("Open source {} on {}", i + 1, s.domain))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .content(move |_, _, cx| {
                        div()
                            .w_80()
                            .p_2()
                            .bg(cx.theme().popover)
                            .child(info.clone())
                    })
            }),
        ))
    }
}
pub(crate) async fn research(
    mode: WebMode,
    prompt: &str,
    tx: &mpsc::Sender<RuntimeUiEvent>,
) -> Result<String, String> {
    if mode == WebMode::Off {
        return Ok(String::new());
    }
    let pipeline = WebResearchPipeline::new();
    let store = EvidenceStore::in_memory().map_err(|e| e.to_string())?;
    if mode == WebMode::Auto && !pipeline.classifier.needs_live_search(prompt, &store) {
        return Ok(String::new());
    }
    let store = Arc::new(Mutex::new(store));
    let tasks = pipeline.planner.plan(prompt);
    let started = Instant::now();
    let mut banner = ResearchBanner {
        total: tasks.len(),
        ..Default::default()
    };
    for task in tasks {
        if !banner.queries.contains(&task.query_hint) {
            banner.queries.push(task.query_hint.clone())
        }
        tx.send(RuntimeUiEvent::ResearchProgress(banner.clone()))
            .await
            .map_err(|e| e.to_string())?;
        pipeline
            .pool
            .run(vec![task], Arc::clone(&store))
            .await
            .map_err(|e| e.to_string())?;
        banner.sources = store
            .lock()
            .await
            .sources()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter_map(|(url, title, text)| Source::new(url, title, text))
            .collect();
    }
    banner.elapsed = Some(started.elapsed());
    let evidence = banner
        .sources
        .iter()
        .enumerate()
        .map(|(i, s)| format!("[{}] {}\n{}\n", i + 1, s.domain, s.snippet))
        .collect();
    tx.send(RuntimeUiEvent::ResearchProgress(banner))
        .await
        .map_err(|e| e.to_string())?;
    Ok(evidence)
}
