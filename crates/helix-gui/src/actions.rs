use gpui_kit::*;
actions!(
    helix,
    [
        RevealInspector,
        Palette,
        Models,
        Harness,
        Web,
        Tools,
        Inspector,
        Sidebar,
        Wrap,
        OpenWorkspace,
        NewThread,
        Abort,
        Approve,
        Deny,
        SendPrompt,
        CloseTray,
        NextModel,
        PreviousModel,
        ChooseModel
    ]
);
pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-k"
            } else {
                "ctrl-k"
            },
            Palette,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-o"
            } else {
                "ctrl-o"
            },
            OpenWorkspace,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-n"
            } else {
                "ctrl-n"
            },
            NewThread,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-m"
            } else {
                "ctrl-m"
            },
            Models,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-h"
            } else {
                "ctrl-h"
            },
            Harness,
            None,
        ),
        KeyBinding::new("alt-w", Web, None),
        KeyBinding::new("alt-t", Tools, None),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-b"
            } else {
                "ctrl-b"
            },
            Inspector,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-b"
            } else {
                "ctrl-shift-b"
            },
            Sidebar,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-w"
            } else {
                "ctrl-w"
            },
            Wrap,
            None,
        ),
        KeyBinding::new("ctrl-c", Abort, Some("Streaming")),
        KeyBinding::new("enter", Approve, Some("Approval")),
        KeyBinding::new("escape", Deny, Some("Approval")),
        KeyBinding::new("enter", SendPrompt, Some("Composer")),
        KeyBinding::new("escape", CloseTray, Some("Tray")),
        KeyBinding::new("down", NextModel, Some("Tray")),
        KeyBinding::new("up", PreviousModel, Some("Tray")),
        KeyBinding::new("enter", ChooseModel, Some("Tray")),
    ]);
}
