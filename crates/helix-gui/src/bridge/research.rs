use super::RuntimeUiEvent;
use helix_core::agent_core::web_research::{EvidenceStore, FreshnessClassifier, search};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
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
    pub unavailable: bool,
    pub quality: Option<String>,
}
pub(crate) async fn research(
    mode: WebMode,
    prompt: &str,
    tx: &mpsc::Sender<RuntimeUiEvent>,
) -> Result<String, String> {
    if !should_search(mode, prompt)? {
        return Ok(String::new());
    }
    let started = Instant::now();
    let mut banner = ResearchBanner {
        total: 1,
        queries: vec![prompt.into()],
        ..Default::default()
    };
    tx.send(RuntimeUiEvent::ResearchProgress(banner.clone()))
        .await
        .map_err(|e| e.to_string())?;
    match search::snippets(prompt).await {
        Ok(hits) => {
            banner.sources = hits
                .into_iter()
                .filter_map(|hit| Source::new(hit.url, hit.title, hit.snippet))
                .collect()
        }
        Err(_) => banner.unavailable = true,
    }
    banner.elapsed = Some(started.elapsed());
    let evidence: String = banner
        .sources
        .iter()
        .enumerate()
        .map(|(i, s)| {
            format!(
                "[{}] {} {}\n",
                i + 1,
                s.domain,
                serde_json::json!([s.title, s.snippet])
            )
        })
        .collect();
    tx.send(RuntimeUiEvent::ResearchProgress(banner))
        .await
        .map_err(|e| e.to_string())?;
    if evidence.is_empty() {
        return Ok(
            "No web results were available. Do not invent citations or claim live verification."
                .into(),
        );
    }
    Ok(evidence)
}

pub(super) fn has_file_reference(prompt: &str) -> bool {
    prompt
        .split_whitespace()
        .any(|part| part.starts_with('@') && part.len() > 1)
}

pub(super) fn is_casual_greeting(prompt: &str) -> bool {
    let lower = prompt.trim().to_lowercase();
    let words = lower.trim_matches(|c: char| !c.is_alphanumeric());
    matches!(
        words,
        "" | "hi"
            | "hey"
            | "yo"
            | "sup"
            | "hiya"
            | "howdy"
            | "hello"
            | "hey there"
            | "hi there"
            | "hello there"
            | "thanks"
            | "thank you"
            | "ok"
            | "okay"
            | "bye"
            | "good morning"
            | "good evening"
    )
}

fn should_search(mode: WebMode, prompt: &str) -> Result<bool, String> {
    let lower = prompt.trim().to_lowercase();
    if mode == WebMode::Off || has_file_reference(prompt) || is_casual_greeting(prompt) {
        return Ok(false);
    }
    if mode == WebMode::On
        || [
            "search the web",
            "web search",
            "search online",
            "look up ",
            "search for ",
        ]
        .iter()
        .any(|term| lower.starts_with(term))
    {
        return Ok(true);
    }
    let store = EvidenceStore::in_memory().map_err(|e| e.to_string())?;
    Ok(FreshnessClassifier::new().needs_live_search(prompt, &store))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn greetings_stay_local_even_with_web_on() {
        for prompt in [
            "Check @Dockerfile",
            "hey",
            "yo",
            "  Yo! ",
            "sup",
            "  Hey! ",
            "Hello there.",
            "thanks!",
        ] {
            assert_eq!(should_search(WebMode::On, prompt), Ok(false));
        }
        assert_eq!(
            should_search(WebMode::Off, "search online for C++"),
            Ok(false)
        );
        assert_eq!(
            should_search(WebMode::Auto, "search online for C++"),
            Ok(true)
        );
        assert_eq!(
            should_search(WebMode::On, "hey, what's new in Rust?"),
            Ok(true)
        );
    }
}
