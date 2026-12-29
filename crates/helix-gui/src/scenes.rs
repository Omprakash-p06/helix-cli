//! Only invoked by Rune's named scene loader. No network or disk access.
use super::*;
use bridge::research::{ResearchBanner, Source};
use helix_core::{
    context::workspace::ChangedFile,
    model_hub::{
        HardwareProfile, ModelRecord,
        inventory::{Cache, ModelRow},
    },
};
type Scene = (&'static str, fn(&mut App));
pub const SCENES: &[Scene] = &[
    ("empty", empty),
    ("streaming_table", stream),
    ("approval_card", approval),
    ("diff_heavy", diff),
    ("model_tray", models),
    ("git_and_web_tools", git_and_web),
    ("offload_panel", offload_scene),
];
fn empty(s: &mut App) {
    *s.repo = Arc::new(WorkspaceRepo {
        name: "helix-cli".into(),
        branch: "main".into(),
        ..Default::default()
    });
}
fn turn(role: &str, body: &str) -> TurnRecord {
    TurnRecord {
        role: role.into(),
        text: body.into(),
        ..Default::default()
    }
}
fn conversation(s: &mut App, title: &str, reply: TurnRecord) {
    empty(s);
    *s.model = "Qwen2.5-Coder-1.5B-Q5_K_M.gguf".into();
    *s.status = RuntimeStatus::Ready(32.5);
    s.endpoint = "http://127.0.0.1:8080".into();
    let repo = Arc::make_mut(&mut s.repo);
    repo.branch = "feat/rune-desktop-ui".into();
    s.session.threads[0].turns = vec![turn("user", title), reply];
    for name in [
        "Profile token latency",
        "Review workspace changes",
        "Check offline routing",
    ] {
        s.session.threads.push(Thread {
            settled: true,
            turns: vec![turn("user", name)],
            ..Default::default()
        })
    }
}
fn stream(s: &mut App) {
    let mut t = turn(
        "assistant",
        "Here’s how the scheduler processes a frame.\n\n| Phase | Input | Output |\n|---|---|---|\n| Ingest | Runtime events | Batch |\n| Derive | Token deltas | Text |\n| React | Changes | Dirty cells |\n| Persist | Draft | Local state |\n\nThe phase order is resolved once at startup.\n`crates/helix-gui/src/kernel/scheduler.rs`",
    );
    t.thought = "Review the stage dependencies and identify where changes are published.".into();
    conversation(s, "Explain the frame scheduler", t);
    s.session.cancel = Some(Default::default());
}
fn approval(s: &mut App) {
    let mut t = turn(
        "assistant",
        "I’ll check the local dependency declaration against the Rune documentation [1].",
    );
    t.research = ResearchBanner {
        queries: vec!["Rune desktop shell features".into()],
        sources: Source::new(
            "https://github.com/anomalyco/rune".into(),
            "Rune".into(),
            String::new(),
        )
        .into_iter()
        .collect(),
        total: 1,
        ..Default::default()
    };
    t.cards.push(Card {
        name: "read_file".into(),
        target: "crates/helix-gui/Cargo.toml".into(),
        snapshot_id: None,
        state: "Pending approval",
        output: String::new(),
    });
    conversation(s, "Check the Rune dependency", t);
    let (response, _rx) = tokio::sync::oneshot::channel();
    s.session.pending = Some(bridge::Request {
        name: "read_file".into(),
        args: serde_json::json!({}),
        snapshot_id: None,
        response,
        cancel: Default::default(),
    });
}
fn diff(s: &mut App) {
    conversation(
        s,
        "Review the desktop migration",
        turn(
            "assistant",
            "The workspace now uses a shared scheduler. Select a changed file to inspect its patch.\n`crates/helix-gui/src/views/chat.rs`",
        ),
    );
    let repo = Arc::make_mut(&mut s.repo);
    for (i, file) in [
        "views/chat",
        "views/composer",
        "views/header",
        "views/sidebar",
        "views/inspector",
        "views/turn",
        "views/overlays",
        "state",
        "tick",
        "jobs",
        "persist",
        "bridge",
        "kernel/slots",
        "kernel/commands",
        "kernel/scheduler",
        "kernel/overlays",
        "jobs/actions",
        "jobs/models",
        "main",
        "lib",
        "theme",
        "scenes",
        "bridge/research",
        "bridge/coalescer",
    ]
    .iter()
    .enumerate()
    {
        let added = i * 2 + 4;
        let removed = i + 1;
        repo.added += added;
        repo.removed += removed;
        repo.changes.push(ChangedFile {
            path: format!("crates/helix-gui/src/{file}.rs"),
            status: if i % 4 == 1 { "A" } else { "M" }.into(),
            added,
            removed,
        });
    }
    s.inspector.selected = repo.changes[0].path.to_owned();
    s.inspector.content=(1..=16).map(|i|format!("@@ -{i},2 +{i},2 @@\n- let item = records[{i}].clone();\n+ let item = records.get({i}).and_then(|row| row.visible_content()).map(render_message);\n  queue.push(item);\n")).collect();
}
fn models(s: &mut App) {
    empty(s);
    *s.status = RuntimeStatus::Ready(0.);
    s.endpoint = "http://127.0.0.1:8080".into();
    s.overlays
        .0
        .push((kernel::overlays::Overlay::ModelTray, "composer".into()));
    if let Some(m) = s.slots.get_mut(&s.catalog) {
        m.endpoints = vec!["http://127.0.0.1:8080".into()];
        m.synced_label = Some("Synced 2h ago".into());
        m.local_models = vec![helix_core::model_hub::LocalServerModel {
            server_name: "llama-server".into(),
            endpoint: "http://127.0.0.1:8080".into(),
            model_id: "Qwen4-35B-A3B-UD-IQ2_XS".into(),
        }];
        let hw = HardwareProfile {
            free_disk_gb: 18.,
            ram_gb: 12.,
            vram_gb: 4.,
            on_battery: true,
            cpu_cores: 8,
        };
        if let Ok(records) = serde_json::from_str::<Vec<ModelRecord>>(include_str!(
            "../../helix-core/data/model_catalog.json"
        )) {
            for (idx, record) in records
                .iter()
                .filter(|r| !r.is_smoke_test())
                .take(4)
                .enumerate()
            {
                let (quant, size) = helix_core::model_hub::select_quant(record, &hw)
                    .or_else(|| {
                        record
                            .quant_sizes_gb
                            .iter()
                            .min_by(|a, b| a.1.total_cmp(b.1))
                            .map(|(q, s)| (q.to_owned(), *s))
                    })
                    .unwrap_or_else(|| ("Q4_K_M".into(), 4.0));
                let cache = if idx == 0 {
                    Cache::Local
                } else {
                    Cache::Remote
                };
                let mut row = ModelRow::from_record(record, &hw, quant, size, cache);
                if idx == 0 {
                    row.local_path = Some(std::path::PathBuf::from("Qwen3.5-4B-UD-Q4_K_XL.gguf"));
                }
                m.rows.push(row);
            }
            if let Some(qwen4) = records.iter().find(|r| r.repo_id.contains("Qwen4-35B-A3B")) {
                let size = qwen4.size_for_quant("UD-IQ2_XS").unwrap_or(13.4);
                let mut row =
                    ModelRow::from_record(qwen4, &hw, "UD-IQ2_XS".into(), size, Cache::Remote);
                row.arch_badge = Some("MoE 32x2 · 262K".into());
                m.rows.push(row);
            }
        }
        m.remote.results.push(ModelRow {
            name: "unsloth/Gemma-4-9B-GGUF".into(),
            quant: "Q4_K_M".into(),
            size: 5.4,
            fit: "Hybrid",
            fit_mode: helix_core::model_hub::FitMode::HybridRam,
            arch_badge: Some("128K".into()),
            speed: 24.0,
            measured: false,
            code: 0.85,
            math: 0.80,
            trending: true,
            action: "Pull",
            local_path: None,
        });
        m.busy = Some(
            "Downloading AtomicChat/DeepSeek-V4.1-Flash-1214-Uncensored-GSQ-RCO-GGUF · 0% · 26 / 513317 MB"
                .into(),
        );
        m.error = "403 Gated repo — set HF_TOKEN".into();
    }
}

fn git_and_web(s: &mut App) {
    let mut t = turn(
        "assistant",
        "Fetched the Fit-Markdown RFC reference [1] and staged the updated Git executor. Ready to commit once approved.",
    );
    t.research = ResearchBanner {
        queries: vec!["RFC 9309 robots.txt longest match".into()],
        sources: vec![
            Source::new(
                "https://www.rfc-editor.org/rfc/rfc9309".into(),
                "RFC 9309 — Robots Exclusion Protocol".into(),
                "Longest-match precedence rules.".into(),
            ),
            Source::new(
                "https://docs.rs/gix/latest/gix/".into(),
                "gix — gitoxide documentation".into(),
                "Pure-Rust Git repository discovery.".into(),
            ),
        ]
        .into_iter()
        .flatten()
        .collect(),
        total: 2,
        elapsed: Some(std::time::Duration::from_millis(320)),
        unavailable: false,
        quality: Some("Fit Markdown · Q 0.94".into()),
    };
    t.cards.push(Card {
        name: "write_file".into(),
        target: "crates/helix-core/src/tools/git/commit.rs".into(),
        snapshot_id: Some("file-snap-1766760001".into()),
        state: "Completed",
        output: "Wrote 215 lines".into(),
    });
    t.cards.push(Card {
        name: "git_commit_flow".into(),
        target: "commit  feat(git): add 6-tool local-LLM Git suite".into(),
        snapshot_id: Some("git-snap-dceb31f-1766760000".into()),
        state: "Pending approval",
        output: String::new(),
    });
    conversation(s, "Verify RFC 9309 and commit Git tools", t);
    let (response, _rx) = tokio::sync::oneshot::channel();
    s.session.pending = Some(bridge::Request {
        name: "git_commit_flow".into(),
        args: serde_json::json!({"action": "commit", "message": "feat(git): add 6-tool local-LLM Git suite"}),
        snapshot_id: Some("git-snap-dceb31f-1766760000".into()),
        response,
        cancel: Default::default(),
    });
    let repo = Arc::make_mut(&mut s.repo);
    for (path, status, added, removed) in [
        ("crates/helix-core/src/tools/git/exec.rs", "A", 266, 0),
        ("crates/helix-core/src/tools/git/commit.rs", "A", 215, 0),
        ("crates/helix-core/src/web_research/pruning.rs", "A", 348, 0),
    ] {
        repo.added += added;
        repo.removed += removed;
        repo.changes.push(ChangedFile {
            path: path.into(),
            status: status.into(),
            added,
            removed,
        });
    }
}

fn offload_scene(s: &mut App) {
    empty(s);
    *s.model = "unsloth/Qwen4-35B-A3B-GGUF".into();
    *s.status = RuntimeStatus::Ready(18.4);
    s.endpoint = "http://127.0.0.1:8080".into();
    s.overlays
        .0
        .push((kernel::overlays::Overlay::OffloadPopover, "composer".into()));
    if let Some(m) = s.slots.get_mut(&s.catalog) {
        m.offload.advanced_open = true;
        m.offload.preview_open = true;
        m.offload.storage = helix_core::model_hub::StorageClass::NvmePcie4Plus;
        m.offload.config = helix_core::model_hub::OffloadConfig {
            preset: helix_core::model_hub::OffloadPreset::GpuRamSsd,
            kv_cache_quant: helix_core::model_hub::KvQuant::Q8_0,
            load_mode: helix_core::model_hub::LoadMode::DirectIo,
            ..Default::default()
        };
        m.offload.override_plan = Some(helix_core::model_hub::OffloadPlan {
            vram_mib: 3482,
            ram_mib: 14541,
            ssd_mib: 7987,
            active_backend: helix_core::model_hub::BackendPreference::LlamaCpp,
            effective_preset: helix_core::model_hub::OffloadPreset::GpuRamSsd,
            storage_class: helix_core::model_hub::StorageClass::NvmePcie4Plus,
            estimated_tok_s: 18.4,
            warnings: vec![],
            cli_args: vec![
                "-fa".into(),
                "on".into(),
                "-ctk".into(),
                "q8_0".into(),
                "-ctv".into(),
                "q8_0".into(),
                "-ngl".into(),
                "99".into(),
                "-cmoe".into(),
                "--moe-cache-fit".into(),
                "-lm".into(),
                "dio".into(),
            ],
            preview_command: "llama-server -fa on -ctk q8_0 -ctv q8_0 -ngl 99 -ot per_layer_token_embd=CPU -cmoe --moe-cache-fit -lm dio -cram 4096 -cdisk ~/.local/share/helix/kv_cache --cache-disk-min-tokens 1024".into(),
        });
    }
}
