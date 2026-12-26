use super::*;

fn truncate_ellipsis(text_str: &str, max_chars: usize) -> String {
    let count = text_str.chars().count();
    if count <= max_chars {
        return text_str.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text_str.chars().take(keep).collect();
    while out.ends_with(' ') {
        out.pop();
    }
    out.push('…');
    out
}

pub fn view(s: &App, p: Pal) -> El {
    let f = &s.filters;
    let search = row()
        .w_full()
        .h(40.)
        .px(10.)
        .gap(6.)
        .center_y()
        .child(icon("search", p.secondary).key("search-icon"))
        .child(
            text_input(&f.threads, BODY)
                .key("thread-search")
                .label("Search threads")
                .placeholder("Search", p.muted)
                .color(p.text)
                .grow(1.)
                .shrink()
                .h(18.)
                .on_edit(|s: &mut App| &mut s.filters.threads),
        )
        .child(
            button(
                "filter-threads",
                if f.changed_only {
                    "Show settled threads"
                } else {
                    "Show only active threads"
                },
                "≡",
                p,
            )
            .fill(if f.changed_only { p.border } else { p.base })
            .on_press(|s: &mut App| s.filters.changed_only = !s.filters.changed_only),
        )
        .child(action("new", "New thread", "+", p, Action::New));
    let mut list = col().w_full().px(8.).gap(3.);
    for settled in [false, true] {
        if settled {
            if f.changed_only {
                break;
            }
            list = list.child(
                row()
                    .key("settled")
                    .role("button")
                    .label("Settled history")
                    .w_full()
                    .h(26.)
                    .px(6.)
                    .center_y()
                    .hover(p.hover)
                    .gap(4.)
                    .child(icon(if f.folded { "›" } else { "⌄" }, p.secondary))
                    .child(label("Settled", p.secondary))
                    .on_press(|s: &mut App| s.filters.folded = !s.filters.folded),
            );
            if f.folded {
                break;
            }
        }
        for (i, t) in s.session.threads.iter().enumerate().rev() {
            let title = t.title();
            if t.settled != settled
                || !title
                    .to_lowercase()
                    .contains(&f.threads.text.to_lowercase())
            {
                continue;
            }
            let mut item = col()
                .key(format!("thread-{i}"))
                .label(title.to_owned())
                .role("button")
                .w_full()
                .px(10.)
                .gap(4.)
                .radius(7.)
                .hover(p.hover)
                .on_press(move |s: &mut App| {
                    if s.session.cancel.is_none() {
                        s.session.index = i;
                        s.session.detached = false
                    }
                });
            if i == s.session.index {
                item = item.fill(p.card)
            }
            if settled {
                item = item.h(26.).py(5.).child(
                    label(truncate_ellipsis(&title, 28), p.secondary)
                        .w_full()
                        .shrink()
                        .truncate_fade(),
                )
            } else {
                let age = t
                    .updated
                    .map(|v| match v.elapsed().as_secs() / 60 {
                        0 => "now".into(),
                        n if n < 60 => format!("{n}m"),
                        n => format!("{}h", n / 60),
                    })
                    .unwrap_or_default();
                item = item
                    .py(9.)
                    .child(
                        row()
                            .w_full()
                            .child(
                                label(s.repo.name.to_owned(), p.secondary)
                                    .grow(1.)
                                    .shrink()
                                    .truncate_fade(),
                            )
                            .child(label(age, p.muted)),
                    )
                    .child(
                        text(truncate_ellipsis(&title, 26))
                            .font(BOLD)
                            .color(p.text)
                            .w_full()
                            .shrink()
                            .truncate_fade(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.)
                            .child(
                                label(s.repo.branch.to_owned(), p.secondary)
                                    .grow(1.)
                                    .shrink()
                                    .truncate_fade(),
                            )
                            .child(stats(&s.repo, p)),
                    )
            }
            list = list.child(item)
        }
    }
    let foot = row()
        .key("tools")
        .w_full()
        .h(36.)
        .center_y()
        .px(10.)
        .gap(8.)
        .child(action(
            "settings",
            "Workspace commands",
            "⚙",
            p,
            Action::Palette,
        ))
        .child(action("models", "Models", "◇", p, Action::Models))
        .child(
            action("hardware", "Hardware and runtime", "⌁", p, Action::Hardware)
                .child(status(s, p).absolute(19., 4.)),
        )
        .child(spacer())
        .child(action("help", "Keyboard shortcuts", "?", p, Action::Help));
    col()
        .key("sidebar")
        .w(240.)
        .h_full()
        .child(search)
        .child(scroll("threads").child(list))
        .child(line(p))
        .child(foot)
}
