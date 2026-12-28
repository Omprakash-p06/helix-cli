use gpui_kit::*;
actions!(
    helix,
    [
        RevealInspector,
        Palette,
        Models,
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
macro_rules! chord {
    ($k:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $k)
        } else {
            concat!("ctrl-", $k)
        }
    };
}
pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(chord!("k"), Palette, None),
        KeyBinding::new(chord!("o"), OpenWorkspace, None),
        KeyBinding::new(chord!("n"), NewThread, None),
        KeyBinding::new(chord!("m"), Models, None),
        KeyBinding::new("alt-w", Web, None),
        KeyBinding::new("alt-t", Tools, None),
        KeyBinding::new(chord!("b"), Inspector, None),
        KeyBinding::new(chord!("shift-b"), Sidebar, None),
        KeyBinding::new(chord!("w"), Wrap, None),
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
