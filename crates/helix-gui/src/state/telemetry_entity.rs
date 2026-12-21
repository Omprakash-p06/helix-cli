use gpui_kit::{component::ActiveTheme, *};
use helix_core::model_hub::HardwareProfile;
#[derive(Default, Debug)]
pub struct TelemetryEntity {
    pub profile: Option<HardwareProfile>,
    pub endpoint: Option<String>,
    pub speed: Option<f64>,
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
        div()
            .id("hardware")
            .font_family(t.mono_font_family.clone())
            .text_size(px(12.5))
            .line_height(relative(1.45))
            .text_color(t.muted_foreground)
            .role(Role::Status)
            .aria_label("Hardware telemetry")
            .child(self.profile.as_ref().map_or_else(
                || "Checking hardware".into(),
                |hw| {
                    format!(
                        "{:.1} GB VRAM · {:.1} GB RAM\n{} · {:.1} GB free",
                        hw.vram_gb,
                        hw.ram_gb,
                        self.power(),
                        hw.free_disk_gb
                    )
                },
            ))
    }
}
pub(crate) struct RuntimeBadge(pub Entity<TelemetryEntity>);
impl Render for RuntimeBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.0.read(cx);
        let speed = data
            .speed
            .map(|v| format!(" · {v:.1} t/s"))
            .unwrap_or_default();
        div()
            .id("runtime")
            .text_sm()
            .role(Role::Status)
            .aria_label("Runtime connection")
            .text_color(if data.endpoint.is_some() {
                cx.theme().success
            } else {
                cx.theme().muted_foreground
            })
            .child(data.endpoint.as_ref().map_or_else(
                || "Runtime offline".to_string(),
                |s| format!("● {}{speed}", s.trim_start_matches("http://127.0.0.1")),
            ))
    }
}
