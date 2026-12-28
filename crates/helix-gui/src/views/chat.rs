use super::*;
pub fn view(s: &App, p: Pal) -> El {
    let session = &s.session;
    let thread = session.current();
    let mut feed = col()
        .key("feed")
        .grow(1.)
        .shrink()
        .w_full()
        .items_center()
        .scroll(ScrollSpec {
            stick_bottom: !session.detached,
        })
        .on_scroll_tail_gap_if(8., |s: &mut App, far| {
            if s.session.detached == far {
                return false;
            }
            s.session.detached = far;
            true
        });
    if thread.turns.is_empty() {
        feed = feed.child(
            col()
                .w_full()
                .grow(1.)
                .center()
                .gap(10.)
                .child(
                    s.branding
                        .as_ref()
                        .map_or_else(|| el().size(48., 48.), |brand| brand.welcome()),
                )
                .child(
                    text("New thread")
                        .font(rune::TextStyle::new(22., 600.))
                        .color(p.text),
                )
                .child(label(
                    format!("{}   /   {}", s.repo.name, s.repo.branch),
                    p.secondary,
                )),
        )
    } else {
        feed = feed.child(
            col()
                .w_full()
                .max_w(740.)
                .px(22.)
                .py(20.)
                .gap(22.)
                .growth(rune::GrowthSpec::default())
                .key("messages")
                .virtualize(100.)
                .children(
                    thread
                        .turns
                        .iter()
                        .enumerate()
                        .map(|(i, t)| turn::view(s, p, i, t)),
                ),
        )
    }
    let mut content = col()
        .key("chat")
        .grow(1.)
        .shrink()
        .h_full()
        .items_center()
        .child(feed);
    if session.detached {
        content = content.child(
            el().key("jump")
                .role("button")
                .label("Jump to live")
                .fill(p.card)
                .radius(14.)
                .px(12.)
                .h(26.)
                .center()
                .child(label("↓  Jump to live", p.text))
                .on_press(|s: &mut App, tx: &mut Tx| {
                    s.session.detached = false;
                    tx.scroll_to_instant("feed", 0., 1_000_000.)
                }),
        )
    }
    if !session.error.is_empty() {
        content = content.child(
            label(session.error.to_owned(), p.red)
                .w_full()
                .max_w(740.)
                .px(20.)
                .wrap(),
        )
    }
    content.child(composer::view(s, p))
}
