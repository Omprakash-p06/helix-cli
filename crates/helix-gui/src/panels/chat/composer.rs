use super::*;
impl Render for ChatPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let jump = Presence::new("jump", !self.auto_scroll)
            .transition(Transition::new(Duration::from_millis(120)))
            .sample(w, cx);
        let (bg, popover, border, warning, muted) = {
            let t = cx.theme();
            (
                t.background,
                t.popover,
                t.border,
                t.warning,
                t.muted_foreground,
            )
        };
        let busy = self.cancel.is_some();
        let history = self.history();
        let mut feed = div()
            .id("feed")
            .test_support()
            .role(Role::List)
            .aria_label("Conversation")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .relative()
            .on_scroll(cx.listener(Self::wheel));

        if history.turns.is_empty() && !busy {
            let repo_name = self.workspace.read(cx).active().name.clone();
            feed = feed.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(muted)
                    .child(format!("Ask anything about {repo_name}…")),
            );
        } else {
            let count = history.turns.len() + usize::from(busy);
            let old = self.scroll.item_count();
            if count != old {
                self.scroll
                    .splice(old.min(count)..old, count.saturating_sub(old));
                if self.auto_scroll {
                    self.scroll.set_follow_mode(FollowMode::Tail);
                }
            }
            let owner = cx.weak_entity();
            let rows = list(self.scroll.clone(), move |index, _, cx| {
                let Some(chat) = owner.upgrade() else {
                    return div().into_any_element();
                };
                let panel = chat.read(cx);
                let history = panel.history();
                let row = div()
                    .w_full()
                    .max_w(crate::theme::spacing(192))
                    .mx_auto()
                    .px_4()
                    .py_2()
                    .min_w_0();
                if index < history.turns.len() {
                    row.child(history.row(index, cx)).into_any_element()
                } else {
                    row.child(panel.stream.clone()).into_any_element()
                }
            })
            .flex_1()
            .min_h_0()
            .w_full();
            feed = feed.child(
                div()
                    .id("messages-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(rows)
                    .vertical_scrollbar(&self.scroll),
            );
        }
        if jump.should_render() {
            feed = feed.child(
                div()
                    .absolute()
                    .bottom_3()
                    .right_4()
                    .opacity(jump.progress)
                    .child(
                        Button::new("jump-live")
                            .outline()
                            .small()
                            .icon(IconName::ArrowDown)
                            .label("Jump to live")
                            .on_click(cx.listener(|s, _, _, cx| s.jump(cx))),
                    ),
            )
        }
        let composer = div()
            .w_full()
            .max_w(crate::theme::spacing(192))
            .mx_auto()
            .px_4()
            .pb_3()
            .child(
                div()
                    .id("composer")
                    .key_context("Composer")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded_xl()
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .on_action(cx.listener(|s, _: &SendPrompt, w, cx| s.submit(w, cx)))
                    .child(
                        Textarea::new(&self.input)
                            .appearance(false)
                            .aria_label("Message Helix"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .items_center()
                            .pt_1()
                            .child(model_tray::pill(self, cx))
                            .child(
                                button("tools-mode", self.tools.label())
                                    .on_click(cx.listener(|s, _, _, cx| s.cycle_tools(cx))),
                            )
                            .child(
                                button("web", format!("Web · {:?}", self.web))
                                    .icon(IconName::Globe)
                                    .on_click(cx.listener(|s, _, _, cx| s.cycle(cx))),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("send")
                                    .accessibility_label(if busy {
                                        "Stop response"
                                    } else {
                                        "Send message"
                                    })
                                    .icon(if busy {
                                        IconName::Square
                                    } else {
                                        IconName::ArrowUp
                                    })
                                    .rounded(ButtonRounded::Size(px(999.)))
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        if s.cancel.is_some() {
                                            s.abort()
                                        } else {
                                            s.submit(w, cx)
                                        }
                                    })),
                            ),
                    ),
            );
        div()
            .id("chat")
            .key_context(if busy { "Streaming" } else { "Chat" })
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .bg(bg)
            .text_sm()
            .line_height(relative(1.55))
            .on_action(cx.listener(|s, _: &Abort, _, _| s.abort()))
            .child(feed)
            .when(!self.cards.is_empty(), |v| {
                v.child(
                    div()
                        .id("tools")
                        .w_full()
                        .max_w(crate::theme::spacing(192))
                        .mx_auto()
                        .px_4()
                        .max_h(relative(0.4))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .children(self.cards.iter().cloned()),
                )
            })
            .when(!self.status.is_empty(), |v| {
                v.child(
                    div()
                        .w_full()
                        .max_w(crate::theme::spacing(192))
                        .mx_auto()
                        .px_4()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(warning)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(self.status.to_owned()),
                )
            })
            .child(composer)
    }
}
