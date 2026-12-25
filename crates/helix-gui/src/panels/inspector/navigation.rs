use super::*;
impl InspectorPanel {
    pub(super) fn render_tabs(&self, changed_count: usize, cx: &mut Context<Self>) -> Div {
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
    pub(super) fn render_files(&self, cx: &Context<Self>) -> AnyElement {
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

    pub(super) fn render_changes(&self, cx: &mut Context<Self>) -> AnyElement {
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
}
