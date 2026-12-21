use crate::{
    panels::inspector::InspectorPanel,
    state::transcript_store::markdown,
    widgets::{
        research_banner::ResearchBanner,
        thinking_bar::{self, StreamPhase},
    },
};
use gpui_kit::{component::ActiveTheme, *};
use std::time::{Duration, Instant};
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Delta {
    Answer,
    Thought,
}
#[derive(Debug)]
pub struct ActiveStreamEntity {
    pub phase: StreamPhase,
    pub answer: String,
    pub thought: String,
    pub expanded: bool,
    pub started: Instant,
    pub thought_time: Option<Duration>,
    pub thought_scroll: ScrollHandle,
    pub research: ResearchBanner,
    pub inspector: Entity<InspectorPanel>,
    pending: String,
    inside: Delta,
    last: Instant,
    blink: Option<Task<()>>,
    pub scroll: ScrollHandle,
    pub pinned: bool,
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
            thought_scroll: ScrollHandle::new(),
            research: Default::default(),
            inspector: inspector.clone(),
            pending: String::new(),
            inside: Delta::Answer,
            last: Instant::now(),
            blink: None,
            scroll: ScrollHandle::new(),
            pinned: true,
        }
    }
    pub fn begin(&mut self, prompt: &str) {
        self.started = Instant::now();
        self.phase = StreamPhase::Prefilling {
            prompt_tokens: helix_core::tokens::count_tokens(prompt),
            started_at: self.started,
        };
    }
    pub fn push(&mut self, text: &str, kind: Delta) {
        if kind == Delta::Thought {
            self.append(text, kind);
            return;
        }
        self.pending.push_str(text);
        loop {
            let tag = if self.inside == Delta::Thought {
                "</think>"
            } else {
                "<think>"
            };
            if let Some(i) = self.pending.find(tag) {
                let part = self.pending.drain(..i + tag.len()).collect::<String>();
                self.append(&part[..i], self.inside);
                self.inside = if self.inside == Delta::Thought {
                    Delta::Answer
                } else {
                    Delta::Thought
                };
            } else {
                let keep = (1..tag.len())
                    .rev()
                    .find(|&n| self.pending.ends_with(&tag[..n]))
                    .unwrap_or(0);
                let part = self
                    .pending
                    .drain(..self.pending.len() - keep)
                    .collect::<String>();
                self.append(&part, self.inside);
                break;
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
            self.phase = StreamPhase::Reasoning {
                started_at: self.started,
                token_count: helix_core::tokens::count_tokens(&self.thought),
                raw_think: self.thought.clone().into(),
                expanded: self.expanded,
            };
        } else {
            if self.answer.is_empty() {
                if !self.thought.is_empty() {
                    self.thought_time = Some(self.started.elapsed());
                    self.expanded = false
                }
                self.started = self.last
            }
            self.answer.push_str(part);
            let token_count = helix_core::tokens::count_tokens(&self.answer);
            let tok_per_sec = f32::from(u16::try_from(token_count).unwrap_or(u16::MAX))
                / self.started.elapsed().as_secs_f32().max(0.1);
            self.phase = StreamPhase::Generating {
                started_at: self.started,
                token_count,
                tok_per_sec,
            };
        }
        if self.pinned {
            self.scroll.scroll_to_bottom()
        }
    }
    pub fn finish(&mut self) {
        let rest = std::mem::take(&mut self.pending);
        self.append(&rest, self.inside);
        self.phase = StreamPhase::Idle;
        self.blink = None;
        self.expanded = false;
    }
}
impl Render for ActiveStreamEntity {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut view = div().flex().flex_col().min_w_0().gap_2().pl_3();
        if matches!(self.phase, StreamPhase::Idle)
            && self.answer.is_empty()
            && self.thought.is_empty()
        {
            return view;
        }
        if matches!(
            self.phase,
            StreamPhase::Reasoning { .. } | StreamPhase::Prefilling { .. }
        ) {
            let opacity = thinking_bar::pulse("shimmer", 1200, 0, 0.35, w, cx);
            view = view
                .border_l_2()
                .border_color(cx.theme().primary.opacity(opacity))
        }
        view = view
            .child(self.research.render(w, cx))
            .child(thinking_bar::bar(self, w, cx));
        let mut text = self.answer.clone();
        if matches!(self.phase, StreamPhase::Generating { .. }) {
            let elapsed = self.last.elapsed().as_millis();
            if elapsed < 250 || ((elapsed - 250) / 530).is_multiple_of(2) || cx.reduce_motion() {
                text.push('▊')
            }
            if !cx.reduce_motion() && self.blink.is_none() {
                self.blink = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(530))
                            .await;
                        if this
                            .update(cx, |s, cx| {
                                if s.last.elapsed() > Duration::from_millis(250) {
                                    cx.notify()
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }))
            }
        }
        view.child(markdown("live", text, &self.inspector, &self.research))
    }
}
