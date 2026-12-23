use crate::{
    panels::inspector_views,
    state::workspace_store::WorkspaceRepo,
    widgets::{button, skeleton::DiffSkeleton},
};
use gpui_kit::{
    component::{
        ActiveTheme,
        diff::{Diff, DiffFile, DiffMode, DiffState},
        input::{Editor, EditorState},
        tree::TreeState,
    },
    prelude::FluentBuilder,
    *,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Files,
    Changes,
    Preview,
}

#[derive(Debug)]
pub struct InspectorPanel {
    focus: FocusHandle,
    pub workspace_root: PathBuf,
    pub repo: Arc<WorkspaceRepo>,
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

#[derive(Debug)]
pub struct Document {
    pub name: String,
    pub text: String,
    pub patch: String,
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

impl Document {
    pub fn load(name: String) -> Result<Self, String> {
        let root = std::env::current_dir().map_err(|e| e.to_string())?;
        Self::load_in(&root, name)
    }

    pub fn load_in(workspace_root: &Path, name: String) -> Result<Self, String> {
        // Canonicalize BOTH workspace_root and target file so Windows UNC
        // prefixes (`\\?\C:\...`) match on `starts_with` and `strip_prefix`.
        let root = workspace_root.canonicalize().map_err(|e| e.to_string())?;
        let trimmed = name
            .trim()
            .trim_start_matches("./")
            .trim_start_matches(".\\");
        let path = Path::new(trimmed);
        let candidate = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let file = candidate.canonicalize().map_err(|e| e.to_string())?;
        if !file.starts_with(&root)
            || !file.is_file()
            || file.metadata().map_err(|e| e.to_string())?.len() > 2_000_000
        {
            return Err("Select a workspace text file under 2 MB.".into());
        }
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let display_name = file
            .strip_prefix(&root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        let old = gix::discover(&root)
            .ok()
            .and_then(|repo| {
                let workdir = repo.workdir()?.canonicalize().ok()?;
                let relative = file.strip_prefix(&workdir).ok()?;
                let rel_git = relative.to_string_lossy().replace('\\', "/");
                let tree = repo.head_tree().ok()?;
                let entry = tree.lookup_entry_by_path(Path::new(&rel_git)).ok()??;
                let blob = entry.object().ok()?.try_into_blob().ok()?;
                String::from_utf8(blob.data.to_vec()).ok()
            })
            .unwrap_or_default();
        let old_norm = old.replace("\r\n", "\n");
        let text_norm = text.replace("\r\n", "\n");
        let patch = if old_norm.is_empty() || old_norm == text_norm {
            String::new()
        } else {
            similar::TextDiff::from_lines(&old_norm, &text_norm)
                .unified_diff()
                .header(&format!("a/{display_name}"), &format!("b/{display_name}"))
                .to_string()
        };
        Ok(Self {
            name: display_name,
            text: text_norm,
            patch,
        })
    }
}

impl InspectorPanel {
    pub fn new(repo: Arc<WorkspaceRepo>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let mut last = SharedString::default();
        cx.observe_in(&tree, window, move |this, tree, w, cx| {
            if let Some(item) = tree.read(cx).selected_item()
                && !item.is_folder()
                && last != item.id
            {
                last = item.id.to_owned();
                this.select(last.to_string(), w, cx);
            }
        })
        .detach();
        let workspace_root = repo.root.to_path_buf();
        let mut panel = Self {
            focus: cx.focus_handle(),
            workspace_root,
            repo,
            filename: String::new(),
            tab: InspectorTab::Files,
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

    pub fn set_workspace(&mut self, repo: Arc<WorkspaceRepo>, cx: &mut Context<Self>) {
        self.workspace_root = repo.root.to_path_buf();
        self.repo = repo;
        self.filename.clear();
        self.error = None;
        self.has_diff = false;
        self.tab = InspectorTab::Files;
        self.reload_tree(cx);
        cx.notify();
    }

    pub fn update_repo_status(&mut self, repo: Arc<WorkspaceRepo>, cx: &mut Context<Self>) {
        if self.workspace_root == repo.root {
            self.repo = repo;
            cx.notify();
        }
    }

    fn reload_tree(&mut self, cx: &mut Context<Self>) {
        self.tree_loading = true;
        self.tree_error = None;
        let root = self.workspace_root.to_path_buf();
        let job = cx.background_spawn(async move {
            inspector_views::scan_repo_files(&root, &root, &mut 5000)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            if let Err(err) = this.update(cx, |s, cx| {
                s.tree_loading = false;
                match result {
                    Ok(files) => {
                        let mut items = Vec::new();
                        for file in files {
                            inspector_views::insert_tree_path(&mut items, "", &file);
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
        let root = self.workspace_root.to_path_buf();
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
                Ok(files) => self.diff.update(cx, |d, cx| d.set_files(files, cx)),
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

    fn render_preview(&self, cx: &mut Context<Self>) -> Div {
        let t = cx.theme();
        let mut body = div().flex_1().min_h_0().min_w_0().flex().flex_col().gap_2();
        if self.filename.is_empty() {
            return body.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .child("Select a file from Files or Changes to inspect it."),
            );
        }
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_family(t.mono_font_family.to_owned())
                        .text_color(t.muted_foreground)
                        .truncate()
                        .child(self.filename.to_owned()),
                )
                .child(
                    button("back-files", "Files").on_click(cx.listener(|s, _, _, cx| {
                        s.tab = InspectorTab::Files;
                        cx.notify();
                    })),
                ),
        );
        if self.loading {
            return body.child(DiffSkeleton::rows());
        }
        if let Some(e) = &self.error {
            body = body.child(div().text_sm().text_color(t.danger).child(e.to_owned()));
            if !self.source {
                return body;
            }
        }
        body.child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .when(self.has_diff, |mut row| {
                    for (id, mode) in [("Unified", DiffMode::Unified), ("Split", DiffMode::Split)] {
                        let active = !self.source && self.mode == mode;
                        row = row.child(button(id, id).aria_selected(active).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.source = false;
                                this.mode = mode;
                                this.diff.update(cx, |s, cx| s.set_mode(mode, cx));
                                cx.notify()
                            },
                        )))
                    }
                    row.child(
                        button("source", "Source")
                            .aria_selected(self.source)
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.source = true;
                                cx.notify()
                            })),
                    )
                })
                .child(
                    button("wrap", if self.wrap { "Unwrap" } else { "Wrap" })
                        .on_click(cx.listener(|s, _, w, cx| s.toggle_wrap(w, cx))),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .rounded_md()
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .when_else(
                    self.source,
                    |v| {
                        v.child(
                            Editor::new(&self.editor)
                                .readonly(true)
                                .h(relative(1.))
                                .aria_label("File contents"),
                        )
                    },
                    |v| {
                        v.child(
                            Diff::new(&self.diff)
                                .header_visible(false)
                                .syntax_highlight(true)
                                .soft_wrap(self.wrap),
                        )
                    },
                ),
        )
    }
}

impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.tab {
            InspectorTab::Files => inspector_views::files_view(
                &self.tree,
                if self.tree_loading {
                    inspector_views::TreeLoadState::Loading
                } else {
                    inspector_views::TreeLoadState::Ready
                },
                self.tree_error.as_deref(),
                cx,
            ),
            InspectorTab::Changes => inspector_views::changes_view(&self.repo, cx),
            InspectorTab::Preview => self.render_preview(cx).into_any_element(),
        };
        let card = inspector_views::workspace_card(&self.repo, cx);
        let tabs = inspector_views::tabs_bar(self.tab, self.repo.changed_files.len(), cx);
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
            .p_3()
            .gap_3()
            .child(card)
            .child(tabs)
            .child(content)
    }
}
