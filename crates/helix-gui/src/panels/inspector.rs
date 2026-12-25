use crate::{
    state::workspace_store::{WorkspaceEvent, WorkspaceStore},
    widgets::{
        button,
        skeleton::{DiffSkeleton, FileTreeSkeleton},
    },
};
use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        diff::{Diff, DiffFile, DiffMode, DiffState},
        input::{Editor, EditorState},
        list::ListItem,
        scroll::ScrollableElement,
        tree::{Tree, TreeItem, TreeState},
    },
    prelude::FluentBuilder,
    *,
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Changes,
    Preview,
}

#[derive(Debug)]
pub struct InspectorPanel {
    focus: FocusHandle,
    workspace: Entity<WorkspaceStore>,
    pub filename: String,
    pub tab: InspectorTab,
    tree: Entity<TreeState>,
    tree_loading: bool,
    tree_error: Option<String>,
    editor: Entity<EditorState>,
    diff: Entity<DiffState>,
    pub wrap: bool,
    mode: DiffMode,
    has_diff: bool,
    source: bool,
    loading: bool,
    error: Option<String>,
    request: u64,
}
panel!(InspectorPanel, "helix-inspector", "Inspector");

pub use helix_core::context::workspace::Document;
use helix_core::context::workspace::scan_repo_files;
fn insert_tree_path(items: &mut Vec<TreeItem>, prefix: &str, rest: &str) {
    if let Some((dir, tail)) = rest.split_once('/') {
        let path = format!("{prefix}{dir}/");
        let idx = match items.iter().position(|item| item.id.as_ref() == path) {
            Some(pos) => pos,
            None => {
                items.push(TreeItem::new(path.to_owned(), dir.to_owned()).folder(true));
                items.len() - 1
            }
        };
        insert_tree_path(&mut items[idx].children, &path, tail);
    } else {
        items.push(TreeItem::new(format!("{prefix}{rest}"), rest.to_owned()));
    }
}

fn syntax_language(filename: &str) -> &'static str {
    match Path::new(filename).extension().and_then(|s| s.to_str()) {
        Some("rs") => "rust",
        Some("diff" | "patch") => "diff",
        Some("toml") => "toml",
        Some("json") => "json",
        Some("md" | "markdown") => "markdown",
        Some("ts") => "typescript",
        Some("tsx") => "tsx",
        Some("js" | "mjs" | "cjs") => "javascript",
        Some("jsx") => "jsx",
        Some("py") => "python",
        Some("go") => "go",
        Some("sh" | "bash" | "zsh") => "bash",
        Some("yaml" | "yml") => "yaml",
        Some("html" | "htm") => "html",
        Some("css") => "css",
        Some("c" | "h") => "c",
        Some("cc" | "cpp" | "cxx" | "hpp") => "cpp",
        Some("sql") => "sql",
        _ => "text",
    }
}

impl InspectorPanel {
    pub fn new(
        workspace: &Entity<WorkspaceStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        cx.observe_in(&tree, window, move |this, tree, w, cx| {
            if let Some(item) = tree.read(cx).selected_item()
                && !item.is_folder()
                && !this.tree_loading
                && this.filename != item.id.as_ref()
            {
                this.select(item.id.to_string(), w, cx);
                w.dispatch_action(Box::new(crate::actions::RevealInspector), cx);
            }
        })
        .detach();
        cx.subscribe(
            workspace,
            |this, _, event: &WorkspaceEvent, cx| match event {
                WorkspaceEvent::Switched => {
                    this.request += 1;
                    this.loading = false;
                    this.filename.clear();
                    this.error = None;
                    this.has_diff = false;
                    this.tab = InspectorTab::Preview;
                    this.reload_tree(cx);
                    cx.notify();
                }
                WorkspaceEvent::Refreshed => cx.notify(),
            },
        )
        .detach();
        let mut panel = Self {
            focus: cx.focus_handle(),
            workspace: workspace.clone(),
            filename: String::new(),
            tab: InspectorTab::Preview,
            tree,
            tree_loading: true,
            tree_error: None,
            editor: cx.new(|cx| EditorState::new(window, cx)),
            diff: cx.new(|cx| DiffState::new([], cx)),
            wrap: false,
            mode: DiffMode::Unified,
            has_diff: false,
            source: true,
            loading: false,
            error: None,
            request: 0,
        };
        panel.reload_tree(cx);
        panel
    }

    fn reload_tree(&mut self, cx: &mut Context<Self>) {
        self.tree_loading = true;
        self.tree_error = None;
        let root = self.workspace.read(cx).active().root.clone();
        let expected = root.clone();
        let job = cx.background_spawn(async move { scan_repo_files(&root, &root, &mut 5000) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            if let Err(err) = this.update(cx, |s, cx| {
                if s.workspace.read(cx).active().root != expected {
                    return;
                }
                s.tree_loading = false;
                match result {
                    Ok(files) => {
                        let mut items = Vec::new();
                        for file in files {
                            insert_tree_path(&mut items, "", &file);
                        }
                        if items.is_empty() {
                            s.tree_error = Some("No workspace files found.".into());
                        }
                        s.tree.update(cx, |t, cx| t.set_items(items, cx));
                    }
                    Err(e) => s.tree_error = Some(e.to_string()),
                }
                cx.notify();
            }) {
                tracing::debug!("{err}");
            }
        })
        .detach();
    }

    pub fn select(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        self.filename = name.to_owned();
        self.tab = InspectorTab::Preview;
        self.loading = true;
        self.error = None;
        cx.notify();
        let root = self.workspace.read(cx).active().root.clone();
        let task = cx.background_spawn(async move { Document::load_in(&root, name) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                if request != this.request {
                    return;
                }
                match result {
                    Ok(doc) => this.show(doc, window, cx),
                    Err(e) => {
                        this.loading = false;
                        this.source = false;
                        this.error = Some(e);
                        cx.notify()
                    }
                }
            }) {
                tracing::debug!("{err}")
            }
        })
        .detach();
    }

    pub fn show(&mut self, doc: Document, window: &mut Window, cx: &mut Context<Self>) {
        self.request += 1;
        self.loading = false;
        self.error = None;
        self.tab = InspectorTab::Preview;
        self.filename = doc.name;
        let lang = syntax_language(&self.filename);
        self.editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(lang)
                .default_value(doc.text)
        });
        self.editor
            .update(cx, |state, cx| state.set_soft_wrap(self.wrap, window, cx));
        self.has_diff = !doc.patch.is_empty();
        self.source = !self.has_diff;
        if self.has_diff {
            match DiffFile::parse(&doc.patch) {
                Ok(files) => {
                    self.diff = cx.new(|cx| DiffState::new(files, cx).with_mode(self.mode))
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    self.source = true;
                    self.has_diff = false
                }
            }
        }
        cx.notify();
    }

    pub fn toggle_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wrap = !self.wrap;
        self.editor
            .update(cx, |s, cx| s.set_soft_wrap(self.wrap, window, cx));
        cx.notify()
    }
}
mod navigation;
mod preview;
impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let changed_count = self.workspace.read(cx).active().changed_files.len();
        let content = match self.tab {
            InspectorTab::Changes => self.render_changes(cx),
            InspectorTab::Preview => self.render_preview(cx),
        };
        let tabs = self.render_tabs(changed_count, cx);
        let t = cx.theme();
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(t.secondary)
            .border_l_1()
            .border_color(t.border)
            .p_2()
            .gap_2()
            .child(tabs)
            .child(content)
    }
}
