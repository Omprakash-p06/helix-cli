use crate::{
    panels::{chat::ChatPanel, inspector::InspectorPanel},
    widgets::{button, skeleton::FileTreeSkeleton},
};
use gpui_kit::{
    component::{
        ActiveTheme,
        list::ListItem,
        scroll::ScrollableElement,
        tree::{Tree, TreeItem, TreeState},
    },
    prelude::FluentBuilder,
    *,
};
use std::path::Path;
#[derive(Debug)]
pub struct SidebarPanel {
    focus: FocusHandle,
    tree: Entity<TreeState>,
    chat: Entity<ChatPanel>,
    loading: bool,
    error: Option<String>,
    sessions: usize,
    current: usize,
    pub renders: usize,
}
panel!(SidebarPanel, "helix-sidebar", "Repository");
fn scan(dir: &Path, left: &mut usize) -> std::io::Result<Vec<(String, String)>> {
    let mut rows = vec![];
    let mut files = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    files.sort_by_key(|f| f.file_name());
    for file in files {
        if *left == 0 {
            break;
        }
        let name = file.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target") {
            continue;
        }
        let kind = file.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        *left -= 1;
        if kind.is_dir() {
            rows.extend(scan(&file.path(), left)?)
        } else if kind.is_file() {
            rows.push((file.path().display().to_string(), name))
        }
    }
    Ok(rows)
}
fn insert(items: &mut Vec<TreeItem>, prefix: &str, rest: &str) {
    if let Some((dir, tail)) = rest.split_once('/') {
        let path = format!("{prefix}{dir}/");
        if items.last().is_none_or(|item| item.id.as_ref() != path) {
            items.push(TreeItem::new(path.clone(), dir.to_owned()).folder(true))
        }
        if let Some(parent) = items.last_mut() {
            insert(&mut parent.children, &path, tail)
        }
    } else {
        items.push(TreeItem::new(format!("{prefix}{rest}"), rest.to_owned()))
    }
}
impl SidebarPanel {
    pub fn new(
        chat: Entity<ChatPanel>,
        inspector: WeakEntity<InspectorPanel>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let mut last = SharedString::default();
        cx.observe_in(&tree, w, move |_, tree, w, cx| {
            if let Some(item) = tree.read(cx).selected_item()
                && !item.is_folder()
                && last != item.id
            {
                last = item.id.clone();
                if let Some(view) = inspector.upgrade() {
                    view.update(cx, |s, cx| s.select(last.to_string(), w, cx));
                }
                w.dispatch_action(Box::new(crate::actions::RevealInspector), cx)
            }
        })
        .detach();
        let job = cx.background_spawn(async { scan(Path::new("."), &mut 5000) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            if let Err(e) = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok(files) => {
                        let mut items = vec![];
                        for (file, _) in files {
                            let normalized = file.replace('\\', "/");
                            insert(&mut items, "", normalized.trim_start_matches("./"))
                        }
                        if items.is_empty() {
                            s.error = Some("No workspace files".into())
                        }
                        s.tree.update(cx, |t, cx| t.set_items(items, cx))
                    }
                    Err(e) => s.error = Some(e.to_string()),
                }
                cx.notify()
            }) {
                tracing::debug!("{e}")
            }
        })
        .detach();
        Self {
            tree,
            chat,
            focus: cx.focus_handle(),
            loading: true,
            error: None,
            sessions: 1,
            current: 0,
            renders: 0,
        }
    }
}
impl Render for SidebarPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let t = cx.theme();
        let tree = Tree::new(&self.tree, |_, entry, selected, _, _| {
            let item = entry.item();
            let icon = if entry.is_expanded() {
                "▾"
            } else if entry.is_folder() {
                "▸"
            } else {
                "·"
            };
            ListItem::new(item.id.clone())
                .selected(selected)
                .accessibility_label(item.id.clone())
                .h_6()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .truncate()
                        .text_sm()
                        .child(format!(
                            "{}{icon} {}",
                            "  ".repeat(entry.depth()),
                            item.label
                        )),
                )
        });
        let mut list = div()
            .id("sessions")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(relative(0.3))
            .min_h_0()
            .overflow_y_scrollbar();
        for i in 0..self.sessions {
            list = list.child(
                button(("session", i), format!("Session {}", i + 1))
                    .aria_selected(self.current == i)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if s.chat.update(cx, |c, cx| c.select_session(i, cx)) {
                            s.current = i;
                            cx.notify()
                        }
                    })),
            )
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(t.secondary)
            .p_3()
            .gap_2()
            .child(div().flex_1().min_h_0().when_else(
                self.loading,
                |v| v.child(FileTreeSkeleton::rows()),
                |v| v.child(tree),
            ))
            .when_some(self.error.clone(), |v, e| v.child(e))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_color(t.muted_foreground)
                    .child("Sessions")
                    .child(button("new", "New").on_click(cx.listener(|s, _, _, cx| {
                        if s.chat.update(cx, |c, cx| c.select_session(s.sessions, cx)) {
                            s.current = s.sessions;
                            s.sessions += 1;
                            cx.notify()
                        }
                    }))),
            )
            .child(list)
            .child(
                div()
                    .border_t_1()
                    .border_color(t.border)
                    .pt_2()
                    .child(self.chat.read(cx).telemetry.clone()),
            )
    }
}
