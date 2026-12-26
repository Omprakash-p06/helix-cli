use super::*;
fn navigate(s: &mut App, delta: isize) {
    if s.session.cancel.is_some() {
        return;
    }
    let session = &mut *s.session;
    session.index = session
        .index
        .saturating_add_signed(delta)
        .min(session.threads.len() - 1);
    session.detached = false;
}
pub fn view(s: &App, p: Pal, [left, right]: [bool; 2], rw: f32) -> El {
    let mut start = row()
        .key("header-left")
        .w(if left { 240. } else { 108. })
        .h_full()
        .center_y()
        .px(9.)
        .gap(5.)
        .child(action("rail", "Toggle sidebar", "◫", p, Action::Sidebar))
        .child(
            s.branding
                .as_ref()
                .map_or_else(|| el().size(20., 20.), |brand| brand.header()),
        )
        .child(
            text("Helix")
                .font(rune::TextStyle::new(15., 700.))
                .color(p.text),
        );
    if left {
        start = start
            .child(spacer())
            .child(
                button("prev", "Previous thread", "←", p).on_press(|s: &mut App| navigate(s, -1)),
            )
            .child(button("next", "Next thread", "→", p).on_press(|s: &mut App| navigate(s, 1)))
    }
    let mut middle = row()
        .key("header-center")
        .grow(1.)
        .shrink()
        .h_full()
        .center_y()
        .gap(9.)
        .px(14.)
        .child(label(s.repo.name.to_owned(), p.secondary))
        .child(label("/", p.muted))
        .child(
            text(s.session.current().title())
                .font(BOLD)
                .color(p.text)
                .grow(1.)
                .shrink()
                .truncate_fade(),
        )
        .child(
            button("copy", "Copy conversation", "⧉", p).on_press(|s: &mut App, tx: &mut Tx| {
                tx.copy(
                    s.session
                        .current()
                        .turns
                        .iter()
                        .map(|t| format!("{}: {}", t.role, t.text))
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                );
            }),
        );
    if !right {
        middle = middle.child(action("open-diff", "Open inspector", "◨", p, Action::Diff))
    }
    let mut bar = row().key("header").h(36.).w_full().child(start);
    if left {
        bar = bar.child(divider(p))
    }
    bar = bar.child(middle);
    if right {
        bar = bar.child(divider(p)).child(
            row()
                .key("header-right")
                .w(rw)
                .h_full()
                .center_y()
                .px(10.)
                .gap(4.)
                .child(text("Diff").font(BOLD).color(p.text))
                .child(
                    button("browse", "Browse files", "+", p).on_press(|s: &mut App| {
                        s.inspector.files = true;
                        s.inspector.collapsed = false;
                        s.inspector.selected.clear()
                    }),
                )
                .child(spacer())
                .child(
                    button(
                        "expand",
                        if s.inspector.expanded {
                            "Restore diff"
                        } else {
                            "Expand diff"
                        },
                        if s.inspector.expanded {
                            "restore"
                        } else {
                            "↗"
                        },
                        p,
                    )
                    .on_press(|s: &mut App| s.inspector.expanded = !s.inspector.expanded),
                )
                .child(
                    action("wrap", "Wrap lines", "↵", p, Action::Wrap).fill(if s.panes.wrap {
                        p.border
                    } else {
                        p.base
                    }),
                )
                .child(action("close", "Close pane", "×", p, Action::Diff)),
        )
    }
    bar
}
