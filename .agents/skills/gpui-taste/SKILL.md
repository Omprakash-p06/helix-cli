---
name: gpui-taste
description: "Enforce desktop-native design taste for crates/helix-gui. Read this before writing or modifying any GPUI/gpui-kit view, theme, layout, or interaction in helix-cli. Distilled from longbridge/gpui-kit Design Guides and zed-industries/gpui patterns."
---

# GPUI Taste — `crates/helix-gui`

Read this before writing or changing any UI code in `crates/helix-gui`. These are hard rules: a view that violates them is not finished. This skill applies to the desktop app only; it does not license changes to `helix-core` or the CLI/TUI.

## 1. Desktop before web convention

- Keyboard-first navigation: every action reachable by key, with visible focus and documented shortcuts.
- Dense, scannable data views. Show real repository, model, and tool data — not placeholder cards.
- Resizable regions use `ResizableState`; never hard-code fixed panels that cannot adapt.
- Persistent navigation and native window chrome. The shell is a workbench, not a landing page.
- **Forbidden:** marketing-web hero cards, oversized padding, decorative bloat, or web-style marketing copy.

## 2. Tokens before values

- **Ban raw hex colors and `rgb(...)` literals.** Read semantic colors from `cx.theme()`; add a theme token instead of inlining a color.
- **Ban arbitrary pixel numbers** for spacing and sizing. Use the `rem`-based scale helpers (`_1`, `_2`, `_3`, `_4`, …).

## 3. Spacing & layout rules

- **Inside before outside:** padding belongs on the surface (`.p_3()`); spacing between siblings belongs on the parent (`.gap_3()`).
- **No double padding:** never nest a full panel inset inside a panel that is already padded.
- **Taffy flexbox scroll rule:** a scrollable pane MUST use `.flex_1().min_h_0()` paired with `.overflow_y_scrollbar()`. Without `min_h_0()` the pane clips or fails to scroll.

## 4. Semantic component roles

- `Primary` is strictly reserved for the Enter-commit action in a decision area. One decision area, one `Primary`.
- `Danger` is for destructive actions: delete, force-clean, rollback.
- `Ghost` is for quiet toolbar controls.
- `Link` is only for external URLs; use `Button` for all in-app commands.

## 5. State & overlay discipline

- Implement distinct states for hover, focus, selected, disabled, loading, validation, and danger. A disabled or loading control must not look identical to the enabled one.
- `Escape` must always dismiss the topmost overlay (`Dialog`, `Popover`, `Sheet`) and restore focus to its trigger.

## 6. Copy discipline

- Name the object and the verb explicitly: `Delete "branch-name"?` with a `Delete` button.
- Never `Are you sure?` with `OK`.

## Verification checklist (before declaring UI work done)

- [ ] No raw color literals or arbitrary pixel values in changed code.
- [ ] Padding on surfaces, gaps on parents, no double insets.
- [ ] Every scrollable pane has `.flex_1().min_h_0()` + `.overflow_y_scrollbar()`.
- [ ] Button variants match their semantic role; confirmation buttons name the action.
- [ ] All interactive states implemented; `Escape` dismissal and focus restore tested headlessly with `gpui_kit::test`.
- [ ] `crates/helix-gui` is still excluded from `default-members` in the root `Cargo.toml`.
