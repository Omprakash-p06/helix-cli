use super::*;
impl InspectorPanel {
    pub(super) fn render_preview(&self, cx: &mut Context<Self>) -> AnyElement {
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
