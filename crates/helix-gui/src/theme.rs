pub fn spacing(steps: u16) -> gpui_kit::Rems {
    gpui_kit::rems(f32::from(steps) * 0.25)
}
use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeMode},
    px, rgb,
};

/// Application theme entry point for the Helix desktop shell.
#[derive(Debug)]
pub struct HelixTheme;

#[derive(Clone, Copy, Debug)]
struct Palette {
    background: Hsla,
    surface: Hsla,
    popover: Hsla,
    border: Hsla,
    foreground: Hsla,
    muted_text: Hsla,
    accent: Hsla,
    accent_text: Hsla,
    primary: Hsla,
    primary_hover: Hsla,
    primary_active: Hsla,
    primary_text: Hsla,
    muted: Hsla,
    skeleton: Hsla,
    selection: Hsla,
    success: Hsla,
    warning: Hsla,
    danger: Hsla,
    info: Hsla,
    link: Hsla,
    scrollbar_thumb: Hsla,
}

impl Palette {
    fn from_mode(mode: ThemeMode) -> Self {
        let c = |v: u32| Hsla::from(rgb(v));
        if mode == ThemeMode::Dark {
            Self {
                background: c(0x000000),
                surface: c(0x09090B),
                popover: c(0x111216),
                border: c(0x1E2028),
                foreground: c(0xF4F4F5),
                muted_text: c(0x8E929B),
                accent: c(0x181A20),
                accent_text: c(0xF4F4F5),
                primary: c(0x3B82F6),
                primary_hover: c(0x60A5FA),
                primary_active: c(0x2563EB),
                primary_text: c(0xFFFFFF),
                muted: c(0x13151B),
                skeleton: c(0x161820),
                selection: c(0x172554),
                success: c(0x34D399),
                warning: c(0xFBBF24),
                danger: c(0xF87171),
                info: c(0x60A5FA),
                link: c(0x60A5FA),
                scrollbar_thumb: c(0x272A34),
            }
        } else {
            Self {
                background: c(0xFFFFFF),
                surface: c(0xF7F8FA),
                popover: c(0xFFFFFF),
                border: c(0xE1E5EC),
                foreground: c(0x0F172A),
                muted_text: c(0x64748B),
                accent: c(0xE8EDF4),
                accent_text: c(0x0F172A),
                primary: c(0x2563EB),
                primary_hover: c(0x3B82F6),
                primary_active: c(0x1D4ED8),
                primary_text: c(0xFFFFFF),
                muted: c(0xF1F3F7),
                skeleton: c(0xE8EBF1),
                selection: c(0xDBEAFE),
                success: c(0x059669),
                warning: c(0xB45309),
                danger: c(0xDC2626),
                info: c(0x2563EB),
                link: c(0x2563EB),
                scrollbar_thumb: c(0xC2C9D4),
            }
        }
    }
}

/// Apply the default true-black AMOLED dark theme.
pub fn apply_helix_dark(cx: &mut App) {
    HelixTheme::apply(ThemeMode::Dark, cx)
}

impl HelixTheme {
    pub fn apply(mode: ThemeMode, cx: &mut App) {
        Theme::change(mode, None, cx);
        let dark = mode == ThemeMode::Dark;
        let p = Palette::from_mode(mode);
        let on_status = if dark { p.background } else { p.popover };
        Theme::update(cx, |theme| {
            theme.font_family = "Inter".into();
            theme.font_size = px(14.0);
            theme.mono_font_family = "JetBrains Mono".into();
            theme.mono_font_size = px(13.0);
            theme.radius = px(8.0);
            let t = &mut theme.colors;
            t.background = p.background;
            t.foreground = p.foreground;
            t.secondary = p.surface;
            t.secondary_foreground = p.foreground;
            t.secondary_hover = if dark { p.accent } else { p.muted };
            t.secondary_active = if dark { p.border } else { p.skeleton };
            t.popover = p.popover;
            t.popover_foreground = p.foreground;
            t.overlay = p.popover;
            t.border = p.border;
            t.input = p.border;
            t.window_border = p.border;
            t.muted = p.muted;
            t.muted_foreground = p.muted_text;
            t.accent = p.accent;
            t.accent_foreground = p.accent_text;
            t.primary = p.primary;
            t.primary_hover = p.primary_hover;
            t.primary_active = p.primary_active;
            t.primary_foreground = p.primary_text;
            t.ring = p.primary.opacity(0.55);
            t.caret = p.link;
            t.selection = p.selection;
            t.success = p.success;
            t.success_foreground = on_status;
            t.warning = p.warning;
            t.warning_foreground = on_status;
            t.danger = p.danger;
            t.danger_foreground = on_status;
            t.info = p.info;
            t.info_foreground = on_status;
            t.link = p.link;
            t.link_hover = p.primary_hover;
            t.link_active = p.primary_active;
            t.progress_bar = p.primary;
            t.skeleton = p.skeleton;
            t.scrollbar = Hsla::transparent_black();
            t.scrollbar_thumb = p.scrollbar_thumb;
            t.scrollbar_thumb_hover = p.scrollbar_thumb;
            t.button = p.accent;
            t.button_foreground = p.foreground;
            t.button_hover = if dark { p.accent } else { p.skeleton };
            t.button_active = p.border;
            t.button_primary = p.primary;
            t.button_primary_hover = p.primary_hover;
            t.button_primary_active = p.primary_active;
            t.button_primary_foreground = p.primary_text;
            t.button_secondary = p.surface;
            t.button_secondary_hover = p.accent;
            t.button_secondary_active = p.border;
            t.button_secondary_foreground = p.foreground;
            t.button_danger = p.danger;
            t.button_danger_hover = p.danger.opacity(0.85);
            t.button_danger_active = p.danger.opacity(0.7);
            t.button_danger_foreground = on_status;
            t.list = p.surface;
            t.list_even = p.surface;
            t.list_head = p.surface;
            t.list_hover = p.accent;
            t.list_active = p.accent;
            t.list_active_border = p.primary.opacity(0.5);
            t.list_highlight_foreground = p.primary;
            t.tab = p.background;
            t.tab_active = p.surface;
            t.tab_active_foreground = p.foreground;
            t.tab_bar = p.surface;
            t.tab_foreground = p.muted_text;
            t.drag_border = p.primary;
            t.drop_target = p.primary.opacity(0.2);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_mode_is_true_black_amoled() {
        let palette = Palette::from_mode(ThemeMode::Dark);
        assert_eq!(palette.background, Hsla::from(rgb(0x000000)));
        assert_eq!(palette.surface, Hsla::from(rgb(0x09090B)));
        assert!(palette.background.l < 0.01);
    }

    #[test]
    fn inline_code_surface_keeps_text_readable() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let p = Palette::from_mode(mode);
            if mode == ThemeMode::Dark {
                assert!(p.accent.l < 0.25);
            } else {
                assert!(p.accent.l > 0.85);
            }
            let contrast =
                (p.accent_text.l - p.accent.l).abs() / (p.accent_text.l.max(p.accent.l) + 0.05);
            assert!(contrast > 0.45);
        }
    }
}
