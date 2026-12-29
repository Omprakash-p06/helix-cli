//! Real Rune renderer. Run with cargo test -p helix-gui --test rune_scenes.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn capture(dir: &Path, name: &str, script: Option<Value>) -> Result<Value> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_helix-gui"));
    cmd.args(["--scene", name, "--scale", "1"]);
    let tree = if let Some(events) = script {
        let input = dir.join(format!("{name}.input.json"));
        fs::write(&input, serde_json::to_vec(&events)?)?;
        cmd.arg("--script").arg(input).args(["--at", "0.8"]);
        dir.join(format!("{name}.after.json"))
    } else {
        cmd.arg("--snap")
            .arg(dir.join(format!("{name}.png")))
            .arg("--settle");
        dir.join(format!("{name}.json"))
    };
    let result = cmd.arg("--tree").arg(&tree).output()?;
    assert!(
        result.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(serde_json::from_slice(&fs::read(tree)?)?)
}
fn rect(tree: &Value, id: &str) -> Value {
    tree["elements"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|el| el["path"].as_str().and_then(|p| p.rsplit('/').next()) == Some(id))
        .map_or(Value::Null, |el| el["rect"].clone())
}
#[test]
fn workstation_geometry_and_interactions() -> Result<()> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/rune-snaps");
    fs::create_dir_all(&dir)?;
    for (name, events) in [
        (
            "empty",
            json!([{"t":0.1,"type":"key","name":"m","cmd":true},{"t":0.25,"type":"key","name":"k","cmd":true},{"t":0.45,"type":"key","name":"Escape"}]),
        ),
        (
            "streaming_table",
            json!([{"t":0.1,"type":"tap","key":"thought-1"}]),
        ),
        (
            "approval_card",
            json!([{"t":0.1,"type":"key","name":"Escape"}]),
        ),
        (
            "diff_heavy",
            json!([{"t":0.1,"type":"wheel","x":1050,"y":430,"dx":-120,"dy":0}]),
        ),
        (
            "model_tray",
            json!([{"t":0.1,"type":"tap","key":"filter"},{"t":0.25,"type":"type","text":"Qwen4","every":0.02}]),
        ),
        (
            "git_and_web_tools",
            json!([{"t":0.1,"type":"key","name":"Escape"}]),
        ),
        (
            "offload_panel",
            json!([{"t":0.1,"type":"key","name":"Escape"}]),
        ),
    ] {
        let first = capture(&dir, name, None)?;
        let after = capture(&dir, name, Some(events))?;
        for (key, expected) in [
            ("header", [0., 0., 1280., 36.]),
            ("header-left", [0., 0., 240., 36.]),
            ("header-center", [241., 0., 658., 36.]),
            ("header-right", [900., 0., 380., 36.]),
            ("sidebar", [0., 37., 240., 763.]),
            ("chat", [241., 37., 658., 763.]),
            ("inspector", [900., 37., 380., 763.]),
            ("inspector-head", [900., 37., 380., 32.]),
        ] {
            assert_eq!(rect(&first, key), json!(expected), "{name}: {key}")
        }
        let active = rect(&first, "thread-0");
        assert_eq!(
            rect(&first, "settled")[1].as_f64().ok_or("no history")?
                - active[1].as_f64().ok_or("no active row")?
                - active[3].as_f64().ok_or("no row height")?,
            3.
        );
        let content = first.to_string();
        assert!(!content.contains("Local runtime offline"));
        match name {
            "empty" => {
                assert!(!rect(&after, "filter").is_null());
                assert!(rect(&after, "commands").is_null());
            }
            "streaming_table" => {
                assert!(content.contains("Qwen2.5 Coder 1.5B · Q5_K_M"));
                assert!(after.to_string().contains("Review the stage dependencies"));
            }
            "approval_card" => {
                assert!(!rect(&first, "approve").is_null());
                assert!(after.to_string().contains("Denied"))
            }
            "diff_heavy" => {
                for n in 0..9 {
                    assert_eq!(
                        rect(&first, &format!("file-{n}")),
                        json!([900., 70. + 24. * f64::from(n), 380., 24.])
                    )
                }
                assert_eq!(rect(&first, "code"), json!([900., 320., 380., 480.]));
                assert_eq!(rect(&after, "line-2")[0], 780.);
                assert_eq!(rect(&first, "line-2")[0], 900.);
                for id in ["search-icon", "thread-search", "filter-threads", "new"] {
                    let bounds = rect(&first, id);
                    assert_eq!(
                        bounds[1].as_f64().ok_or("missing y")?
                            + bounds[3].as_f64().ok_or("missing height")? / 2.,
                        57.,
                        "{id}"
                    );
                }
                let collapsed = capture(
                    &dir,
                    name,
                    Some(json!([
                        {"t":0.1,"type":"tap","key":"collapse"},
                        {"t":0.3,"type":"tap","key":"filter-threads"}
                    ])),
                )?;
                assert!(rect(&collapsed, "files").is_null());
                assert!(rect(&collapsed, "settled").is_null());
                assert_eq!(rect(&collapsed, "code"), json!([900., 104., 380., 696.]));
                let browse = capture(
                    &dir,
                    name,
                    Some(json!([
                        {"t":0.1,"type":"tap","key":"collapse"},
                        {"t":0.3,"type":"tap","key":"browse"}
                    ])),
                )?;
                assert!(browse.to_string().contains("Workspace"));
                assert!(rect(&browse, "code").is_null());
            }
            "model_tray" => {
                assert!(content.contains("Low Disk") && content.contains("SSD Engram"));
                assert!(content.contains("Synced 2h ago"));
                assert!(content.contains("Active / Local Servers"));
                assert!(content.contains("MoE 32x2 · 262K"));
                assert!(content.contains("Hugging Face Results"));
                assert!(content.contains("HF_TOKEN"));
                assert!(!content.contains("Too Large"));
                let panel = rect(&first, "filter-panel");
                assert!(!panel.is_null(), "missing model tray panel");
                let px = panel[0].as_f64().unwrap_or(-1.);
                let py = panel[1].as_f64().unwrap_or(-1.);
                let pw = panel[2].as_f64().unwrap_or(0.);
                let ph = panel[3].as_f64().unwrap_or(0.);
                assert!(py >= 48., "model_tray y={py} clipped top");
                assert!(
                    py + ph <= 800.,
                    "model_tray bottom={} exceeded viewport",
                    py + ph
                );
                for child_id in ["tray-busy", "sync-models"] {
                    let c = rect(&first, child_id);
                    assert!(!c.is_null(), "missing {child_id}");
                    let cx = c[0].as_f64().unwrap_or(-1.);
                    let cw = c[2].as_f64().unwrap_or(0.);
                    assert!(
                        cx >= px && cx + cw <= px + pw,
                        "{child_id} ({c}) overflowed model_tray ({panel})"
                    );
                }
                assert!(
                    !rect(&first, "model-0-del").is_null(),
                    "installed row missing Delete button"
                );
                assert!(rect(&after, "model-0").is_null());
                assert!(!rect(&after, "model-4").is_null())
            }
            "git_and_web_tools" => {
                assert!(content.contains("git_commit_flow"));
                assert!(content.contains("git-snap-dceb31f-1766760000"));
                assert!(content.contains("Rollback Snapshot"));
                assert!(!rect(&first, "rollback-1-0").is_null());
                assert!(content.contains("Fit Markdown"));
                assert!(content.contains("rfc-editor.org"));
                assert!(!rect(&first, "approve").is_null());
                assert!(!rect(&first, "file-0").is_null());
                assert!(after.to_string().contains("Denied"));
            }
            "offload_panel" => {
                assert!(content.contains("3-Tier Offload Control"));
                assert!(content.contains("VRAM 3.4 GB"));
                assert!(content.contains("RAM 14.2 GB"));
                assert!(content.contains("SSD 7.8 GB"));
                assert!(content.contains("--moe-cache-fit"));
                let panel = rect(&first, "offload-panel");
                assert!(!panel.is_null());
                let px = panel[0].as_f64().unwrap_or(-1.);
                let py = panel[1].as_f64().unwrap_or(-1.);
                let pw = panel[2].as_f64().unwrap_or(0.);
                let ph = panel[3].as_f64().unwrap_or(0.);
                assert!(
                    px >= 0. && px + pw <= 1280.,
                    "offload-panel x bounds {panel}"
                );
                assert!(py >= 48., "offload-panel y={py} clipped above top margin");
                assert!(
                    py + ph <= 800. - 68.,
                    "offload-panel bottom={} clipped footer",
                    py + ph
                );
                assert!(ph >= 250., "offload-panel collapsed height={ph}");
                let scroll = rect(&first, "offload-scroll");
                assert!(
                    scroll[3].as_f64().unwrap_or(0.) > 80.,
                    "offload-scroll collapsed: {scroll}"
                );
                let footer = rect(&first, "offload-footer");
                assert!(
                    footer[1].as_f64().unwrap_or(0.) + footer[3].as_f64().unwrap_or(0.) <= py + ph
                );
                assert!(rect(&after, "offload-panel").is_null());
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}
