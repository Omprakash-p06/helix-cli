use crate::{
    panels::inspector::{Document, InspectorPanel},
    widgets::{button, research_banner::ResearchBanner},
};
use gpui_kit::{
    component::{ActiveTheme, IconName, Sizable, text::TextView},
    prelude::FluentBuilder,
    *,
};
use std::{path::PathBuf, time::Instant};

/// One conversation thread, owned by the repository it was started in.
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

    pub fn age_label(&self) -> String {
        match self.updated_at.elapsed().as_secs() {
            0..60 => "now".into(),
            s @ 60..3600 => format!("{}m", s / 60),
            s @ 3600..86_400 => format!("{}h", s / 3600),
            s => format!("{}d", s / 86_400),
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct TurnRecord {
    pub role: String,
    pub text: String,
}

#[derive(Default, Debug)]
pub struct TranscriptStore {
    pub turns: Vec<TurnRecord>,
    pub replies: Vec<Option<Entity<super::stream_entity::ActiveStreamEntity>>>,
}

impl TranscriptStore {
    pub fn commit(&mut self, stream: Entity<super::stream_entity::ActiveStreamEntity>, cx: &App) {
        let reply = stream.read(cx);
        if !reply.answer.is_empty() || !reply.thought.is_empty() {
            self.append("assistant", reply.answer.clone(), Some(stream))
        }
    }

    pub fn title(&self) -> String {
        self.turns
            .iter()
            .find(|t| t.role == "user")
            .map(|t| {
                let first = t.text.lines().next().unwrap_or(&t.text).trim();
                let mut chars = first.chars();
                let short: String = chars.by_ref().take(36).collect();
                if chars.next().is_some() {
                    format!("{short}…")
                } else {
                    short
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "New thread".to_string())
    }

    pub fn row(&self, i: usize, cx: &App) -> Div {
        let t = cx.theme();
        let record = &self.turns[i];
        let container = div().w_full().flex().flex_col();
        if record.role == "user" {
            return container.items_end().child(
                div()
                    .max_w(relative(0.84))
                    .rounded_xl()
                    .bg(t.popover)
                    .border_1()
                    .border_color(t.border)
                    .px_3p5()
                    .py_2()
                    .text_color(t.foreground)
                    .child(record.text.clone()),
            );
        }
        match &self.replies[i] {
            Some(reply) => container.child(reply.clone()),
            None => container.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_color(t.foreground)
                    .child(record.text.clone()),
            ),
        }
    }

    pub fn append(
        &mut self,
        role: &str,
        text: String,
        reply: Option<Entity<super::stream_entity::ActiveStreamEntity>>,
    ) {
        self.turns.push(TurnRecord {
            role: role.into(),
            text,
        });
        self.replies.push(reply);
    }
}

pub fn markdown(
    id: &'static str,
    text: String,
    inspector: &Entity<InspectorPanel>,
    research: &ResearchBanner,
) -> impl IntoElement {
    let inspector = inspector.downgrade();
    let text = research.linkify(text);
    div().w_full().min_w_0().child(
        TextView::markdown(id, text)
            .on_link_click(|url, _, _, cx| {
                if url.starts_with("https://") || url.starts_with("http://") {
                    cx.open_url(url)
                }
            })
            .code_block_actions(move |block, _, cx| {
                let code = block.code();
                let copy = code.clone();
                let inspector = inspector.clone();
                let lang = block.lang().unwrap_or_else(|| "text".into());
                let show_lang = !lang.is_empty() && lang != "text";
                div()
                    .flex()
                    .gap_1()
                    .items_center()
                    .px_1()
                    .rounded_md()
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .when(show_lang, |d| d.child(div().px_1().child(lang.clone())))
                    .child(
                        button("copy", "Copy")
                            .xsmall()
                            .icon(IconName::Copy)
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()))
                            }),
                    )
                    .child(
                        button("open-code", "Inspect")
                            .xsmall()
                            .on_click(move |_, w, cx| {
                                if let Some(view) = inspector.upgrade() {
                                    view.update(cx, |s, cx| {
                                        s.show(
                                            Document {
                                                name: format!(
                                                    "Snippet.{}",
                                                    if lang == "rust" { "rs" } else { &lang }
                                                ),
                                                text: code.to_string(),
                                                patch: String::new(),
                                            },
                                            w,
                                            cx,
                                        )
                                    });
                                    w.dispatch_action(
                                        Box::new(crate::actions::RevealInspector),
                                        cx,
                                    );
                                }
                            }),
                    )
            }),
    )
}
