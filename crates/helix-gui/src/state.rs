use crate::bridge::{Request, research::ResearchBanner};
use helix_core::{
    context::workspace::ChangedFile,
    model_hub::{governor::HardwareGovernor, inventory::ModelRow},
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Instant};
#[derive(Debug, Default, PartialEq, Clone, Serialize, Deserialize)]
pub struct Panes {
    pub draft: String,
    pub hide_left: bool,
    pub hide_right: bool,
    pub wrap: bool,
}
#[derive(Debug, Default, Clone)]
pub struct WorkspaceRepo {
    pub name: String,
    pub root: PathBuf,
    pub branch: String,
    pub files: Vec<String>,
    pub changes: Vec<ChangedFile>,
    pub added: usize,
    pub removed: usize,
}
#[derive(Debug, Clone, Default)]
pub struct TurnRecord {
    pub role: String,
    pub text: String,
    pub thought: String,
    pub expanded: bool,
    pub research: ResearchBanner,
    pub cards: Vec<Card>,
}
#[derive(Debug, Clone)]
pub struct Card {
    pub name: String,
    pub target: String,
    pub snapshot_id: Option<String>,
    pub state: &'static str,
    pub output: String,
}
#[derive(Debug, Default)]
pub struct Thread {
    pub turns: Vec<TurnRecord>,
    pub settled: bool,
    pub updated: Option<Instant>,
}
impl Thread {
    pub fn title(&self) -> String {
        self.turns
            .first()
            .map(|t| {
                t.text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(72)
                    .collect()
            })
            .unwrap_or_else(|| "New thread".into())
    }
}
#[derive(Debug, Default)]
pub struct Session {
    pub threads: Vec<Thread>,
    pub index: usize,
    pub detached: bool,
    pub pending: Option<Request>,
    pub cancel: Option<tokio_util::sync::CancellationToken>,
    pub started: Option<Instant>,
    pub error: String,
}
impl Session {
    pub fn current(&self) -> &Thread {
        &self.threads[self.index]
    }
    pub fn active(&mut self) -> Option<&mut TurnRecord> {
        self.threads.get_mut(self.index)?.turns.last_mut()
    }
    pub fn decide(&mut self, d: helix_core::types::PermissionResponse) {
        if let Some(req) = self.pending.take() {
            let allow = d == helix_core::types::PermissionResponse::Allow;
            let sent = req.response.send(d).is_ok();
            if let Some(card) = self.active().and_then(|t| t.cards.last_mut()) {
                card.state = if sent && allow { "Running" } else { "Denied" }
            }
        }
    }
}
#[derive(Debug, Default)]
pub struct Models {
    pub rows: Vec<ModelRow>,
    pub endpoints: Vec<String>,
    pub hardware: Option<HardwareGovernor>,
    pub busy: Option<String>,
    pub error: String,
}
#[derive(Default, PartialEq, Debug, Clone)]
pub enum RuntimeStatus {
    #[default]
    Offline,
    Starting(String),
    Ready(f32),
}
#[derive(Debug, Default)]
pub struct Inspector {
    pub collapsed: bool,
    pub files: bool,
    pub selected: String,
    pub content: String,
    pub error: String,
    pub expanded: bool,
}
#[derive(Debug, Default)]
pub struct Filters {
    pub draft: rune::TextEdit,
    pub threads: rune::TextEdit,
    pub models: rune::TextEdit,
    pub commands: rune::TextEdit,
    pub composer_focused: bool,
    pub folded: bool,
    pub changed_only: bool,
}
#[derive(Debug, Default)]
pub struct Parser {
    pending: String,
    mode: Mode,
}
#[derive(Debug, Default, Clone, Copy)]
enum Mode {
    #[default]
    Opening,
    Thought,
    Answer,
}
impl Parser {
    pub fn push(&mut self, delta: &str, turn: &mut TurnRecord) {
        self.pending.push_str(delta);
        loop {
            match self.mode {
                Mode::Opening => {
                    let trimmed = self.pending.trim_start();
                    if let Some(rest) = trimmed.strip_prefix("<think>") {
                        self.pending = rest.into();
                        self.mode = Mode::Thought;
                        turn.expanded = true
                    } else if "<think>".starts_with(trimmed) {
                        return;
                    } else {
                        self.mode = Mode::Answer
                    }
                }
                Mode::Thought => {
                    if let Some((t, rest)) = self.pending.split_once("</think>") {
                        turn.thought.push_str(t);
                        self.pending = rest.into();
                        self.mode = Mode::Answer
                    } else {
                        let tag = "</think>";
                        let keep = (1..tag.len())
                            .rev()
                            .find(|&i| self.pending.ends_with(&tag[..i]))
                            .unwrap_or(0);
                        turn.thought
                            .extend(self.pending.drain(..self.pending.len() - keep));
                        return;
                    }
                }
                Mode::Answer => {
                    if turn.text.is_empty() && !self.pending.trim().is_empty() {
                        turn.expanded = false
                    }
                    if !turn.text.is_empty() || !self.pending.trim().is_empty() {
                        turn.text.push_str(&self.pending);
                        self.pending.clear()
                    }
                    return;
                }
            }
        }
    }
    pub fn finish(&mut self, t: &mut TurnRecord) {
        if matches!(self.mode, Mode::Thought) {
            t.thought.push_str(&self.pending)
        } else {
            t.text.push_str(&self.pending)
        }
        *self = Self::default()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_tags() {
        let mut t = TurnRecord::default();
        let mut p = Parser::default();
        for d in ["<thi", "nk>ok</th", "ink>"] {
            p.push(d, &mut t)
        }
        assert!(t.expanded);
        p.push("Hi", &mut t);
        assert_eq!(t.thought, "ok");
        assert_eq!(t.text, "Hi");
        assert!(!t.expanded);
    }
}
