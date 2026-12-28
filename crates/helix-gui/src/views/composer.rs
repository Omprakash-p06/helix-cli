use super::*;
pub fn readable(name: &str) -> String {
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .trim_end_matches(".gguf")
        .trim_end_matches("-GGUF");
    if base == "local" || base.is_empty() {
        return "Select model".into();
    }
    let mut parts = Vec::new();
    for word in base.split('-') {
        let lower = word.to_lowercase();
        if lower == "instruct" || lower == "it" {
            continue;
        }
        if lower == "gemma" {
            parts.push("Gemma".into());
        } else if lower == "qwen4" {
            parts.push("Qwen 4".into());
        } else if lower == "qwen3.6" {
            parts.push("Qwen 3.6".into());
        } else if lower == "qwen3.5" {
            parts.push("Qwen 3.5".into());
        } else if lower.starts_with('q') && lower.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
        {
            parts.push(format!("· {}", word.to_uppercase()));
        } else if lower == "coder" {
            parts.push("Coder".into());
        } else {
            parts.push(word.to_owned());
        }
    }
    parts.join(" ")
}
pub fn view(s: &App, p: Pal) -> El {
    let ready = !s.filters.draft.text.trim().is_empty();
    let busy = s.session.cancel.is_some();
    let field = text_input(&s.filters.draft, BODY)
        .key("composer")
        .label("Message")
        .w_full()
        .h(42.)
        .color(p.text)
        .placeholder("Ask anything. @ files, $ skills, / commands", p.muted)
        .on_focus_change(|s: &mut App, focused, _| s.filters.composer_focused = focused)
        .on_edit(|s: &mut App| &mut s.filters.draft)
        .on_submit(|s: &mut App, tx| s.submit(tx));
    let tools = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(
            button("attach", "Attach a workspace file", "+", p).on_press(|s: &mut App| {
                s.panes.hide_right = false;
                s.inspector.files = true;
                s.inspector.collapsed = false;
                s.inspector.selected.clear()
            }),
        )
        .child(spacer())
        .child(
            row()
                .key("model")
                .role("button")
                .label("Choose model")
                .h(26.)
                .center_y()
                .radius(5.)
                .hover(p.hover)
                .px(6.)
                .gap(6.)
                .shrink()
                .child(status(s, p))
                .child(
                    label(
                        match &*s.status {
                            RuntimeStatus::Starting(n) => format!("Starting {}", readable(n)),
                            RuntimeStatus::Ready(_) if *s.model == "local" => {
                                "Local runtime".into()
                            }
                            _ => readable(&s.model),
                        },
                        p.secondary,
                    )
                    .shrink()
                    .truncate_fade(),
                )
                .child(icon("⌄", p.muted))
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.command(Action::Models, tx);
                }),
        )
        .child(
            row()
                .gap(4.)
                .key("web")
                .role("button")
                .label("Web research")
                .center()
                .h(26.)
                .child(icon("◎", p.secondary))
                .child(label(format!("{:?}", *s.web), p.secondary))
                .on_press(|s: &mut App| s.web.cycle()),
        )
        .child(
            el().key("send")
                .role("button")
                .label(if busy { "Stop" } else { "Send" })
                .size(26., 26.)
                .radius(13.)
                .center()
                .fill(if ready || busy { p.text } else { p.border })
                .child(if busy {
                    el().size(9., 9.).radius(1.).fill(p.base)
                } else {
                    icon("↑", if ready { p.base } else { p.secondary })
                })
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    if busy {
                        s.command(Action::Abort, tx);
                    } else {
                        s.submit(tx)
                    }
                }),
        );
    col().w_full().max_w(740.).padding(16.).child(
        col()
            .key("compose-box")
            .w_full()
            .gap(8.)
            .px(13.)
            .py(10.)
            .radius(14.)
            .fill(p.surface)
            .border(
                1.,
                if s.filters.composer_focused {
                    p.focus
                } else {
                    p.border
                },
            )
            .child(field)
            .child(tools),
    )
}
