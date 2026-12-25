use super::*;
pub fn view(s: &App, p: Pal, w: f32) -> El {
    let i = &s.inspector;
    let repo = &s.repo;
    let head = row()
        .key("inspector-head")
        .w_full()
        .h(32.)
        .center_y()
        .gap(8.)
        .px(10.)
        .child(
            row()
                .key("changes-files")
                .role("button")
                .label("Switch files and changes")
                .center_y()
                .gap(3.)
                .child(label(if i.files { "Files" } else { "Changes" }, p.text))
                .child(icon("⌄", p.secondary))
                .on_press(|s: &mut App| {
                    s.inspector.files = !s.inspector.files;
                    s.inspector.collapsed = false;
                    s.inspector.selected.clear()
                }),
        )
        .child(label(
            if i.files { "Workspace" } else { "vs HEAD" },
            p.muted,
        ))
        .child(spacer())
        .child(stats(repo, p))
        .child(
            button(
                "collapse",
                if i.collapsed {
                    "Show file list"
                } else {
                    "Hide file list"
                },
                if i.collapsed { "⌄" } else { "⌃" },
                p,
            )
            .on_press(|s: &mut App| s.inspector.collapsed = !s.inspector.collapsed),
        );
    let mut pane = col()
        .key("inspector")
        .w(w)
        .h_full()
        .child(head)
        .child(line(p));
    let paths = if i.files {
        repo.files.iter().map(|f| (f, None)).collect::<Vec<_>>()
    } else {
        repo.changes.iter().map(|f| (&f.path, Some(f))).collect()
    };
    if i.collapsed && i.selected.is_empty() {
        return pane;
    }
    if paths.is_empty() && i.selected.is_empty() {
        return pane.child(
            label(
                if i.files {
                    "No workspace files"
                } else {
                    "No changes"
                },
                p.muted,
            )
            .padding(16.),
        );
    }
    let file_height = f32::from(u16::try_from(paths.len().min(9)).unwrap_or(9)) * 24.;
    let mut files = col().key("files").w_full().scroll(ScrollSpec {
        stick_bottom: false,
    });
    files = if i.selected.is_empty() {
        files.grow(1.).shrink()
    } else {
        files.h(file_height).shrink()
    };
    let rows = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .key("file-rows")
        .virtualize(24.)
        .children(paths.into_iter().enumerate().map(|(idx, (path, info))| {
            let selected = *path == i.selected;
            let name = path.to_owned();
            let mut r = row()
                .key(format!("file-{idx}"))
                .role("button")
                .label(name.to_owned())
                .w_full()
                .h(24.)
                .center_y()
                .gap(7.)
                .px(10.)
                .hover(p.hover)
                .on_press(move |s: &mut App| {
                    if s.inspector.selected == name {
                        s.inspector.selected.clear()
                    } else {
                        s.open_file(name.to_owned())
                    }
                });
            if selected {
                r = r.fill(p.card)
            }
            r = r.child(label(if selected { "⌄" } else { "›" }, p.muted));
            if let Some(f) = info {
                let (code, c) = match f.status.as_str() {
                    "??" | "A" => ("+", p.green),
                    "D" => ("-", p.red),
                    _ => ("M", p.secondary),
                };
                r = r.child(text(code).font(MONO).color(c))
            }
            r = r.child(
                text(path.to_owned())
                    .font(MONO)
                    .color(p.text)
                    .grow(1.)
                    .shrink()
                    .truncate_fade(),
            );
            if let Some(f) = info {
                r = r
                    .child(text(format!("+{}", f.added)).font(MONO).color(p.green))
                    .child(text(format!("-{}", f.removed)).font(MONO).color(p.red))
            }
            r
        }));
    if !i.collapsed {
        pane = pane.child(files.child(rows));
    }
    if i.selected.is_empty() {
        return pane;
    }
    pane = pane
        .child(line(p))
        .child(
            row()
                .w_full()
                .px(10.)
                .h(32.)
                .center_y()
                .gap(5.)
                .child(
                    text(i.selected.to_owned())
                        .font(MONO)
                        .color(p.text)
                        .grow(1.)
                        .shrink()
                        .truncate_fade(),
                )
                .child(
                    button("mention", "Mention file in composer", "@", p).on_press(
                        |s: &mut App, tx: &mut Tx| {
                            s.filters
                                .draft
                                .insert(&format!("@{} ", s.inspector.selected));
                            tx.focus("composer", false)
                        },
                    ),
                )
                .child(
                    button("unselect", "Close preview", "×", p)
                        .on_press(|s: &mut App| s.inspector.selected.clear()),
                ),
        )
        .child(line(p));
    if !i.error.is_empty() {
        return pane.child(label(i.error.to_owned(), p.red).wrap().padding(12.));
    }
    let mut code = scroll("code");
    if !s.panes.wrap {
        code = code.scroll_xy()
    }
    let mut lines = col()
        .key("lines")
        .growth(rune::GrowthSpec::default())
        .virtualize(20.);
    if s.panes.wrap {
        lines = lines.w_full()
    }
    pane.child(
        code.child(lines.children(i.content.lines().enumerate().map(|(n, l)| {
            let color = if l.starts_with('+') {
                p.green
            } else if l.starts_with('-') {
                p.red
            } else {
                p.text
            };
            let mut src = text(l.to_owned()).font(MONO.lh(20.)).color(color);
            let mut r = row().key(format!("line-{n}")).px(8.).gap(10.);
            if s.panes.wrap {
                src = src.wrap_anywhere().grow(1.).shrink();
                r = r.w_full()
            } else {
                r = r.h(20.)
            }
            r.child(
                text(format!("{:>4}", n + 1))
                    .font(MONO.lh(20.))
                    .color(p.muted),
            )
            .child(src)
        }))),
    )
}
