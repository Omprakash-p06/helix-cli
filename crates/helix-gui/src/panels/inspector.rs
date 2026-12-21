use crate::widgets::{button, skeleton::DiffSkeleton};
use gpui_kit::{
    component::{
        ActiveTheme,
        diff::{Diff, DiffFile, DiffMode, DiffState},
        input::{Editor, EditorState},
    },
    prelude::FluentBuilder,
    *,
};
use std::path::Path;
#[derive(Debug)]
pub struct InspectorPanel {
    focus: FocusHandle,
    pub filename: String,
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
impl Document {
    pub fn load(name: String) -> Result<Self, String> {
        let root = std::env::current_dir().map_err(|e| e.to_string())?;
        let path = Path::new(&name);
        let file = root.join(path).canonicalize().map_err(|e| e.to_string())?;
        if !file.starts_with(&root)
            || !file.is_file()
            || file.metadata().map_err(|e| e.to_string())?.len() > 2_000_000
        {
            return Err("Select a workspace text file under 2 MB.".into());
        }
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let old = gix::discover(&root)
            .ok()
            .and_then(|repo| {
                let relative = file.strip_prefix(repo.workdir()?).ok()?;
                let tree = repo.head_tree().ok()?;
                let entry = tree.lookup_entry_by_path(relative).ok()??;
                let blob = entry.object().ok()?.try_into_blob().ok()?;
                String::from_utf8(blob.data.to_vec()).ok()
            })
            .unwrap_or_default();
        let patch = similar::TextDiff::from_lines(&old, &text)
            .unified_diff()
            .header(&format!("a/{name}"), &format!("b/{name}"))
            .to_string();
        Ok(Self { name, text, patch })
    }
}
impl InspectorPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            filename: String::new(),
            editor: cx.new(|cx| EditorState::new(window, cx)),
            diff: cx.new(|cx| DiffState::new([], cx)),
            wrap: false,
            mode: DiffMode::Unified,
            has_diff: false,
            source: true,
            loading: false,
            error: None,
            request: 0,
        }
    }
    pub fn select(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        self.filename = name.clone();
        self.loading = true;
        self.error = None;
        cx.notify();
        let task = cx.background_spawn(async move { Document::load(name) });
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
        self.filename = doc.name;
        let lang = match Path::new(&self.filename)
            .extension()
            .and_then(|s| s.to_str())
        {
            Some("rs") => "rust",
            Some("diff") => "diff",
            _ => "text",
        };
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
}
impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = div()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(cx.theme().secondary)
            .p_3()
            .gap_2();
        if self.filename.is_empty() {
            return panel.child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("Select a repository file to review its changes."),
            );
        }
        panel = panel.child(div().text_sm().child(self.filename.clone()));
        if self.loading {
            return panel.child(DiffSkeleton::rows());
        }
        if let Some(e) = &self.error {
            panel = panel.child(div().text_color(cx.theme().danger).child(e.clone()));
            if !self.source || self.filename.is_empty() {
                return panel;
            }
        }
        panel
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .when(self.has_diff, |mut row| {
                        for (id, mode) in
                            [("Unified", DiffMode::Unified), ("Split", DiffMode::Split)]
                        {
                            row = row.child(button(id, id).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.source = false;
                                    this.mode = mode;
                                    this.diff.update(cx, |s, cx| s.set_mode(mode, cx));
                                    cx.notify()
                                },
                            )))
                        }
                        row.child(button("source", "Source").on_click(cx.listener(
                            |s, _, _, cx| {
                                s.source = true;
                                cx.notify()
                            },
                        )))
                    })
                    .child(
                        button("wrap", if self.wrap { "Unwrap" } else { "Wrap" })
                            .on_click(cx.listener(|s, _, w, cx| s.toggle_wrap(w, cx))),
                    ),
            )
            .child(div().flex_1().min_h_0().min_w_0().when_else(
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
            ))
    }
}
