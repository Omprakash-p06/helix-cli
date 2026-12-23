use crate::{
    actions::{Models, NewThread, OpenWorkspace, Palette},
    panels::chat::ChatPanel,
    state::workspace_store::WorkspaceRepo,
    widgets::{button, icon_button},
};
use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement,
    },
    prelude::FluentBuilder,
    *,
};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum SidebarEvent {
    SelectRepo(PathBuf),
    SelectThread { repo: PathBuf, index: usize },
    NewThread(PathBuf),
}

#[derive(Debug)]
pub struct SidebarPanel {
    focus: FocusHandle,
    search: Entity<InputState>,
    chat: Entity<ChatPanel>,
    pub repos: Vec<Arc<WorkspaceRepo>>,
    pub active_root: PathBuf,
    pub renders: usize,
}
panel!(SidebarPanel, "helix-sidebar", "Workspaces");
impl EventEmitter<SidebarEvent> for SidebarPanel {}

impl SidebarPanel {
    pub fn new(
        chat: Entity<ChatPanel>,
        repos: Vec<Arc<WorkspaceRepo>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Search threads…"));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let active_root = chat.read(cx).repo.root.to_path_buf();
        Self {
            focus: cx.focus_handle(),
            search,
            chat,
            repos,
            active_root,
            renders: 0,
        }
    }

    pub fn set_repos(
        &mut self,
        repos: Vec<Arc<WorkspaceRepo>>,
        active_root: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.repos = repos;
        self.active_root = active_root;
        cx.notify();
    }
}

impl Render for SidebarPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let t = cx.theme();
        let query = self.search.read(cx).value().trim().to_ascii_lowercase();
        let chat_ref = self.chat.read(cx);

        let header = div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2()
                    .h_7()
                    .rounded_md()
                    .bg(t.popover)
                    .border_1()
                    .border_color(t.border)
                    .child(
                        Icon::new(IconName::Search)
                            .xsmall()
                            .text_color(t.muted_foreground),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.search)
                                .appearance(false)
                                .aria_label("Search threads"),
                        ),
                    ),
            )
            .child(
                icon_button("open-repo-btn", IconName::FolderOpen, "Open repository").on_click(
                    |_, w, cx| {
                        w.dispatch_action(Box::new(OpenWorkspace), cx);
                    },
                ),
            )
            .child(
                icon_button("new-thread-btn", IconName::Plus, "New thread").on_click(|_, w, cx| {
                    w.dispatch_action(Box::new(NewThread), cx);
                }),
            );

        let mut list = div()
            .id("workspaces-list")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scrollbar();

        for (repo_idx, repo) in self.repos.iter().enumerate() {
            let is_active_repo = repo.root == self.active_root;
            let threads = chat_ref.thread_summaries_for(&repo.root);
            let repo_matches = query.is_empty() || repo.name.to_ascii_lowercase().contains(&query);
            let visible_threads: Vec<_> = threads
                .into_iter()
                .filter(|(_, title, _, _)| {
                    query.is_empty() || repo_matches || title.to_ascii_lowercase().contains(&query)
                })
                .collect();
            if !query.is_empty() && !repo_matches && visible_threads.is_empty() {
                continue;
            }
            let repo_root_click = repo.root.to_path_buf();
            let repo_root_new = repo.root.to_path_buf();

            let mut group = div().flex().flex_col().gap_1().child(
                div()
                    .id(("repo-header", repo_idx))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(is_active_repo, |d| d.bg(t.muted))
                    .hover(|s| s.bg(t.accent))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SidebarEvent::SelectRepo(repo_root_click.to_path_buf()));
                    }))
                    .child(
                        div()
                            .size_5()
                            .rounded_sm()
                            .bg(t.popover)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_active_repo {
                                t.foreground
                            } else {
                                t.muted_foreground
                            })
                            .child(repo.monogram.to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_active_repo {
                                t.foreground
                            } else {
                                t.muted_foreground
                            })
                            .truncate()
                            .child(repo.name.to_owned()),
                    )
                    .when(!repo.branch.is_empty(), |row| {
                        row.child(
                            div()
                                .max_w_20()
                                .text_xs()
                                .font_family(t.mono_font_family.to_owned())
                                .text_color(t.muted_foreground)
                                .truncate()
                                .child(repo.branch.to_owned()),
                        )
                    })
                    .child(
                        icon_button(("repo-new", repo_idx), IconName::Plus, "New thread in repo")
                            .xsmall()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SidebarEvent::NewThread(repo_root_new.to_path_buf()));
                            })),
                    ),
            );

            for (session_idx, title, age, selected) in visible_threads {
                let target_root = repo.root.to_path_buf();
                group = group.child(
                    div()
                        .id(("thread", session_idx))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .when(selected && is_active_repo, |d| d.bg(t.accent))
                        .hover(|s| s.bg(t.accent))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SidebarEvent::SelectThread {
                                repo: target_root.to_path_buf(),
                                index: session_idx,
                            });
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(if selected && is_active_repo {
                                    t.foreground
                                } else {
                                    t.muted_foreground
                                })
                                .truncate()
                                .child(title),
                        )
                        .child(div().text_xs().text_color(t.muted_foreground).child(age)),
                );
            }
            list = list.child(group);
        }

        let footer = div()
            .border_t_1()
            .border_color(t.border)
            .pt_2p5()
            .flex()
            .flex_col()
            .gap_2()
            .child(Entity::clone(&chat_ref.telemetry))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        button("sidebar-models", "Models")
                            .icon(IconName::Bot)
                            .flex_1()
                            .on_click(|_, w, cx| {
                                w.dispatch_action(Box::new(Models), cx);
                            }),
                    )
                    .child(
                        icon_button("sidebar-palette", IconName::SquareTerminal, "Commands")
                            .on_click(|_, w, cx| {
                                w.dispatch_action(Box::new(Palette), cx);
                            }),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(t.secondary)
            .border_r_1()
            .border_color(t.border)
            .p_3()
            .gap_3()
            .child(header)
            .child(list)
            .child(footer)
    }
}
