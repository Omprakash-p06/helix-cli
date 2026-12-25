use crate::{
    panels::inspector::InspectorPanel,
    state::transcript_store::markdown,
    widgets::{
        button,
        research_banner::ResearchBanner,
        thinking_bar::{self, StreamPhase},
    },
};
use gpui_kit::{
    component::{ActiveTheme, IconName, Sizable, text::TextViewState},
    prelude::FluentBuilder,
    *,
};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Delta {
    Answer,
    Thought,
}

const THINK_OPEN: &str = "<think>";
const THINK_CLOSE: &str = "</think>";

fn partial_suffix_len(pending: &str, tag: &str) -> usize {
    (1..tag.len())
        .rev()
        .find(|&n| pending.ends_with(&tag[..n]))
        .unwrap_or(0)
}

#[derive(Debug)]
pub struct ActiveStreamEntity {
    pub phase: StreamPhase,
    pub answer: String,
    pub thought: String,
    pub expanded: bool,
    pub started: Instant,
    pub thought_time: Option<Duration>,
    pub answer_time: Option<Duration>,
    pub final_tok_per_sec: Option<f32>,
    pub model_label: String,
    pub thought_scroll: ScrollHandle,
    pub cards: Vec<Entity<crate::widgets::tool_card::ToolCard>>,
    pub research: ResearchBanner,
    pub inspector: Entity<InspectorPanel>,
    pending: String,
    inside: Delta,
    opening: bool,
    last: Instant,
    pub thought_tokens: usize,
    markdown: Option<Entity<TextViewState>>,
    rendered: usize,
    finalized: bool,
}

impl ActiveStreamEntity {
    pub fn new(inspector: &Entity<InspectorPanel>) -> Self {
        Self {
            phase: StreamPhase::Idle,
            answer: String::new(),
            thought: String::new(),
            expanded: false,
            started: Instant::now(),
            thought_time: None,
            answer_time: None,
            final_tok_per_sec: None,
            model_label: String::new(),
            thought_scroll: ScrollHandle::new(),
            research: Default::default(),
            cards: Vec::new(),
            inspector: inspector.clone(),
            pending: String::new(),
            inside: Delta::Answer,
            opening: true,
            last: Instant::now(),
            thought_tokens: 0,
            markdown: None,
            rendered: 0,
            finalized: false,
        }
    }

    pub fn begin(&mut self, prompt: &str) {
        self.pending.clear();
        self.thought.clear();
        self.answer.clear();
        self.markdown = None;
        self.rendered = 0;
        self.finalized = false;
        self.thought_tokens = 0;
        self.expanded = false;
        self.inside = Delta::Answer;
        self.opening = true;
        self.started = Instant::now();
        self.thought_time = None;
        self.answer_time = None;
        self.final_tok_per_sec = None;
        self.phase = StreamPhase::Prefilling {
            prompt_tokens: helix_core::tokens::count_tokens(prompt),
            started_at: self.started,
        };
    }

    pub fn push(&mut self, text: &str, kind: Delta) {
        if kind == Delta::Thought {
            if !self.pending.is_empty() {
                let rest = std::mem::take(&mut self.pending);
                let target = if self.opening {
                    Delta::Answer
                } else {
                    self.inside
                };
                self.append(&rest, target);
            }
            self.opening = false;
            self.append(text, Delta::Thought);
            return;
        }
        self.pending.push_str(text);
        loop {
            match self.inside {
                Delta::Thought => {
                    if let Some(i) = self.pending.find(THINK_CLOSE) {
                        let part = self.pending[..i].to_string();
                        self.pending.drain(..i + THINK_CLOSE.len());
                        self.append(&part, Delta::Thought);
                        self.inside = Delta::Answer;
                        self.opening = false;
                    } else {
                        let keep = partial_suffix_len(&self.pending, THINK_CLOSE);
                        let flush_len = self.pending.len() - keep;
                        let part = self.pending.drain(..flush_len).collect::<String>();
                        self.append(&part, Delta::Thought);
                        break;
                    }
                }
                Delta::Answer => {
                    if !self.opening {
                        let part = std::mem::take(&mut self.pending);
                        self.append(&part, Delta::Answer);
                        break;
                    }
                    let trimmed = self.pending.trim_start();
                    if trimmed.is_empty() {
                        break;
                    }
                    let leading = self.pending.len() - trimmed.len();
                    if trimmed.starts_with(THINK_OPEN) {
                        self.pending.drain(..leading + THINK_OPEN.len());
                        self.inside = Delta::Thought;
                        self.opening = false;
                    } else if THINK_OPEN.starts_with(trimmed) {
                        break;
                    } else {
                        self.opening = false;
                    }
                }
            }
        }
    }

    fn append(&mut self, part: &str, kind: Delta) {
        if part.is_empty() {
            return;
        }
        self.last = Instant::now();
        if kind == Delta::Thought {
            if self.thought.is_empty() {
                self.started = self.last;
                self.expanded = true
            }
            self.thought.push_str(part);
            self.thought_scroll.scroll_to_bottom();
            self.thought_tokens += helix_core::tokens::count_tokens(part);
            self.phase = StreamPhase::Reasoning;
        } else {
            if self.answer.is_empty() {
                if !self.thought.is_empty() {
                    self.thought_time = Some(self.started.elapsed());
                    self.thought_tokens = helix_core::tokens::count_tokens(&self.thought);
                    self.expanded = false
                }
                self.started = self.last
            }
            self.answer.push_str(part);
            self.phase = StreamPhase::Generating;
        }
    }

    pub fn finish(&mut self) {
        self.opening = false;
        let rest = std::mem::take(&mut self.pending);
        self.append(&rest, self.inside);
        if !self.answer.is_empty() {
            let elapsed = self.started.elapsed();
            let tokens = helix_core::tokens::count_tokens(&self.answer);
            self.answer_time = Some(elapsed);
            if tokens > 0 {
                self.final_tok_per_sec = Some(
                    f32::from(u16::try_from(tokens).unwrap_or(u16::MAX))
                        / elapsed.as_secs_f32().max(0.05),
                );
            }
        }
        self.phase = StreamPhase::Idle;

        self.expanded = false;
    }
}

impl Render for ActiveStreamEntity {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut view = div().w_full().flex().flex_col().min_w_0().gap_2();
        if matches!(self.phase, StreamPhase::Idle)
            && self.answer.is_empty()
            && self.thought.is_empty()
        {
            return view;
        }
        if matches!(
            self.phase,
            StreamPhase::Reasoning | StreamPhase::Prefilling { .. }
        ) {
            let opacity = thinking_bar::pulse("shimmer", 1200, 0, 0.35, w, cx);
            view = view
                .pl_3()
                .border_l_2()
                .border_color(cx.theme().primary.opacity(opacity))
        }
        view = view
            .child(self.research.render(w, cx))
            .children(self.cards.iter().cloned())
            .child(thinking_bar::bar(self, w, cx));
        let markdown_state = self
            .markdown
            .get_or_insert_with(|| cx.new(|cx| TextViewState::markdown("", cx)));
        if self.rendered < self.answer.len() {
            let tail = &self.answer[self.rendered..];
            markdown_state.update(cx, |text, cx| text.push_str(tail, cx));
            self.rendered = self.answer.len();
        }
        let finished = matches!(self.phase, StreamPhase::Idle) && !self.answer.is_empty();
        if finished && !self.finalized {
            let linked = self.research.linkify(self.answer.clone());
            if linked != self.answer {
                markdown_state.update(cx, |text, cx| text.set_text(&linked, cx));
            }
            self.finalized = true;
        }
        let copy_answer = if finished {
            self.answer.clone()
        } else {
            String::new()
        };
        let meta = match (self.answer_time, self.final_tok_per_sec) {
            (Some(d), Some(tps)) => {
                let model = if self.model_label.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", self.model_label)
                };
                format!("{:.1}s · {:.0} tok/s{model}", d.as_secs_f32(), tps)
            }
            _ => String::new(),
        };
        let muted = cx.theme().muted_foreground;
        let mono = cx.theme().mono_font_family.clone();
        view.child(markdown(markdown_state, &self.inspector))
            .when(matches!(self.phase, StreamPhase::Generating), |v| {
                v.child(div().text_color(cx.theme().primary).child("\u{258a}"))
            })
            .when(finished, |v| {
                v.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pt_1()
                        .text_xs()
                        .text_color(muted)
                        .child(
                            button("copy-reply", "Copy")
                                .xsmall()
                                .icon(IconName::Copy)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_answer.clone(),
                                    ));
                                }),
                        )
                        .when(!meta.is_empty(), |row| {
                            row.child(div().font_family(mono).child(meta))
                        }),
                )
            })
    }
}
