use super::RuntimeUiEvent;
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
