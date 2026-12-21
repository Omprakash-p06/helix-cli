use crate::{
    panels::inspector::{Document, InspectorPanel},
    widgets::{button, research_banner::ResearchBanner},
};
use gpui_kit::{
    component::{ActiveTheme, text::TextView},
    *,
};
use std::rc::Rc;
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct TurnRecord {
    pub role: String,
    pub text: String,
}
#[derive(Default, Debug)]
pub struct TranscriptStore {
    pub turns: Vec<TurnRecord>,
    pub sizes: Rc<Vec<Size<Pixels>>>,
    pub replies: Vec<Option<Entity<super::stream_entity::ActiveStreamEntity>>>,
}
impl TranscriptStore {
    pub fn commit(&mut self, stream: Entity<super::stream_entity::ActiveStreamEntity>, cx: &App) {
        let reply = stream.read(cx);
        if !reply.answer.is_empty() || !reply.thought.is_empty() {
            self.append("assistant", reply.answer.clone(), Some(stream))
        }
    }
    pub fn row(&self, i: usize, cx: &App) -> Div {
        let record = &self.turns[i];
        let row = div()
            .flex()
            .flex_col()
            .gap_2()
            .py_2()
            .max_w(rems(39.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().primary)
                    .child(if record.role == "user" {
                        "You"
                    } else {
                        "Helix"
                    }),
            );
        match &self.replies[i] {
            Some(reply) => row.child(reply.clone()),
            None => row.child(record.text.clone()),
        }
    }
    pub fn append(
        &mut self,
        role: &str,
        text: String,
        reply: Option<Entity<super::stream_entity::ActiveStreamEntity>>,
    ) {
        let lines = text
            .lines()
            .map(|s| s.chars().count().div_ceil(56).max(1))
            .sum::<usize>();
        let height = px(64. + f32::from(u16::try_from(lines).unwrap_or(u16::MAX)) * 22.);
        Rc::make_mut(&mut self.sizes).push(size(px(0.), height));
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
            div()
                .flex()
                .gap_2()
                .h(px(26.))
                .items_center()
                .text_color(cx.theme().muted_foreground)
                .child(lang.clone())
                .child(button("copy", "Copy").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()))
                }))
                .child(
                    button("open-code", "Open in Inspector").on_click(move |_, w, cx| {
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
                        }
                    }),
                )
        })
}
