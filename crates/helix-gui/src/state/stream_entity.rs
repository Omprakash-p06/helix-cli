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
    component::{ActiveTheme, IconName, Sizable},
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
    pub research: ResearchBanner,
    pub inspector: Entity<InspectorPanel>,
    pending: String,
    inside: Delta,
    opening: bool,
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
            answer_time: None,
            final_tok_per_sec: None,
            model_label: String::new(),
            thought_scroll: ScrollHandle::new(),
            research: Default::default(),
            inspector: inspector.clone(),
            pending: String::new(),
            inside: Delta::Answer,
            opening: true,
            last: Instant::now(),
            blink: None,
            scroll: ScrollHandle::new(),
            pinned: true,
        }
    }

    pub fn begin(&mut self, prompt: &str) {
        self.pending.clear();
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
        self.blink = None;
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
            StreamPhase::Reasoning { .. } | StreamPhase::Prefilling { .. }
        ) {
            let opacity = thinking_bar::pulse("shimmer", 1200, 0, 0.35, w, cx);
            view = view
                .pl_3()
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
        let finished = matches!(self.phase, StreamPhase::Idle) && !self.answer.is_empty();
        let copy_answer = self.answer.clone();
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
        view.child(markdown("live", text, &self.inspector, &self.research))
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
