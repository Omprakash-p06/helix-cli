//! Colour and font tokens copied out of the active theme.
//!
//! Cloning the whole `Theme` per render is wasteful, and holding a borrow of
//! `cx` across a `state.update(..)` inside a closure is impossible. Copying the
//! handful of `Hsla` values (they are `Copy`) solves both and keeps every pane
//! reading from semantic roles instead of literals.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla, SharedString};

/// The semantic roles used by the workspace.
#[derive(Debug, Clone)]
pub struct Tokens {
    pub background: Hsla,
    pub foreground: Hsla,
    pub border: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    pub popover: Hsla,
    /// Monospace family for diff and tool output.
    pub mono_font: SharedString,
}

impl Tokens {
    /// Snapshot the roles this shell uses from the active theme.
    pub fn read(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            background: theme.background,
            foreground: theme.foreground,
            border: theme.border,
            muted_foreground: theme.muted_foreground,
            accent: theme.accent,
            success: theme.success,
            danger: theme.danger,
            popover: theme.popover,
            mono_font: theme.mono_font_family.clone(),
        }
    }

    /// A dim accent wash for hover and selection.
    pub fn accent_wash(&self, alpha: f32) -> Hsla {
        self.accent.opacity(alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_wash_keeps_the_accent_hue() {
        let accent = Hsla {
            h: 0.5,
            s: 0.6,
            l: 0.4,
            a: 1.0,
        };
        let tokens = Tokens {
            background: accent,
            foreground: accent,
            border: accent,
            muted_foreground: accent,
            accent,
            success: accent,
            danger: accent,
            popover: accent,
            mono_font: SharedString::from("monospace"),
        };
        let wash = tokens.accent_wash(0.2);
        assert_eq!(wash.h, accent.h);
        assert!(wash.a < accent.a, "the wash must be more transparent");
    }
}
