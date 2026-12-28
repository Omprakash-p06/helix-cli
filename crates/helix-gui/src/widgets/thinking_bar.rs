use crate::{state::stream_entity::ActiveStreamEntity, widgets::button};
use gpui_kit::{
    base::{
        Easing, IterationCount, Keyframe, Keyframes, MotionReveal, Presence, SignedDuration,
        Timing, Transition, animate_keyframes,
    },
    component::{ActiveTheme, scroll::ScrollableElement},
    *,
};
use std::time::{Duration, Instant};
#[derive(Default, Debug, Clone)]
pub enum StreamPhase {
    #[default]
    Idle,
    Prefilling {
        prompt_tokens: usize,
        started_at: Instant,
    },
    Reasoning {
        started_at: Instant,
        token_count: usize,
        raw_think: SharedString,
        expanded: bool,
    },
    Generating {
        started_at: Instant,
        token_count: usize,
        tok_per_sec: f32,
    },
}
pub fn pulse(id: &'static str, ms: u64, delay: u64, min: f32, w: &mut Window, cx: &mut App) -> f32 {
    let Ok(track) = Keyframes::try_new([
        Keyframe::new(0., min),
        Keyframe::new(0.5, 1.),
        Keyframe::new(1., min),
    ]) else {
        return 1.;
    };
    animate_keyframes(
        id,
        &track,
        Timing::new(Duration::from_millis(ms))
            .ease(Easing::EaseInOut)
            .delay(SignedDuration::positive(Duration::from_millis(delay)))
            .iterations(IterationCount::Infinite),
        w,
        cx,
    )
    .value
}
pub fn bar(s: &ActiveStreamEntity, w: &mut Window, cx: &mut Context<ActiveStreamEntity>) -> Div {
    let mut row = div()
        .flex()
        .flex_col()
        .text_color(cx.theme().muted_foreground)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.5));
    if let StreamPhase::Prefilling {
        started_at,
        prompt_tokens,
    } = s.phase
    {
        let mut bars = div().flex().items_center().h(px(26.)).gap_1();
        for (id, delay) in [("wave-a", 0), ("wave-b", 150), ("wave-c", 300)] {
            let height = pulse(id, 900, delay, 0.2, w, cx);
            bars = bars.child(
                div()
                    .w_1()
                    .rounded_sm()
                    .h(relative(height))
                    .bg(cx.theme().primary),
            )
        }
        return row.child(bars.child(format!(
            "Prefilling {prompt_tokens} tok · {:.1}s",
            started_at.elapsed().as_secs_f32()
        )));
    }
    if s.thought.is_empty() {
        return row;
    }
    let label = if matches!(s.phase, StreamPhase::Reasoning { .. }) {
        "Thinking"
    } else {
        "Thought"
    };
    let duration = s.thought_time.unwrap_or_else(|| s.started.elapsed());
    let count = helix_core::tokens::count_tokens(&s.thought);
    let sample = Presence::new("thought-reveal", s.expanded)
        .transition(Transition::new(Duration::from_millis(180)).ease(|t| 1. - (1. - t).powi(3)))
        .sample(w, cx);
    row = row.child(
        button(
            "reason",
            format!(
                "{} {label} for {:.1}s ({count} tokens)",
                if s.expanded { "▾" } else { "▸" },
                duration.as_secs_f32()
            ),
        )
        .h(px(24.))
        .on_click(cx.listener(|s, _, _, cx| {
            s.expanded = !s.expanded;
            cx.notify()
        })),
    );
    if sample.should_render() {
        let text = div()
            .id("thought-text")
            .max_h(px(140.))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&s.thought_scroll)
            .vertical_scrollbar(&s.thought_scroll)
            .child(s.thought.clone());
        row = row.child(MotionReveal::new(
            "thought-body",
            sample.progress,
            text.into_any_element(),
        ))
    }
    row
}
