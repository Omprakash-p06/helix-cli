use super::*;

fn format_inline_md(line: &str) -> String {
    let trimmed = line.trim_end().trim_end_matches("```").trim_end();
    let without_bullet = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .map(|rest| format!("• {rest}"))
        .unwrap_or_else(|| trimmed.to_string());
    let mut out = String::with_capacity(without_bullet.len());
    let mut chars = without_bullet.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '*' && chars.peek() == Some(&'*') {
            chars.next();
            continue;
        }
        if ch == '`' {
            continue;
        }
        out.push(ch);
    }
    out
}

fn markdown(t: &TurnRecord, p: Pal, index: usize) -> El {
    let mut content = col().w_full().gap(7.);
    let mut table = false;
    let mut code = false;
    for (n, l) in t.text.lines().enumerate() {
        if l.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        if !code && l.trim().starts_with('|') {
            if l.chars().all(|c| "|:- ".contains(c)) {
                continue;
            }
            let mut tr = row().w_full().py(7.).gap(8.);
            for cell in l.trim().trim_matches('|').split('|') {
                tr = tr.child(
                    text(cell.trim().trim_matches('*').to_owned())
                        .font(if table { SMALL } else { BOLD })
                        .color(if table { p.secondary } else { p.text })
                        .w(0.)
                        .grow(1.)
                        .wrap(),
                )
            }
            content = content.child(tr).child(line(p));
            table = true;
            continue;
        }
        table = false;
        let path = l.trim().trim_matches('`');
        if !code && l.trim().starts_with('`') && path.contains('.') && !path.contains(' ') {
            let name = path.to_owned();
            content = content.child(
                row().child(
                    el().key(format!("chip-{index}-{n}"))
                        .role("button")
                        .label(path.to_owned())
                        .fill(p.surface)
                        .radius(5.)
                        .px(7.)
                        .py(4.)
                        .child(text(path.to_owned()).font(MONO).color(p.link))
                        .on_press(move |s: &mut App| s.open_file(name.to_owned())),
                ),
            );
            continue;
        }
        if !l.trim().is_empty() {
            let (is_heading, display) = if code {
                (false, l.to_owned())
            } else if let Some(rest) = l.trim_start().strip_prefix('#') {
                let heading = rest.trim_start_matches('#').trim_start();
                (true, format_inline_md(heading))
            } else {
                (false, format_inline_md(l))
            };
            if !display.is_empty() {
                content = content.child(
                    text(display)
                        .font(if code {
                            MONO
                        } else if is_heading {
                            BOLD
                        } else {
                            BODY.lh(22.)
                        })
                        .color(p.text)
                        .w_full()
                        .wrap_anywhere(),
                )
            }
        }
    }
    content
}
pub fn view(s: &App, p: Pal, i: usize, t: &TurnRecord) -> El {
    let live = i + 1 == s.session.current().turns.len() && s.session.cancel.is_some();
    let mut v = col().key(format!("turn-{i}")).w_full().gap(10.);
    if t.role == "user" {
        return v.child(
            row().w_full().child(spacer()).child(
                text(t.text.to_owned())
                    .font(BODY.lh(21.))
                    .color(p.text)
                    .max_w(500.)
                    .shrink()
                    .wrap_anywhere()
                    .fill(p.card)
                    .radius(13.)
                    .px(14.)
                    .py(10.),
            ),
        );
    }
    if t.research.total > 0 {
        let mut info = col().w_full().gap(6.).child(label(
            if t.research.sources.is_empty() {
                if t.research.unavailable {
                    "Web unavailable · answering locally".into()
                } else if t.research.elapsed.is_some() {
                    "No usable web results · answering locally".into()
                } else {
                    "Searching the web…".into()
                }
            } else {
                format!(
                    "Research   ·   {} {}{}",
                    t.research.sources.len(),
                    if t.research.sources.len() == 1 {
                        "source"
                    } else {
                        "sources"
                    },
                    t.research
                        .quality
                        .as_deref()
                        .map(|q| format!("   ·   {q}"))
                        .unwrap_or_default()
                )
            },
            p.secondary,
        ));
        for q in &t.research.queries {
            info = info.child(label(q.to_owned(), p.muted).w_full().truncate_fade())
        }
        for (j, src) in t.research.sources.iter().enumerate() {
            let url = src.url.to_owned();
            info = info.child(
                label(
                    format!("[{}]  {}  ·  {}", j + 1, src.domain, src.title),
                    p.link,
                )
                .w_full()
                .truncate_fade()
                .key(format!("cite-{i}-{j}"))
                .role("link")
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    if let Err(e) = tx.open_url(&url) {
                        s.session.error = format!("{e:?}")
                    }
                }),
            )
        }
        v = v.child(info)
    }
    if !t.thought.is_empty() {
        v = v.child(
            label(
                format!(
                    "{}  {}  ·  {} tok",
                    if t.expanded { "⌄" } else { "›" },
                    if t.text.is_empty() && live {
                        "Thinking"
                    } else {
                        "Thought"
                    },
                    helix_core::tokens::count_tokens(&t.thought)
                ),
                p.secondary,
            )
            .key(format!("thought-{i}"))
            .role("button")
            .on_press(move |s: &mut App| {
                let ss = &mut *s.session;
                let turn = &mut ss.threads[ss.index].turns[i];
                turn.expanded = !turn.expanded
            }),
        );
        if t.expanded {
            v = v.child(label(t.thought.to_owned(), p.secondary).w_full().wrap())
        }
    }
    for (j, card) in t.cards.iter().enumerate() {
        let pending = card.state == "Pending approval";
        let mut tool = col()
            .key(format!("tool-{i}-{j}"))
            .w_full()
            .gap(8.)
            .padding(12.)
            .fill(p.surface)
            .border(1., if pending { p.amber } else { p.border })
            .radius(9.)
            .child(label(
                card.state,
                match card.state {
                    "Failed" | "Denied" => p.red,
                    "Pending approval" => p.amber,
                    _ => p.secondary,
                },
            ))
            .child(
                text(format!("{}   {}", card.name, card.target))
                    .font(MONO)
                    .color(p.text)
                    .w_full()
                    .truncate_fade(),
            );
        if let Some(snap) = &card.snapshot_id {
            tool = tool.child(
                text(format!("Snapshot  {snap}"))
                    .font(MONO)
                    .color(p.muted)
                    .w_full()
                    .truncate_fade(),
            );
        }
        if pending {
            tool = tool.child(
                row()
                    .gap(12.)
                    .child(
                        action(
                            "approve",
                            "Approve (Enter)",
                            "Approve  ↵",
                            p,
                            Action::Approve,
                        )
                        .w(110.)
                        .fill(p.card),
                    )
                    .child(action("deny", "Deny (Esc)", "Deny  Esc", p, Action::Escape).w(100.)),
            )
        } else if card.state == "Running" {
            tool = tool.child(action("cancel", "Cancel", "Cancel", p, Action::Abort).w(80.))
        } else if card.state == "Completed" && card.name == "read_file" {
            let target = card.target.to_owned();
            tool = tool.child(
                label("View diff", p.link)
                    .on_press(move |s: &mut App| s.open_file(target.to_owned())),
            )
        } else if card.state == "Completed"
            && let Some(snap) = &card.snapshot_id
        {
            let snap_id = snap.to_owned();
            tool = tool.child(
                row().gap(10.).child(
                    el().key(format!("rollback-{i}-{j}"))
                        .role("button")
                        .label("Rollback Snapshot")
                        .fill(p.card)
                        .border(1., p.border)
                        .radius(6.)
                        .px(9.)
                        .py(4.)
                        .child(label("Rollback Snapshot", p.amber))
                        .on_press(move |s: &mut App| s.rollback_snapshot(snap_id.to_owned())),
                ),
            )
        } else if !card.output.is_empty() {
            tool = tool.child(
                label(
                    card.output.lines().take(3).collect::<Vec<_>>().join("\n"),
                    p.secondary,
                )
                .wrap(),
            )
        }
        v = v.child(tool)
    }
    if live && t.text.is_empty() && t.thought.is_empty() && t.cards.is_empty() {
        let phase = s
            .session
            .started
            .map_or(0, |v| (v.elapsed().as_millis() / 120) % 3);
        let mut bars = row().gap(2.).center_y();
        for j in 0..3 {
            bars = bars.child(
                el().w(3.)
                    .h(if phase == j { 14. } else { 6. })
                    .fill(p.secondary)
                    .motion(motion::SNAPPY),
            )
        }
        v = v.child(bars.child(label("  Prefilling", p.secondary)))
    }
    v = v.child(markdown(t, p, i));
    if live && !t.text.is_empty() {
        v = v.child(text("▊").font(BODY).color(p.text))
    }
    v
}
