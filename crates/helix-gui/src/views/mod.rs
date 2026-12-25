#![forbid(unsafe_code)]
use crate::{
    App,
    kernel::{
        commands::{Action, COMMANDS},
        overlays::Overlay,
    },
    state::*,
    theme::*,
};
use rune::{Color, Cx, El, ScrollSpec, Tx, col, el, row, text, text_input, tok::motion};
mod chat;
mod composer;
mod header;
mod inspector;
mod overlays;
mod sidebar;
mod turn;
fn label(t: impl Into<String>, color: Color) -> El {
    text(t.into()).font(SMALL).color(color)
}
fn spacer() -> El {
    el().grow(1.)
}
fn line(p: Pal) -> El {
    el().h(1.).w_full().fill(p.line)
}
fn divider(p: Pal) -> El {
    el().w(1.).h_full().fill(p.line)
}
fn button(key: &str, name: &str, glyph: &str, p: Pal) -> El {
    el().key(key.to_owned())
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .size(26., 26.)
        .center()
        .radius(6.)
        .hover(p.hover)
        .motion(motion::SNAPPY)
        .child(
            text(glyph.to_owned())
                .color(p.secondary)
                .font(rune::TextStyle::new(16., 500.)),
        )
}
fn action(key: &str, name: &str, glyph: &str, p: Pal, a: Action) -> El {
    button(key, name, glyph, p).on_press(move |s: &mut App, tx: &mut Tx| {
        s.command(a, tx);
    })
}
fn status(s: &App, p: Pal) -> El {
    let (color, name) = match &*s.status {
        RuntimeStatus::Offline => (p.muted, "Offline"),
        RuntimeStatus::Starting(_) => (p.amber, "Starting"),
        RuntimeStatus::Ready(_) => (p.green, "Ready"),
    };
    el().size(6., 6.).radius(3.).label(name).fill(color)
}
fn stats(repo: &WorkspaceRepo, p: Pal) -> El {
    row()
        .gap(5.)
        .child(text(format!("+{}", repo.added)).font(MONO).color(p.green))
        .child(text(format!("-{}", repo.removed)).font(MONO).color(p.red))
}
fn scroll(key: &str) -> El {
    col()
        .key(key.to_owned())
        .grow(1.)
        .shrink()
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
}
pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let p = palette();
    let [width, height] = cx
        .layout_with("root", |r| [r[2], r[3]])
        .unwrap_or([1280., 800.]);
    let left = !s.panes.hide_left && width >= 820. && !s.inspector.expanded;
    let right = !s.panes.hide_right && width >= 700.;
    let rw: f32 = if s.inspector.expanded {
        (width - 340.).max(380.)
    } else {
        380.
    };
    let mut body = row().w_full().grow(1.).shrink();
    if left {
        let threads = s
            .session
            .threads
            .iter()
            .map(|t| {
                (
                    t.title(),
                    t.settled,
                    t.updated.map(|v| v.elapsed().as_secs() / 60),
                )
            })
            .collect::<Vec<_>>();
        let revision = (
            threads,
            s.session.index,
            rune::Tracked::version(&s.repo),
            rune::Tracked::version(&s.status),
            rune::Tracked::version(&s.filters),
        );
        body = body
            .child(rune::memo("sidebar", revision, || sidebar::view(s, p)))
            .child(divider(p))
    }
    body = body.child(chat::view(s, p));
    if right {
        let revision = (
            rune::Tracked::version(&s.inspector),
            rune::Tracked::version(&s.repo),
            s.panes.wrap,
            rw.to_bits(),
        );
        body = body
            .child(divider(p))
            .child(rune::memo("inspector", revision, || {
                inspector::view(s, p, rw)
            }))
    }
    let mut root = col()
        .key("root")
        .on_key_preview(crate::on_key)
        .w_full()
        .h_full()
        .fill(p.base)
        .child(header::view(s, p, [left, right], rw))
        .child(line(p))
        .child(body);
    for (o, _) in &s.overlays.0 {
        root = root.child(overlays::view(
            s,
            p,
            *o,
            width,
            height,
            if right { rw } else { 0. },
        ))
    }
    root
}
