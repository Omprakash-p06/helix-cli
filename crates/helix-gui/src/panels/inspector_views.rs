use crate::{
    actions::OpenWorkspace,
    panels::inspector::{InspectorPanel, InspectorTab},
    state::workspace_store::WorkspaceRepo,
    widgets::{button, skeleton::FileTreeSkeleton},
};
use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        list::ListItem,
        scroll::ScrollableElement,
        tree::{Tree, TreeItem, TreeState},
    },
    prelude::FluentBuilder,
    *,
};
use std::path::Path;

pub(crate) fn scan_repo_files(
    dir: &Path,
    root: &Path,
    left: &mut usize,
) -> std::io::Result<Vec<String>> {
    let mut rows = Vec::new();
    let mut entries = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by(|a, b| {
        let a_dir = a.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let b_dir = b.file_type().map(|t| t.is_dir()).unwrap_or(false);
        b_dir
            .cmp(&a_dir)
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });
    for entry in entries {
        if *left == 0 {
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "dist") {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        *left -= 1;
        let path = entry.path();
        if kind.is_dir() {
            rows.extend(scan_repo_files(&path, root, left)?);
        } else if kind.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            rows.push(rel);
        }
    }
    Ok(rows)
}

pub(crate) fn insert_tree_path(items: &mut Vec<TreeItem>, prefix: &str, rest: &str) {
    if let Some((dir, tail)) = rest.split_once('/') {
        let path = format!("{prefix}{dir}/");
        let existing_pos = items.iter().position(|item| item.id.as_ref() == path);
        let idx = if let Some(pos) = existing_pos {
            pos
        } else {
            items.push(TreeItem::new(path.to_owned(), dir.to_owned()).folder(true));
            items.len() - 1
        };
        insert_tree_path(&mut items[idx].children, &path, tail);
    } else {
        items.push(TreeItem::new(format!("{prefix}{rest}"), rest.to_owned()));
    }
}

pub(crate) fn workspace_card(repo: &WorkspaceRepo, cx: &Context<InspectorPanel>) -> Div {
    let t = cx.theme();
    let changed = repo.changed_files.len();
    let branch = if repo.branch.is_empty() {
        "Local folder"
    } else {
        repo.branch.as_str()
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(t.popover)
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .size_6()
                                .rounded_md()
                                .bg(t.accent)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(repo.monogram.to_owned()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate()
                                        .child(repo.name.to_owned()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(t.muted_foreground)
                                        .truncate()
                                        .child(branch.to_owned()),
                                ),
                        ),
                )
                .child(
                    button("open-repo-card", "Open")
                        .icon(IconName::FolderOpen)
                        .on_click(|_, w, cx| {
                            w.dispatch_action(Box::new(OpenWorkspace), cx);
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(t.muted_foreground)
                .child(format!(
                    "{changed} changed {}",
                    if changed == 1 { "file" } else { "files" }
                ))
                .when(repo.added_lines > 0 || repo.removed_lines > 0, |row| {
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .font_family(t.mono_font_family.to_owned())
                            .child(
                                div()
                                    .text_color(t.success)
                                    .child(format!("+{}", repo.added_lines)),
                            )
                            .child(
                                div()
                                    .text_color(t.danger)
                                    .child(format!("-{}", repo.removed_lines)),
                            ),
                    )
                }),
        )
}

pub(crate) fn tabs_bar(
    active: InspectorTab,
    changed_count: usize,
    cx: &mut Context<InspectorPanel>,
) -> Div {
    let t = cx.theme();
    let changes_label = if changed_count == 0 {
        "Changes".to_string()
    } else {
        format!("Changes ({changed_count})")
    };
    let tabs = [
        ("tab-files", "Files".to_string(), InspectorTab::Files),
        ("tab-changes", changes_label, InspectorTab::Changes),
        ("tab-preview", "Preview".to_string(), InspectorTab::Preview),
    ];
    let mut bar = div()
        .flex()
        .items_center()
        .gap_1()
        .p_1()
        .rounded_lg()
        .bg(t.muted)
        .border_1()
        .border_color(t.border);
    for (id, label, target) in tabs {
        let is_active = active == target;
        bar = bar.child(
            div()
                .flex_1()
                .rounded_md()
                .when(is_active, |d| d.bg(t.popover))
                .child(
                    button(id, label)
                        .w_full()
                        .aria_selected(is_active)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.tab = target;
                            cx.notify();
                        })),
                ),
        );
    }
    bar
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeLoadState {
    Loading,
    Ready,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Directory tree depth is tiny and exact in f32"
)]
pub(crate) fn files_view(
    tree_state: &Entity<TreeState>,
    state: TreeLoadState,
    error: Option<&str>,
    cx: &Context<InspectorPanel>,
) -> AnyElement {
    let t = cx.theme();
    let tree = Tree::new(tree_state, |_, entry, selected, _, cx| {
        let item = entry.item();
        let icon = if entry.is_folder() {
            if entry.is_expanded() {
                IconName::FolderOpen
            } else {
                IconName::Folder
            }
        } else {
            IconName::FileText
        };
        let icon_color = if entry.is_folder() {
            cx.theme().muted_foreground
        } else {
            cx.theme().foreground
        };
        ListItem::new(item.id.to_owned())
            .selected(selected)
            .accessibility_label(item.id.to_owned())
            .h_7()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .pl(rems(0.75 * entry.depth() as f32))
                    .child(Icon::new(icon).xsmall().text_color(icon_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .truncate()
                            .text_sm()
                            .child(item.label.to_owned()),
                    ),
            )
    });
    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .when_else(
            state == TreeLoadState::Loading,
            |v| v.child(FileTreeSkeleton::rows()),
            |v| v.child(div().flex_1().min_h_0().child(tree)),
        )
        .when_some(error.map(ToOwned::to_owned), |v, err| {
            v.child(div().text_xs().text_color(t.muted_foreground).child(err))
        })
        .into_any_element()
}

pub(crate) fn changes_view(repo: &WorkspaceRepo, cx: &mut Context<InspectorPanel>) -> AnyElement {
    let t = cx.theme();
    if repo.changed_files.is_empty() {
        return div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .text_sm()
            .text_color(t.muted_foreground)
            .child("Working tree is clean.")
            .into_any_element();
    }
    let mut list = div()
        .id("changed-files")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_1()
        .overflow_y_scrollbar();
    for (idx, file) in repo.changed_files.iter().enumerate() {
        let path = file.path.to_owned();
        let status_color = match file.status.as_str() {
            "?" | "??" | "A" => t.success,
            "D" => t.danger,
            _ => t.warning,
        };
        list = list.child(
            div()
                .id(("change-row", idx))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_md()
                .hover(|s| s.bg(t.accent))
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.select(path.to_owned(), w, cx);
                }))
                .child(
                    div()
                        .w_5()
                        .text_xs()
                        .font_family(t.mono_font_family.to_owned())
                        .text_color(status_color)
                        .child(file.status.to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .truncate()
                        .child(file.path.to_owned()),
                )
                .when(file.added > 0 || file.removed > 0, |row| {
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .font_family(t.mono_font_family.to_owned())
                            .child(
                                div()
                                    .text_color(t.success)
                                    .child(format!("+{}", file.added)),
                            )
                            .child(
                                div()
                                    .text_color(t.danger)
                                    .child(format!("-{}", file.removed)),
                            ),
                    )
                }),
        );
    }
    list.into_any_element()
}
