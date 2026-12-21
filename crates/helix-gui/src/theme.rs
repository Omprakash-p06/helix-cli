use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeMode},
    px, rgb,
};
#[derive(Debug)]
pub struct HelixTheme;
pub fn apply_helix_dark(cx: &mut App) {
    HelixTheme::apply(ThemeMode::Dark, cx)
}
impl HelixTheme {
    pub fn apply(mode: ThemeMode, cx: &mut App) {
        Theme::change(mode, None, cx);
        let dark = mode == ThemeMode::Dark;
        let palette = if dark {
            [
                0x0B0D11, 0x12161E, 0x161B26, 0x232A38, 0xE6EDF3, 0x7D889B, 0x38BDF8, 0x34D399,
                0xFBBF24, 0xF87171,
            ]
        } else {
            [
                0xF7F8FA, 0xFFFFFF, 0xFFFFFF, 0xE2E6EE, 0x111827, 0x64748B, 0x0284C7, 0x059669,
                0xD97706, 0xDC2626,
            ]
        };
        let [
            base,
            panel,
            overlay,
            border,
            text,
            muted,
            accent,
            success,
            warning,
            danger,
        ] = palette.map(|v| Hsla::from(rgb(v)));
        Theme::update(cx, |theme| {
            theme.font_family = "Inter".into();
            theme.font_size = px(13.5);
            theme.mono_font_family = "JetBrains Mono".into();
            theme.mono_font_size = px(12.5);
            let t = &mut theme.colors;
            t.background = if dark && std::env::var_os("WAYLAND_DISPLAY").is_some() {
                base.opacity(0.94)
            } else {
                base
            };
            t.secondary = panel;
            t.popover = overlay;
            t.border = border;
            t.foreground = text;
            t.muted_foreground = muted;
            t.primary = accent;
            t.accent = accent;
            t.success = success;
            t.warning = warning;
            t.danger = danger;
            t.ring = accent;
            t.primary_foreground = if dark { base } else { panel };
            t.popover_foreground = text;
            t.secondary_foreground = text;
        });
    }
}
