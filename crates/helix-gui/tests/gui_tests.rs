use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Focusable, ScrollDelta, TestAppContext,
    WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use helix_core::{
    model_hub::{HardwareProfile, ModelRecord, detect_hardware},
    types::PermissionResponse,
};
use helix_gui::{
    actions,
    panels::chat::Tray,
    state::stream_entity::Delta,
    theme,
    widgets::{
        model_tray::{Cache, ModelRow},
        research_banner::{ResearchBanner, Source},
        tool_card::{Request, ToolCard},
    },
    workspace::HelixWorkspace,
};
use tokio::sync::oneshot;
#[cfg(test)]
async fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<HelixWorkspace>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply_helix_dark(cx);
        actions::bind(cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1320.), px(840.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| cx.new(|cx| HelixWorkspace::new(w, cx)),
        )
    })
    .await
    .unwrap()
}
#[gpui_kit::test]
async fn test_workspace_layout_roundtrip(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let dock = root.read(cx).dock.clone();
        let state = dock.read(cx).dump(cx);
        assert_eq!(state.version, Some(1));
        assert_eq!(state.left_dock.as_ref().unwrap().size(), px(240.));
        assert_eq!(state.right_dock.as_ref().unwrap().size(), px(420.));
        let json = serde_json::to_string(&state).unwrap();
        for id in ["helix-chat", "helix-sidebar", "helix-inspector"] {
            assert!(json.contains(id))
        }
        dock.update(cx, |d, cx| {
            d.load(serde_json::from_str(&json).unwrap(), w, cx)
        })
        .unwrap();
        assert_eq!(dock.read(cx).dump(cx), state)
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_stream_entity_isolation(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, w, cx| {
        let chat = root.read(cx).chat.clone();
        chat.update(cx, |s, cx| s.begin_turn("hello".into(), cx));
        w.render_frame(cx);
        w.draw(cx).clear(cx);
        let view = root.read(cx);
        let sidebar = view.sidebar.clone();
        let stream = view.chat.read(cx).stream.clone();
        let before = sidebar.read(cx).renders;
        for i in 0..100 {
            stream.update(cx, |s, cx| {
                s.push("x", Delta::Answer);
                cx.notify()
            });
            if i % 10 == 0 {
                w.draw(cx).clear(cx);
                assert_eq!(sidebar.read(cx).renders, before);
            }
        }
        w.draw(cx).clear(cx);
        assert_eq!(stream.read(cx).answer.len(), 100);
        assert_eq!(sidebar.read(cx).renders, before)
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_think_block_auto_collapse(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, _, cx| {
        let stream = root.read(cx).chat.read(cx).stream.clone();
        stream.update(cx, |s, _| {
            for t in ["<thi", "nk>working", "</thi", "nk>"] {
                s.push(t, Delta::Answer)
            }
            assert!(s.expanded);
            s.push("Result", Delta::Answer);
            assert!(!s.expanded);
            assert_eq!(s.thought, "working");
            assert_eq!(s.answer, "Result")
        })
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_literal_think_tag_in_answer_stays_verbatim(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, _, cx| {
        let stream = root.read(cx).chat.read(cx).stream.clone();
        stream.update(cx, |s, _| {
            s.push("<think>plan</think>", Delta::Answer);
            s.push("Use `<think>` tags carefully.", Delta::Answer);
            s.finish();
            assert_eq!(s.thought, "plan");
            assert_eq!(s.answer, "Use `<think>` tags carefully.");
        })
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_smart_scroll_lock_disengages_on_wheel_up(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, w, cx| {
        let chat = root.read(cx).chat.clone();
        chat.update(cx, |s, cx| s.begin_turn("hello".into(), cx));
        let active = chat.read(cx).stream.clone();
        active.update(cx, |s, cx| {
            s.push(&"Line of text\n\n".repeat(100), Delta::Answer);
            cx.notify()
        });
        w.render_frame(cx);
        assert!(chat.read(cx).scroll.is_following_tail());
        w.scroll("feed", ScrollDelta::Pixels(point(px(0.), px(60.))), cx);
        assert!(!chat.read(cx).auto_scroll);
        active.update(cx, |s, cx| {
            s.push("next", Delta::Answer);
            cx.notify()
        });
        w.render_frame(cx);
        assert!(!chat.read(cx).scroll.is_following_tail());
        assert!(w.find("jump-live").visible());
        w.click("jump-live", cx);
        assert!(chat.read(cx).auto_scroll);
        assert!(chat.read(cx).scroll.is_following_tail());
    })
    .unwrap()
}
fn card(
    w: &mut gpui_kit::Window,
    root: &Entity<HelixWorkspace>,
    cx: &mut gpui_kit::App,
) -> (Entity<ToolCard>, oneshot::Receiver<PermissionResponse>) {
    let chat = root.read(cx).chat.clone();
    let (response, rx) = oneshot::channel();
    let card = chat.update(cx, |s, cx| {
        if s.stream.read(cx).cards.is_empty() {
            s.begin_turn("Read Cargo.toml".into(), cx);
        }
        s.request_approval(
            Request {
                name: "read_file".into(),
                args: serde_json::json!({"absolutePath":"Cargo.toml"}),
                snapshot: Some("snap_1".into()),
                response,
                cancel: Default::default(),
            },
            w,
            cx,
        )
    });
    (card, rx)
}
#[gpui_kit::test]
async fn test_tool_approval_card_keyboard_flow(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, w, cx| {
        for (key, decision) in [
            ("enter", PermissionResponse::Allow),
            ("escape", PermissionResponse::Deny),
        ] {
            let (card, mut rx) = card(w, &root, cx);
            w.render_frame(cx);
            assert_eq!(card.read(cx).snapshot.as_deref(), Some("snap_1"));
            assert!(card.read(cx).focus.is_focused(w));
            w.render_frame(cx);
            w.press(key, cx);
            assert_eq!(rx.try_recv().unwrap(), decision);
        }
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_model_tray_disk_guard_and_battery_badge(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    let hw = HardwareProfile {
        ram_gb: 2.,
        vram_gb: 1.,
        cpu_cores: 4,
        on_battery: true,
        free_disk_gb: 6.,
    };
    let mut records: Vec<ModelRecord> =
        serde_json::from_str(include_str!("../../helix-core/data/model_catalog.json")).unwrap();
    let r = records.iter_mut().find(|r| r.is_moe()).unwrap();
    let row = ModelRow::from_record(r, &hw, "q4_k_m".into(), 4.7, Cache::Remote);
    assert_eq!(row.action, "Low Disk");
    use helix_core::model_hub::{governor::HardwareGovernor, ranker::ModelCandidate};
    for free in [8.99, 9., 9.01] {
        for battery in [false, true] {
            let hw = HardwareProfile {
                free_disk_gb: free,
                on_battery: battery,
                ..hw.clone()
            };
            let candidate = ModelCandidate::for_size(r, &hw, 4.);
            let actual = ModelRow::from_record(r, &hw, "q4_k_m".into(), 4., Cache::Remote);
            assert_eq!(
                actual.action == "Pull",
                HardwareGovernor::fits_disk(4., free)
            );
            assert_eq!(
                actual.fit.starts_with('\u{26a1}'),
                HardwareGovernor::battery_warning(&hw, &candidate)
            );
            assert_eq!(
                ModelRow::from_record(r, &hw, "q4_k_m".into(), 4., Cache::Local).action,
                "Use"
            );
        }
    }
    assert_eq!(row.fit, "⚡ SSD MoE");
    cx.update_window(handle, |_, w, cx| {
        let tray = root.read(cx).chat.read(cx).models.clone();
        tray.update(cx, |s, cx| {
            s.rows = vec![row];
            cx.notify()
        });
        w.render_frame(cx);
        w.click("models", cx);
        w.render_frame(cx);
        assert!(
            w.find(gpui_kit::SharedString::from(r.repo_id.clone()))
                .disabled()
                .unwrap_or_default()
        );
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_model_tray_escape_restores_composer_focus(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        let chat = root.read(cx).chat.clone();
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-m"
            } else {
                "ctrl-m"
            },
            cx,
        );
        assert_eq!(chat.read(cx).tray, Some(Tray::Models));
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(chat.read(cx).tray.is_none());
        assert!(chat.read(cx).input.focus_handle(cx).is_focused(w))
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_research_banner_sanitized_pills_and_citations(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, w, cx| {
        let chat = root.read(cx).chat.clone();
        let stream = chat.read(cx).stream.clone();
        let sources = ["docs.rs", "github.com", "zed.dev"]
            .map(|d| Source::new(format!("https://{d}"), d.into(), "A snippet".into()).unwrap())
            .to_vec();
        stream.update(cx, |s, cx| {
            s.research = ResearchBanner {
                total: 3,
                sources,
                ..Default::default()
            };
            s.push("See [1]", Delta::Answer);
            s.finish();
            cx.notify()
        });
        chat.update(cx, |s, cx| {
            s.history_mut()
                .append("assistant", "See [1]".into(), Some(stream.clone()));
            cx.notify()
        });
        w.render_frame(cx);
        for i in 0..3usize {
            assert!(w.find(("cite", i)).visible())
        }
        w.hover(("cite", 0usize), cx);
        assert!(
            stream
                .read(cx)
                .research
                .linkify("See [1]".into())
                .contains("https://docs.rs")
        );
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_inspector_binds_to_selected_diff_without_clipping(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    cx.update_window(handle, |_, w, cx| {
        let (card, _) = card(w, &root, cx);
        card.update(cx, |s, cx| s.complete(Ok("read".into()), cx));
        w.render_frame(cx);
        w.click("diff", cx);
        let inspector = root.read(cx).inspector.read(cx);
        assert_eq!(inspector.filename, "Cargo.toml");
        assert!(!inspector.wrap);
        let panel = root.read(cx).inspector.clone();
        let line = "0123456789".repeat(80);
        let document = helix_gui::panels::inspector::Document {
            name: "Cargo.toml".into(),
            text: line.clone(),
            patch: format!("--- a/Cargo.toml\n+++ b/Cargo.toml\n@@ -1 +1 @@\n-old\n+{line}\n"),
        };
        panel.update(cx, |s, cx| s.show(document, w, cx));
        w.render_frame(cx);
        w.render_frame(cx);
        let left = |w: &gpui_kit::Window| {
            w.find_all("source")
                .into_iter()
                .map(|s| s.bounds())
                .max_by_key(|b| b.size.width)
                .unwrap()
                .origin
                .x
        };
        let before = left(w);
        w.scroll(
            "diff-body",
            ScrollDelta::Pixels(point(px(-100.), px(0.))),
            cx,
        );
        w.render_frame(cx);
        assert!(left(w) < before, "long diff must move horizontally");
        w.click("wrap", cx);
        assert!(panel.read(cx).wrap);
        assert_eq!(panel.read(cx).filename, "Cargo.toml");
    })
    .unwrap()
}
#[gpui_kit::test]
async fn test_power_state_matches_core_profiler(cx: &mut TestAppContext) {
    let (handle, root) = open(cx).await;
    let hw = detect_hardware();
    let power = if hw.on_battery { "Battery" } else { "AC" };
    cx.update_window(handle, |_, _, cx| {
        let telemetry = root.read(cx).telemetry.clone();
        telemetry.update(cx, |t, _| t.profile = Some(hw));
        assert_eq!(telemetry.read(cx).power(), power)
    })
    .unwrap()
}
#[test]
fn test_matches_downloaded_gguf_across_any_quant() {
    let mut quants = std::collections::BTreeMap::new();
    quants.insert("q4_k_m".into(), 1.0);
    quants.insert("q5_k_m".into(), 1.1);
    quants.insert("q8_0".into(), 1.6);
    let local = vec![("qwen2.5-coder-1.5b-instruct-q5_k_m.gguf".to_string(), 1.28)];
    let matched = helix_gui::widgets::model_tray::match_local_gguf(
        "Qwen2.5-Coder-1.5B-Instruct",
        &quants,
        &local,
    )
    .expect("downloaded q5_k_m file must match regardless of ranker quant");
    assert_eq!(matched.0, "q5_k_m");
    assert!((matched.1 - 1.28).abs() < 0.01);
    assert_eq!(matched.2, 0);
}

#[test]
fn test_document_load_in_opens_workspace_files_on_windows() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let doc = helix_gui::panels::inspector::Document::load_in(
        repo_root,
        "crates/helix-core/Cargo.toml".into(),
    )
    .expect("must open workspace text files cleanly on Windows canonical paths");
    assert_eq!(doc.name, "crates/helix-core/Cargo.toml");
    assert!(doc.text.contains("name = \"helix-core\""));

    let escaped = helix_gui::panels::inspector::Document::load_in(
        repo_root,
        "../../../Windows/win.ini".into(),
    );
    assert!(escaped.is_err());
}

#[test]
fn test_smart_tool_gating_avoids_chat_hallucinations() {
    use helix_gui::bridge::{ToolsMode, should_attach_tools};
    assert!(!should_attach_tools(ToolsMode::Auto, "hey"));
    assert!(!should_attach_tools(
        ToolsMode::Auto,
        "Write a binary search function in Rust"
    ));
    assert!(should_attach_tools(
        ToolsMode::Auto,
        "Read crates/helix-core/Cargo.toml"
    ));
    assert!(should_attach_tools(
        ToolsMode::Auto,
        "Explain this repository structure"
    ));
    assert!(!should_attach_tools(
        ToolsMode::Off,
        "Read crates/helix-core/Cargo.toml"
    ));
    assert!(should_attach_tools(ToolsMode::On, "hey"));
}
