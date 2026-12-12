//! Headless interaction tests: no display server required.
//!
//! `#[gpui_kit::test]` needs a recursion limit above 384 and then crashes the
//! `gpui-pre-macros` proc macro on rustc 1.100.1, so the harness it generates is
//! reproduced here by hand: build a `TestAppContext`, run the body, park the
//! executor, then quit.

use gpui_kit::gpui;
use gpui_kit::gpui::TestAppContext;
use gpui_kit::test::TestWindowExt as _;

use crate::app::Workspace;
use crate::state::{ApprovalState, Decision};

/// Run `body` inside a headless GPUI test context.
fn run_test(name: &'static str, body: fn(&mut TestAppContext)) {
    gpui::run_test(
        1,
        &[],
        0,
        &mut |dispatcher, _seed| {
            let mut cx = TestAppContext::build(dispatcher.clone(), Some(name));
            let _refcounts = cx.app.borrow().ref_counts_drop_handle();
            body(&mut cx);
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
            drop(cx);
            dispatcher.drain_tasks();
            drop(dispatcher);
        },
        None,
    );
}

fn escape_dismisses(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (workspace, cx) = cx.add_window_view(Workspace::new);
    cx.update(|window, cx| {
        let focus = workspace.read(cx).root_focus();
        window.focus(&focus, cx);
        workspace.update(cx, |workspace, cx| workspace.open_help(cx));
        window.press("escape", cx);
    });
    let (overlay, focus_returned) = cx.update(|window, cx| {
        let root = workspace.read(cx).root_focus();
        let focused = window.focused(cx) == Some(root);
        (workspace.read(cx).overlay(cx), focused)
    });
    assert!(overlay.is_none(), "Escape must dismiss the overlay");
    assert!(focus_returned, "Escape must restore focus to the workspace");
}

fn approval_updates_state(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (workspace, cx) = cx.add_window_view(Workspace::new);
    let state = cx.update(|_, cx| workspace.read(cx).state().clone());
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.decide(0, Decision::Approve);
            cx.notify();
        });
    });
    let approval = cx.update(|_, cx| state.read(cx).tool_calls[0].state);
    assert_eq!(approval, ApprovalState::Approved);
}

#[test]
fn escape_dismisses_the_help_overlay() {
    run_test("escape_dismisses_the_help_overlay", escape_dismisses);
}

#[test]
fn approval_updates_shared_state() {
    run_test("approval_updates_shared_state", approval_updates_state);
}
