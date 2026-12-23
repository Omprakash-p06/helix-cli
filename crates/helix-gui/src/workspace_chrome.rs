use crate::{
    actions::*,
    state::telemetry_entity::RuntimeBadge,
    theme::HelixTheme,
    widgets::{button, icon_button},
    workspace::HelixWorkspace,
};
use gpui_kit::{
    component::{
        ActiveTheme, IconName, ThemeMode, WindowExt,
        command::{Command, CommandItem, CommandState},
        dock::DockPlacement,
    },
    *,
};

pub(crate) fn open_palette(w: &mut Window, cx: &mut Context<HelixWorkspace>) {
    let state = cx.new(|cx| CommandState::new(w, cx));
    w.open_dialog(cx, move |dialog, _, _| {
        dialog.title("Workspace commands").child(
            Command::new(&state)
                .aria_label("Workspace commands")
                .placeholder("Find a command")
                .items(
                    [
                        "Open repository",
                        "New thread",
                        "Select local model",
                        "Cycle tools mode",
                        "Select harness",
                        "Cycle web research",
                        "Toggle inspector",
                        "Toggle sidebar",
                        "Wrap lines",
                    ]
                    .map(|label| CommandItem::new().label(label)),
                )
                .on_confirm(|index, w, cx| {
                    w.close_dialog(cx);
                    let action: Box<dyn Action> = match index.row {
                        0 => Box::new(OpenWorkspace),
                        1 => Box::new(NewThread),
                        2 => Box::new(Models),
                        3 => Box::new(Tools),
                        4 => Box::new(Harness),
                        5 => Box::new(Web),
                        6 => Box::new(crate::actions::Inspector),
                        7 => Box::new(Sidebar),
                        _ => Box::new(Wrap),
                    };
                    w.dispatch_action(action, cx);
                }),
        )
    });
}

pub(crate) fn top_bar(
    repo_name: String,
    thread_title: String,
    badge: Entity<RuntimeBadge>,
    cx: &mut Context<HelixWorkspace>,
) -> Div {
    let t = cx.theme();
    div()
        .h_10()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .bg(t.secondary)
        .border_b_1()
        .border_color(t.border)
        .child(
            icon_button("sidebar", IconName::PanelLeft, "Toggle sidebar")
                .on_click(cx.listener(|s, _, w, cx| s.toggle(DockPlacement::Left, w, cx))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .flex_1()
                .min_w_0()
                .child(
                    button("open-repo-top", repo_name)
                        .icon(IconName::FolderOpen)
                        .on_click(cx.listener(|s, _, w, cx| s.open_workspace_dialog(w, cx))),
                )
                .child(div().text_xs().text_color(t.muted_foreground).child("/"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.foreground)
                        .truncate()
                        .child(thread_title),
                ),
        )
        .child(badge)
        .child(
            icon_button("commands", IconName::SquareTerminal, "Commands")
                .on_click(cx.listener(|_, _, w, cx| open_palette(w, cx))),
        )
        .child(
            icon_button(
                "theme",
                if t.is_dark() {
                    IconName::Sun
                } else {
                    IconName::Moon
                },
                if t.is_dark() {
                    "Switch to light mode"
                } else {
                    "Switch to AMOLED dark mode"
                },
            )
            .on_click(|_, _, cx| {
                HelixTheme::apply(
                    if cx.theme().is_dark() {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    },
                    cx,
                )
            }),
        )
        .child(
            icon_button("inspector", IconName::PanelRight, "Toggle inspector")
                .on_click(cx.listener(|s, _, w, cx| s.toggle(DockPlacement::Right, w, cx))),
        )
}
