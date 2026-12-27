//! Offline Stage 1 tests for CLI parity: `models quants`, `models offload`, `runtime`, and search scope.

use std::time::Duration;

use helix_cli::cli_parity_args::{OffloadAction, OffloadArgs, OffloadSetArgs};
use helix_cli::commands::chat::output_hygiene::{format_web_citations, split_thinking_and_answer};
use helix_cli::commands::models_offload::{apply_set_args, run_with_path};
use helix_cli::commands::models_search::{
    LocalityFlag, NetworkState, SearchScope, resolve_search_scope,
};
use helix_cli::commands::runtime::wait_for_loopback_health;
use helix_core::model_hub::{
    BackendPreference, FitMode, HardwareProfile, IncludeAux, KvQuant, LoadMode, MoeOffloadMode,
    OffloadConfig, OffloadPreset, OffloadStore, parse_tree_quants, recommended_pull_entry,
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn sample_hw() -> HardwareProfile {
    HardwareProfile {
        cpu_cores: 8,
        ram_gb: 24.0,
        vram_gb: 4.0,
        free_disk_gb: 80.0,
        on_battery: false,
    }
}

#[test]
fn parse_tree_quants_handles_standard_ternary_and_skips_mmproj() {
    let tree = json!([
        { "path": "Qwen3.5-4B-Q4_K_M.gguf", "size": 2_700_000_000_u64 },
        { "path": "Qwen3.5-4B-IQ3_XS.gguf", "size": 1_900_000_000_u64 },
        { "path": "Qwen3.5-4B-TQ1_G.gguf", "size": 1_200_000_000_u64 },
        { "path": "mmproj-Qwen3.5-4B-f16.gguf", "size": 650_000_000_u64 },
        { "path": "README.md", "size": 1200_u64 }
    ]);
    let hw = sample_hw();

    let main_only = parse_tree_quants("unsloth/Qwen3.5-4B-GGUF", &tree, &hw, IncludeAux::MainOnly);
    assert_eq!(main_only.len(), 3);
    assert!(main_only.iter().all(|e| !e.is_auxiliary));

    let tq1 = main_only
        .iter()
        .find(|e| e.quant == "TQ1_G")
        .expect("TQ1_G row");
    assert!(tq1.compat_note.as_deref().unwrap_or("").contains("ternary"));
    assert_eq!(
        tq1.pull_command,
        "helix-agent models pull unsloth/Qwen3.5-4B-GGUF:TQ1_G"
    );

    let q4 = main_only
        .iter()
        .find(|e| e.quant == "Q4_K_M")
        .expect("Q4_K_M row");
    assert_eq!(q4.fit_mode, FitMode::FullGpu);

    let with_aux = parse_tree_quants(
        "unsloth/Qwen3.5-4B-GGUF",
        &tree,
        &hw,
        IncludeAux::IncludeAll,
    );
    assert_eq!(with_aux.len(), 4);
    assert!(
        with_aux
            .iter()
            .any(|e| e.is_auxiliary && e.filename.contains("mmproj"))
    );

    // Loyal-Puli with smaller TQ1_G (patched-runtime warning) + Q4_K_M:
    // TQ1_G stays listed at the top with its compatibility note, but default pull recommends Q4_K_M.
    let puli_tree = json!([
        { "path": "Loyal-Puli-1.5-30B-TQ1_G.gguf", "size": 6_200_000_000_u64 },
        { "path": "Loyal-Puli-1.5-30B-Q4_K_M.gguf", "size": 17_800_000_000_u64 },
        { "path": "Loyal-Puli-1.5-30B-Q8_0.gguf", "size": 31_000_000_000_u64 }
    ]);
    let puli = parse_tree_quants(
        "user/Loyal-Puli-1.5-30B-GGUF",
        &puli_tree,
        &hw,
        IncludeAux::MainOnly,
    );
    assert_eq!(puli[0].quant, "TQ1_G");
    assert!(
        puli[0]
            .compat_note
            .as_deref()
            .unwrap_or("")
            .contains("ternary")
    );
    let rec = recommended_pull_entry(&puli).expect("recommended pull");
    assert_eq!(rec.quant, "Q4_K_M");
    assert_eq!(
        rec.pull_command,
        "helix-agent models pull user/Loyal-Puli-1.5-30B-GGUF:Q4_K_M"
    );
}

#[test]
fn offload_set_show_reset_round_trips_gui_schema() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cfg_path = dir.path().join("offload_config.json");

    let mut cfg = OffloadConfig::default();
    let set_args = OffloadSetArgs {
        model: None,
        preset: Some("ssd".to_string()),
        backend: Some("llamacpp".to_string()),
        vram_margin_mib: Some(768),
        gpu_layers: Some(32),
        moe_mode: Some("layers:12".to_string()),
        moe_cache_mib: Some(4096),
        load_mode: Some("dio".to_string()),
        kv_quant: Some("q4_0".to_string()),
        ssd_cache: Some("off".to_string()),
        ple_offload: Some("on".to_string()),
        battery_guard: Some("off".to_string()),
    };
    apply_set_args(&mut cfg, &set_args).expect("apply set args");
    assert_eq!(cfg.preset, OffloadPreset::GpuRamSsd);
    assert_eq!(cfg.preferred_backend, BackendPreference::LlamaCpp);
    assert_eq!(cfg.vram_margin_mib, 768);
    assert_eq!(cfg.gpu_layers, Some(32));
    assert_eq!(cfg.moe_offload, MoeOffloadMode::CpuMoeLayers(12));
    assert_eq!(cfg.moe_cache_mib, Some(4096));
    assert_eq!(cfg.load_mode, LoadMode::DirectIo);
    assert_eq!(cfg.kv_cache_quant, KvQuant::Q4_0);
    assert!(!cfg.ssd_prompt_cache);
    assert!(cfg.offload_ple_tables);
    assert!(!cfg.battery_ssd_guard);

    run_with_path(
        OffloadArgs {
            action: OffloadAction::Set(Box::new(set_args)),
        },
        &cfg_path,
        helix_cli::commands::models::Output::Json,
    )
    .expect("save offload config");

    let loaded = OffloadStore::load_from(&cfg_path);
    assert_eq!(loaded.default, cfg);

    run_with_path(
        OffloadArgs {
            action: OffloadAction::Reset { model: None },
        },
        &cfg_path,
        helix_cli::commands::models::Output::Json,
    )
    .expect("reset offload config");

    let reset_loaded = OffloadStore::load_from(&cfg_path);
    assert_eq!(reset_loaded.default, OffloadConfig::default());
}

#[tokio::test]
async fn runtime_loopback_health_detects_ready_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let task = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf).await;
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\n\r\n{\"status\":\"ok\"}";
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let ready = wait_for_loopback_health(&format!("http://{addr}"), Duration::from_secs(2)).await;
    assert!(ready);
    let _ = task.await;
}

#[test]
fn search_scope_and_output_hygiene_contracts() {
    assert_eq!(
        resolve_search_scope(LocalityFlag::DefaultLive, NetworkState::Online),
        SearchScope::Remote
    );
    assert_eq!(
        resolve_search_scope(LocalityFlag::LocalOnly, NetworkState::Online),
        SearchScope::Local
    );
    assert_eq!(
        resolve_search_scope(LocalityFlag::DefaultLive, NetworkState::Offline),
        SearchScope::Local
    );

    let sep = split_thinking_and_answer("<think>reasoning</think>\nClean answer.");
    assert_eq!(sep.thinking.as_deref(), Some("reasoning"));
    assert_eq!(sep.answer, "Clean answer.");

    let cites = format_web_citations(&[("Docs".into(), "https://example.com".into())]);
    assert!(cites.contains("[1] Docs — https://example.com"));
}
