use crate::actions::Models;
use gpui_kit::{
    component::{ActiveTheme, Icon, IconName, Sizable},
    *,
};
use helix_core::model_hub::HardwareProfile;

#[derive(Default, Debug)]
pub struct TelemetryEntity {
    pub profile: Option<HardwareProfile>,
    pub endpoint: Option<String>,
}

impl TelemetryEntity {
    pub fn power(&self) -> &'static str {
        match &self.profile {
            None => "Checking power",
            Some(hw) if hw.on_battery => "Battery",
            Some(_) => "AC",
        }
    }
}

impl Render for TelemetryEntity {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (line1, line2) = match &self.profile {
            None => ("Detecting local hardware…".to_string(), String::new()),
            Some(hw) => (
                format!("{:.1} GB VRAM · {:.1} GB RAM", hw.vram_gb, hw.ram_gb),
                format!("{} · {:.1} GB free", self.power(), hw.free_disk_gb),
            ),
        };
        div()
            .id("hardware")
            .flex()
            .flex_col()
            .gap_0p5()
            .font_family(t.mono_font_family.clone())
            .font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
            .text_xs()
            .text_color(t.muted_foreground)
            .role(Role::Status)
            .aria_label("Hardware telemetry")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::new(IconName::Cpu).xsmall())
                    .child(div().truncate().child(line1)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::new(IconName::HardDrive).xsmall())
                    .child(div().truncate().child(line2)),
            )
    }
}

pub(crate) struct RuntimeBadge(pub Entity<TelemetryEntity>);

impl Render for RuntimeBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let data = self.0.read(cx);
        let online = data.endpoint.is_some();
        let label = data.endpoint.as_ref().map_or_else(
            || "Local runtime offline".to_string(),
            |s| format!("Local {}", s.trim_start_matches("http://127.0.0.1")),
        );
        div()
            .id("runtime")
            .flex()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .hover(|s| s.bg(t.accent))
            .text_xs()
            .role(Role::Status)
            .aria_label("Runtime connection")
            .on_click(|_, w, cx| {
                w.dispatch_action(Box::new(Models), cx);
            })
            .child(div().size_2().rounded_full().bg(if online {
                t.success
            } else {
                t.muted_foreground
            }))
            .child(
                div()
                    .font_family(t.mono_font_family.clone())
                    .font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
                    .text_color(if online {
                        t.foreground
                    } else {
                        t.muted_foreground
                    })
                    .child(label),
            )
    }
}
impl TelemetryEntity {
    pub(crate) fn poll(rt: tokio::runtime::Handle, cx: &mut Context<Self>) -> Task<()> {
        let target = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            loop {
                let interval = cx
                    .background_executor()
                    .timer(std::time::Duration::from_secs(2));
                let job = rt.spawn(async {
                    tokio::join!(
                        tokio::task::spawn_blocking(|| {
                            helix_core::model_hub::governor::HardwareGovernor::probe().hardware
                        }),
                        helix_core::runtime::sidecar::detect_existing_endpoint()
                    )
                });
                let Ok((Ok(hw), endpoint)) = job.await else {
                    break;
                };
                if target
                    .update(cx, |s, cx| {
                        s.profile = Some(hw);
                        s.endpoint = endpoint;
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
                interval.await;
            }
        })
    }
}
