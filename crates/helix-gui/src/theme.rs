use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeMode},
    px, rgb,
};

/// Application theme entry point for the Helix desktop shell.
#[derive(Debug)]
pub struct HelixTheme;

/// Semantic palette resolved from the selected mode.
#[derive(Clone, Copy, Debug)]
struct Palette {
    background: Hsla,
    panel: Hsla,
    elevated: Hsla,
    border: Hsla,
    text: Hsla,
    muted_text: Hsla,
    /// Subdued hover / inline-code surface. Foreground stays crisp in both modes.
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
    caret: Hsla,
    scrollbar: Hsla,
    scrollbar_thumb: Hsla,
}

impl Palette {
    fn from_mode(mode: ThemeMode) -> Self {
        let c = |v: u32| Hsla::from(rgb(v));
        if mode == ThemeMode::Dark {
            // T3 Code-inspired true-black AMOLED palette:
            // #000000 canvas, #09090B sidebars, #111216 elevated cards/composer,
            // #1E2028 crisp hairlines, #181A20 subdued inline-code pills.
            Self {
                background: c(0x000000),
                panel: c(0x09090B),
                elevated: c(0x111216),
                border: c(0x1E2028),
                text: c(0xF4F4F5),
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
                caret: c(0x60A5FA),
                scrollbar: c(0x00000000),
                scrollbar_thumb: c(0x272A34),
            }
        } else {
            Self {
                background: c(0xFFFFFF),
                panel: c(0xF7F8FA),
                elevated: c(0xFFFFFF),
                border: c(0xE1E5EC),
                text: c(0x0F172A),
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
                caret: c(0x2563EB),
                scrollbar: c(0xF7F8FA00),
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
        Theme::update(cx, |theme| {
            theme.font_family = "Inter".into();
            theme.font_size = px(14.0);
            theme.mono_font_family = "JetBrains Mono".into();
            theme.mono_font_size = px(13.0);
            theme.radius = px(8.0);
            let t = &mut theme.colors;
            t.background = if dark && std::env::var_os("WAYLAND_DISPLAY").is_some() {
                p.background.opacity(0.94)
            } else {
                p.background
            };
            t.foreground = p.text;
            t.secondary = p.panel;
            t.secondary_foreground = p.text;
            t.secondary_hover = if dark { p.accent } else { p.muted };
            t.secondary_active = if dark { p.border } else { p.skeleton };
            t.popover = p.elevated;
            t.popover_foreground = p.text;
            t.overlay = p.elevated;
            t.border = p.border;
            t.input = p.border;
            t.muted = p.muted;
            t.muted_foreground = p.muted_text;
            // `accent` paints inline code and list/menu hover surfaces. Keep it
            // subdued so light inline-code text stays readable on AMOLED.
            t.accent = p.accent;
            t.accent_foreground = p.accent_text;
            t.primary = p.primary;
            t.primary_hover = p.primary_hover;
            t.primary_active = p.primary_active;
            t.primary_foreground = p.primary_text;
            t.ring = p.primary.opacity(0.55);
            t.caret = p.caret;
            t.selection = p.selection;
            t.success = p.success;
            t.success_hover = p.success.opacity(0.85);
            t.success_active = p.success.opacity(0.7);
            t.success_foreground = if dark { p.background } else { p.elevated };
            t.warning = p.warning;
            t.warning_hover = p.warning.opacity(0.85);
            t.warning_active = p.warning.opacity(0.7);
            t.warning_foreground = if dark { p.background } else { p.elevated };
            t.danger = p.danger;
            t.danger_hover = p.danger.opacity(0.85);
            t.danger_active = p.danger.opacity(0.7);
            t.danger_foreground = if dark { p.background } else { p.elevated };
            t.info = p.info;
            t.info_hover = p.info.opacity(0.85);
            t.info_active = p.info.opacity(0.7);
            t.info_foreground = if dark { p.background } else { p.elevated };
            t.link = p.link;
            t.link_hover = p.primary_hover;
            t.link_active = p.primary_active;
            t.progress_bar = p.primary;
            t.skeleton = p.skeleton;
            t.scrollbar = p.scrollbar;
            t.scrollbar_thumb = p.scrollbar_thumb;
            t.scrollbar_thumb_hover = p.scrollbar_thumb.opacity(1.0);
            t.button = p.accent;
            t.button_foreground = p.text;
            t.button_hover = if dark { p.accent } else { p.skeleton };
            t.button_active = p.border;
            t.button_primary = p.primary;
            t.button_primary_hover = p.primary_hover;
            t.button_primary_active = p.primary_active;
            t.button_primary_foreground = p.primary_text;
            t.button_secondary = p.panel;
            t.button_secondary_hover = p.accent;
            t.button_secondary_active = p.border;
            t.button_secondary_foreground = p.text;
            t.button_danger = p.danger;
            t.button_danger_hover = p.danger.opacity(0.85);
            t.button_danger_active = p.danger.opacity(0.7);
            t.button_danger_foreground = t.danger_foreground;
            t.button_success = p.success;
            t.button_success_hover = p.success.opacity(0.85);
            t.button_success_active = p.success.opacity(0.7);
            t.button_success_foreground = t.success_foreground;
            t.button_warning = p.warning;
            t.button_warning_hover = p.warning.opacity(0.85);
            t.button_warning_active = p.warning.opacity(0.7);
            t.button_warning_foreground = t.warning_foreground;
            t.button_info = p.info;
            t.button_info_hover = p.info.opacity(0.85);
            t.button_info_active = p.info.opacity(0.7);
            t.button_info_foreground = t.info_foreground;
            t.list = p.panel;
            t.list_even = p.panel;
            t.list_head = p.panel;
            t.list_hover = p.accent;
            t.list_active = p.accent;
            t.list_active_border = p.primary.opacity(0.5);
            t.list_highlight_foreground = p.primary;
            t.sidebar = p.panel;
            t.sidebar_foreground = p.text;
            t.sidebar_border = p.border;
            t.sidebar_accent = p.accent;
            t.sidebar_accent_foreground = p.text;
            t.sidebar_primary = p.primary;
            t.sidebar_primary_foreground = p.primary_text;
            t.tab = p.background;
            t.tab_active = p.panel;
            t.tab_active_foreground = p.text;
            t.tab_bar = p.panel;
            t.tab_bar_segmented = p.muted;
            t.tab_foreground = p.muted_text;
            t.title_bar = p.panel;
            t.title_bar_border = p.border;
            t.status_bar = p.panel;
            t.status_bar_border = p.border;
            t.accordion = p.panel;
            t.group_box = p.elevated;
            t.group_box_foreground = p.text;
            t.description_list_label = p.panel;
            t.description_list_label_foreground = p.muted_text;
            t.drag_border = p.primary;
            t.drop_target = p.primary.opacity(0.2);
            t.window_border = p.border;
            t.table = p.panel;
            t.table_even = p.panel;
            t.table_head = p.muted;
            t.table_head_foreground = p.muted_text;
            t.table_foot = p.panel;
            t.table_foot_foreground = p.muted_text;
            t.table_hover = p.accent;
            t.table_active = p.accent;
            t.table_active_border = p.primary.opacity(0.5);
            t.table_row_border = p.border;
            t.switch = p.border;
            t.switch_thumb = p.text;
            t.slider_bar = p.border;
            t.slider_thumb = p.primary;
            t.chart_grid = p.border;
            t.chart_1 = p.primary;
            t.chart_2 = p.info;
            t.chart_3 = p.success;
            t.chart_4 = p.warning;
            t.chart_5 = p.danger;
            t.chart_bullish = p.success;
            t.chart_bearish = p.danger;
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
        assert_eq!(palette.panel, Hsla::from(rgb(0x09090B)));
        assert!(palette.background.l < 0.01);
    }

    #[test]
    fn inline_code_surface_keeps_text_readable() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let p = Palette::from_mode(mode);
            if mode == ThemeMode::Dark {
                assert!(
                    p.accent.l < 0.25,
                    "AMOLED inline-code surface must stay dark"
                );
            } else {
                assert!(
                    p.accent.l > 0.85,
                    "Light inline-code surface must stay light"
                );
            }
            let contrast = if p.accent_text.l > p.accent.l {
                (p.accent_text.l - p.accent.l) / (p.accent_text.l + 0.05)
            } else {
                (p.accent.l - p.accent_text.l) / (p.accent.l + 0.05)
            };
            assert!(contrast > 0.45, "inline code needs readable contrast");
        }
    }
}
