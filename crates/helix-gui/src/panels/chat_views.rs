use crate::{
    panels::chat::{ChatPanel, Tray},
    state::transcript_store::TranscriptStore,
};
use gpui_kit::{
    component::{ActiveTheme, IconName, Sizable, button::Button},
    prelude::FluentBuilder,
    *,
};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug)]
pub struct ThreadSession {
    pub workspace_root: PathBuf,
    pub history: TranscriptStore,
    pub updated_at: Instant,
}

impl ThreadSession {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            workspace_root,
            history: TranscriptStore::default(),
            updated_at: Instant::now(),
        }
    }

    pub fn relative_age(&self) -> String {
        let secs = self.updated_at.elapsed().as_secs();
        if secs < 60 {
            "now".to_string()
        } else if secs < 3600 {
            format!("{}m", secs / 60)
        } else if secs < 86_400 {
            format!("{}h", secs / 3600)
        } else {
            format!("{}d", secs / 86_400)
        }
    }
}

pub(crate) fn empty_state(chat: &ChatPanel, cx: &mut Context<ChatPanel>) -> Div {
    let t = cx.theme();
    let online = chat.telemetry.read(cx).endpoint.is_some();
    let short_model = chat
        .model
        .split('/')
        .next_back()
        .unwrap_or(&chat.model)
        .to_owned();
    let branch = if chat.repo.branch.is_empty() {
        "Local workspace"
    } else {
        chat.repo.branch.as_str()
    };
    let suggestions = [
        (
            "suggest-arch",
            "Explain this repository structure",
            "List the top-level files and explain how this repository is organized.",
        ),
        (
            "suggest-code",
            "Write a Rust helper with tests",
            "Write a clean, idiomatic Rust binary search function with unit tests.",
        ),
        (
            "suggest-review",
            "Inspect Cargo.toml dependencies",
            "Read Cargo.toml and summarize the workspace crates and key dependencies.",
        ),
    ];
    let mut chips = div().flex().flex_wrap().justify_center().gap_2();
    for (id, label, prompt) in suggestions {
        chips = chips.child(
            Button::new(id)
                .outline()
                .small()
                .label(label)
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.send_prompt_text(prompt.to_owned(), w, cx);
                })),
        );
    }
    div()
        .flex_1()
        .w_full()
        .max_w(rems(42.))
        .mx_auto()
        .px_6()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(t.popover)
                .border_1()
                .border_color(t.border)
                .text_xs()
                .text_color(t.muted_foreground)
                .child(div().size_2().rounded_full().bg(if online {
                    t.success
                } else {
                    t.muted_foreground
                }))
                .child(format!(
                    "{short_model} · {}",
                    if online {
                        "Local runtime ready"
                    } else {
                        "Select local model"
                    }
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.foreground)
                        .child(chat.repo.name.to_owned()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(t.muted_foreground)
                        .child(format!("{branch} · Private local inference")),
                ),
        )
        .child(chips)
        .when(!online, |d| {
            d.child(
                Button::new("empty-open-models")
                    .small()
                    .outline()
                    .icon(IconName::Bot)
                    .label("Choose or Download Local Model")
                    .on_click(cx.listener(|s, _, w, cx| s.toggle(Tray::Models, w, cx))),
            )
        })
}
