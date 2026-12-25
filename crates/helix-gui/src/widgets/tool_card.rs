use crate::{
    actions::{Approve, Deny},
    panels::inspector::InspectorPanel,
    widgets::button,
};
use gpui_kit::{
    component::{ActiveTheme, button::ButtonVariants},
    prelude::FluentBuilder,
    *,
};
use helix_core::{
    security::policy::{RiskLevel, tool_risk_level},
    types::PermissionResponse,
};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
#[derive(Debug, PartialEq)]
pub enum ToolState {
    PendingApproval,
    Running,
    Completed,
    Failed,
    Denied,
}
#[derive(Debug)]
pub struct ToolCard {
    pub state: ToolState,
    pub name: String,
    pub target: String,
    pub snapshot: Option<String>,
    pub focus: FocusHandle,
    pub output: String,
    args: serde_json::Value,
    decision: Option<oneshot::Sender<PermissionResponse>>,
    cancel: CancellationToken,
    started: Instant,
    elapsed: Duration,
    inspect: bool,
    inspector: Entity<InspectorPanel>,
}
#[derive(Debug)]
pub struct Request {
    pub name: String,
    pub args: serde_json::Value,
    pub snapshot: Option<String>,
    pub response: oneshot::Sender<PermissionResponse>,
    pub cancel: CancellationToken,
}
impl ToolCard {
    pub fn new(req: Request, inspector: Entity<InspectorPanel>, cx: &mut Context<Self>) -> Self {
        let target = req.args["absolutePath"]
            .as_str()
            .or(req.args["path"].as_str())
            .or(req.args["filename"].as_str())
            .unwrap_or_default()
            .to_owned();
        Self {
            state: ToolState::PendingApproval,
            name: req.name,
            target,
            snapshot: req.snapshot,
            focus: cx.focus_handle().tab_stop(true),
            output: String::new(),
            args: req.args,
            decision: Some(req.response),
            cancel: req.cancel,
            started: Instant::now(),
            elapsed: Duration::ZERO,
            inspect: false,
            inspector,
        }
    }
    pub fn decide(&mut self, response: PermissionResponse, cx: &mut Context<Self>) {
        if let Some(tx) = self.decision.take() {
            self.state = if self.cancel.is_cancelled()
                || tx.send(response.clone()).is_err()
                || response == PermissionResponse::Deny
            {
                ToolState::Denied
            } else {
                ToolState::Running
            };
            self.started = Instant::now();
            if self.state == ToolState::Running {
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(80))
                            .await;
                        if !matches!(
                            this.update(cx, |s, cx| {
                                cx.notify();
                                s.state == ToolState::Running
                            }),
                            Ok(true)
                        ) {
                            break;
                        }
                    }
                })
                .detach()
            }
            cx.notify()
        }
    }
    pub fn complete(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        self.elapsed = self.started.elapsed();
        let success = result.is_ok();
        self.output = result.unwrap_or_else(|e| e);
        if self.state != ToolState::Denied {
            self.state = if success {
                ToolState::Completed
            } else {
                ToolState::Failed
            }
        }
        cx.notify()
    }
}
impl Render for ToolCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let color = match self.state {
            ToolState::PendingApproval => t.warning,
            ToolState::Running => t.primary,
            ToolState::Completed => t.success,
            _ => t.danger,
        };
        let mut card = div()
            .id("tool-card")
            .key_context("Approval")
            .track_focus(&self.focus)
            .role(Role::Group)
            .aria_label(format!("Tool request {}", self.name))
            .flex()
            .flex_col()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(if self.state == ToolState::Completed {
                t.border
            } else {
                color
            })
            .focus(|s| s.border_color(t.primary));
        if self.state == ToolState::Completed {
            let target = self.target.clone();
            return card.child(
                div()
                    .flex()
                    .h(px(28.))
                    .items_center()
                    .px_2()
                    .gap_2()
                    .child(div().text_color(color).child("✓"))
                    .child(format!("{} · {} ms", self.name, self.elapsed.as_millis()))
                    .when(self.name == "read_file" && !target.is_empty(), |v| {
                        v.child(button("diff", "View Diff").on_click(cx.listener(
                            move |s, _, w, cx| {
                                s.inspector
                                    .update(cx, |i, cx| i.select(target.clone(), w, cx));
                                w.dispatch_action(Box::new(crate::actions::RevealInspector), cx)
                            },
                        )))
                    }),
            );
        }
        card = card.p_2().child(format!("{} · {}", self.name, self.target));
        match self.state {
            ToolState::PendingApproval => {
                let risk = tool_risk_level(&self.name);
                let approve = button("approve", "Approve (Enter)")
                    .accessibility_label(format!("Approve {} {}", self.name, self.target));
                let approve = if matches!(risk, RiskLevel::High | RiskLevel::Critical) {
                    approve.danger()
                } else {
                    approve.primary()
                };
                card = card
                    .on_action(
                        cx.listener(|s, _: &Approve, _, cx| {
                            s.decide(PermissionResponse::Allow, cx)
                        }),
                    )
                    .on_action(
                        cx.listener(|s, _: &Deny, _, cx| s.decide(PermissionResponse::Deny, cx)),
                    )
                    .child(div().text_color(color).child("⚠ Approval required"))
                    .when_some(self.snapshot.clone(), |v, id| {
                        v.child(format!("Snapshot: {id}"))
                    })
                    .child(
                        div().font_family(t.mono_font_family.clone()).child(
                            self.args["content"]
                                .as_str()
                                .unwrap_or_default()
                                .lines()
                                .take(4)
                                .collect::<Vec<_>>()
                                .join("\n"),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(approve.on_click(
                                cx.listener(|s, _, _, cx| s.decide(PermissionResponse::Allow, cx)),
                            ))
                            .child(button("deny", "Deny (Esc)").on_click(
                                cx.listener(|s, _, _, cx| s.decide(PermissionResponse::Deny, cx)),
                            )),
                    )
            }
            ToolState::Running => {
                let elapsed = self.started.elapsed();
                let frame = usize::try_from(elapsed.as_millis() / 80 % 8).unwrap_or_default();
                card = card
                    .border_l_2()
                    .child(format!(
                        "{} Running {} · {:.1}s",
                        ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"][frame],
                        self.name,
                        elapsed.as_secs_f32()
                    ))
                    .child(
                        self.output
                            .lines()
                            .rev()
                            .take(3)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                    .child(
                        button("cancel", "Cancel")
                            .on_click(cx.listener(|s, _, _, _| s.cancel.cancel())),
                    )
            }
            _ => {
                card = card.child(div().text_color(color).child(
                    if self.state == ToolState::Denied {
                        "Denied by user".into()
                    } else {
                        format!(
                            "{} failed · {}",
                            self.name,
                            self.output.lines().take(2).collect::<Vec<_>>().join(" ")
                        )
                    },
                ))
            }
        }
        card.child(
            button("json", "Inspect JSON").on_click(cx.listener(|s, _, _, cx| {
                s.inspect = !s.inspect;
                cx.notify()
            })),
        )
        .when(self.inspect, |v| v.child(format!("{:#}", self.args)))
    }
}
