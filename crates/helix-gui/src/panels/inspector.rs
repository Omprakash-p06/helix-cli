use crate::{
    actions::OpenWorkspace,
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
    Files,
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

#[derive(Debug)]
pub struct Document {
    pub name: String,
    pub text: String,
    pub patch: String,
}

fn scan_repo_files(dir: &Path, root: &Path, left: &mut usize) -> std::io::Result<Vec<String>> {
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

impl Document {
    pub fn load_in(workspace_root: &Path, name: String) -> Result<Self, String> {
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
    pub fn new(
        workspace: &Entity<WorkspaceStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let mut last = SharedString::default();
        cx.observe_in(&tree, window, move |this, tree, w, cx| {
            if let Some(item) = tree.read(cx).selected_item()
                && !item.is_folder()
                && last != item.id
            {
                last = item.id.clone();
                this.select(last.to_string(), w, cx);
            }
        })
        .detach();
        cx.subscribe(
            workspace,
            |this, _, event: &WorkspaceEvent, cx| match event {
                WorkspaceEvent::Switched => {
                    this.filename.clear();
                    this.error = None;
                    this.has_diff = false;
                    this.tab = InspectorTab::Files;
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

    fn reload_tree(&mut self, cx: &mut Context<Self>) {
        self.tree_loading = true;
        self.tree_error = None;
        let root = self.workspace.read(cx).active().root.clone();
        let job = cx.background_spawn(async move { scan_repo_files(&root, &root, &mut 5000) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            if let Err(err) = this.update(cx, |s, cx| {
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

    fn render_workspace_card(&self, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let repo = self.workspace.read(cx).active();
        let changed = repo.changed_files.len();
        let branch: SharedString = if repo.branch.is_empty() {
            "Local folder".into()
        } else {
            repo.branch.clone()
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
                                    .child(repo.monogram.clone()),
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
                                            .child(repo.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.muted_foreground)
                                            .truncate()
                                            .child(branch),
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

    fn render_tabs(&self, changed_count: usize, cx: &mut Context<Self>) -> Div {
        let t = cx.theme();
        let changes_label = if changed_count == 0 {
            "Changes".to_string()
        } else {
            format!("Changes ({changed_count})")
        };
        let mut bar = div()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .rounded_lg()
            .bg(t.muted)
            .border_1()
            .border_color(t.border);
        for (id, label, target) in [
            ("tab-files", "Files".to_string(), InspectorTab::Files),
            ("tab-changes", changes_label, InspectorTab::Changes),
            ("tab-preview", "Preview".to_string(), InspectorTab::Preview),
        ] {
            let active = self.tab == target;
            bar =
                bar.child(
                    div()
                        .flex_1()
                        .rounded_md()
                        .when(active, |d| d.bg(t.popover))
                        .child(button(id, label).w_full().aria_selected(active).on_click(
                            cx.listener(move |s, _, _, cx| {
                                s.tab = target;
                                cx.notify();
                            }),
                        )),
                );
        }
        bar
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "Directory tree depth is tiny and exact in f32"
    )]
    fn render_files(&self, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let tree = Tree::new(&self.tree, |_, entry, selected, _, cx| {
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
            let color = if entry.is_folder() {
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
                        .child(Icon::new(icon).xsmall().text_color(color))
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
                self.tree_loading,
                |v| v.child(FileTreeSkeleton::rows()),
                |v| v.child(div().flex_1().min_h_0().child(tree)),
            )
            .when_some(
                self.tree_error.as_deref().map(ToOwned::to_owned),
                |v, err| v.child(div().text_xs().text_color(muted).child(err)),
            )
            .into_any_element()
    }

    fn render_changes(&self, cx: &mut Context<Self>) -> AnyElement {
        let (accent, muted, success, danger, warning, mono) = {
            let t = cx.theme();
            (
                t.accent,
                t.muted_foreground,
                t.success,
                t.danger,
                t.warning,
                t.mono_font_family.to_owned(),
            )
        };
        let changed = self.workspace.read(cx).active().changed_files.to_vec();
        if changed.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .text_sm()
                .text_color(muted)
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
        for (idx, file) in changed.into_iter().enumerate() {
            let color = match file.status.as_str() {
                "?" | "??" | "A" => success,
                "D" => danger,
                _ => warning,
            };
            let click_path = file.path.to_owned();
            list = list.child(
                div()
                    .id(("change-row", idx))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .hover(move |s| s.bg(accent))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.select(click_path.to_owned(), w, cx);
                    }))
                    .child(
                        div()
                            .w_5()
                            .text_xs()
                            .font_family(mono.to_owned())
                            .text_color(color)
                            .child(file.status),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(file.path),
                    )
                    .when(file.added > 0 || file.removed > 0, |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_family(mono.to_owned())
                                .child(div().text_color(success).child(format!("+{}", file.added)))
                                .child(
                                    div().text_color(danger).child(format!("-{}", file.removed)),
                                ),
                        )
                    }),
            );
        }
        list.into_any_element()
    }

    fn render_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let (muted, danger, border, mono) = {
            let t = cx.theme();
            (
                t.muted_foreground,
                t.danger,
                t.border,
                t.mono_font_family.to_owned(),
            )
        };
        let mut body = div().flex_1().min_h_0().min_w_0().flex().flex_col().gap_2();
        if self.filename.is_empty() {
            return body
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p_4()
                        .text_sm()
                        .text_color(muted)
                        .child("Select a file from Files or Changes to inspect it."),
                )
                .into_any_element();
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
                        .font_family(mono)
                        .text_color(muted)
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
            return body.child(DiffSkeleton::rows()).into_any_element();
        }
        if let Some(e) = &self.error {
            body = body.child(div().text_sm().text_color(danger).child(e.to_owned()));
            if !self.source {
                return body.into_any_element();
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
                .border_color(border)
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
        .into_any_element()
    }
}

impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let changed_count = self.workspace.read(cx).active().changed_files.len();
        let content = match self.tab {
            InspectorTab::Files => self.render_files(cx),
            InspectorTab::Changes => self.render_changes(cx),
            InspectorTab::Preview => self.render_preview(cx),
        };
        let card = self.render_workspace_card(cx);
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
            .p_3()
            .gap_3()
            .child(card)
            .child(tabs)
            .child(content)
    }
}
