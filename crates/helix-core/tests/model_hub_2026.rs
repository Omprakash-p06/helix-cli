//! Offline tests for 2026 Model Hub catalog, HF discovery, ranker fit modes, and reasoning streams.

use std::collections::BTreeMap;

use helix_core::model_hub::hf_discovery::{
    ModelTopology, adoption_score, auto_select_quant, discovery_url, parse_hf_models_json,
    remote_search_url,
};
use helix_core::model_hub::{
    FitMode, HardwareProfile, ModelRecord, classify_fit_mode, rank_catalog,
};
use helix_core::runtime::llamacpp::{GpuLaunchMode, LlamaServer};
use helix_core::stream::{ReasoningLevel, ReasoningSplitter, SplitChunk};
use serde_json::json;

#[test]
fn hf_discovery_uses_filter_gguf_filters_gated_and_scores_adoption() {
    let url = discovery_url("https://huggingface.co", Some("unsloth"), 20);
    assert!(url.contains("filter=gguf"));
    assert!(!url.contains("library=gguf"));
    assert!(url.contains("author=unsloth"));
    assert!(url.contains("expand[]=siblings"));

    let search = remote_search_url("https://huggingface.co", "qwen4", 15);
    assert!(search.contains("filter=gguf"));
    assert!(search.contains("search=qwen4"));

    let fixture = json!([
        {
            "id": "unsloth/Qwen4-35B-A3B-GGUF",
            "gated": false,
            "pipeline_tag": "text-generation",
            "downloads": 42000,
            "likes": 950,
            "trendingScore": 140.0,
            "gguf": { "architecture": "qwen4", "context_length": 262144, "total": 35000000000u64 },
            "siblings": [
                { "rfilename": "Qwen4-35B-A3B-UD-IQ2_XS.gguf", "size": 13400000000u64 },
                { "rfilename": "Qwen4-35B-A3B-UD-Q4_K_M.gguf", "size": 21200000000u64 },
                { "rfilename": "mmproj-F16.gguf", "size": 900000000u64 }
            ]
        },
        {
            "id": "meta-llama/Llama-4-Gated-GGUF",
            "gated": "manual",
            "downloads": 999999,
            "likes": 9999,
            "trendingScore": 500.0
        },
        {
            "id": "openai/whisper-large-v3-GGUF",
            "gated": false,
            "pipeline_tag": "automatic-speech-recognition",
            "downloads": 50000,
            "likes": 400,
            "trendingScore": 80.0
        }
    ]);

    let parsed = parse_hf_models_json(&fixture);
    assert_eq!(parsed.len(), 1);
    let qwen4 = &parsed[0];
    assert_eq!(qwen4.repo_id, "unsloth/Qwen4-35B-A3B-GGUF");
    assert!(qwen4.is_moe());
    assert!(qwen4.supports_ssd_engram);
    assert_eq!(qwen4.active_params_b, Some(3.0));
    assert!(qwen4.quant_sizes_gb.contains_key("UD-IQ2_XS"));
    assert!(qwen4.quant_sizes_gb.contains_key("UD-Q4_K_M"));

    let s = adoption_score(140.0, 42000, 950);
    assert!(s > 150.0);

    let tight_hw = HardwareProfile {
        cpu_cores: 8,
        ram_gb: 16.0,
        vram_gb: 4.0,
        free_disk_gb: 40.0,
        on_battery: false,
    };
    let mut quants = BTreeMap::new();
    quants.insert("UD-Q4_K_M".to_string(), 21.2);
    quants.insert("UD-IQ2_XS".to_string(), 13.4);
    let (picked, _) = auto_select_quant(&quants, &tight_hw, ModelTopology::Moe).unwrap();
    assert_eq!(picked, "UD-IQ2_XS");
}

#[test]
fn ranker_classifies_2026_models_on_4gb_vram_24gb_ram_39gb_free() -> anyhow::Result<()> {
    let hw = HardwareProfile {
        cpu_cores: 8,
        ram_gb: 24.0,
        vram_gb: 4.0,
        free_disk_gb: 39.0,
        on_battery: false,
    };
    let records: Vec<ModelRecord> =
        serde_json::from_str(include_str!("../data/model_catalog.json"))?;
    let ranked = rank_catalog(&hw, &records);

    // Smoke-test tiny model is excluded from primary recommendations
    assert!(!ranked.iter().any(|r| r.repo_id.contains("SmolLM2")));

    let find = |needle: &str| ranked.iter().find(|r| r.repo_id.contains(needle)).cloned();

    let qwen35_4b = find("Qwen3.5-4B").ok_or_else(|| anyhow::anyhow!("missing Qwen3.5-4B"))?;
    assert_eq!(qwen35_4b.fit_mode, FitMode::FullGpu);

    let gemma4_e4b = find("gemma-4-E4B").ok_or_else(|| anyhow::anyhow!("missing Gemma 4 E4B"))?;
    assert_eq!(gemma4_e4b.fit_mode, FitMode::HybridRam);

    let gemma4_26b =
        find("gemma-4-26B-A4B").ok_or_else(|| anyhow::anyhow!("missing Gemma 4 26B-A4B"))?;
    assert_eq!(gemma4_26b.fit_mode, FitMode::MoeExpertOffload);

    let qwen4_35b =
        find("Qwen4-35B-A3B").ok_or_else(|| anyhow::anyhow!("missing Qwen4-35B-A3B"))?;
    assert_eq!(qwen4_35b.fit_mode, FitMode::SsdEngram);
    assert!(qwen4_35b.fits_disk);

    // Tight disk (15 GB free) guards Qwen4-35B-A3B (13.4 + 5.0 = 18.4 > 15.0)
    let low_disk = HardwareProfile {
        free_disk_gb: 15.0,
        ..hw
    };
    let low_ranked = rank_catalog(&low_disk, &records);
    let qwen4_low = low_ranked
        .iter()
        .find(|r| r.repo_id.contains("Qwen4-35B-A3B"))
        .ok_or_else(|| anyhow::anyhow!("missing Qwen4 on low disk"))?;
    assert!(!qwen4_low.fits_disk);

    // Confirm classify_fit_mode directly for MoE expert offload launch args
    let server =
        LlamaServer::with_model_path("model.gguf".into()).with_fit_mode(FitMode::MoeExpertOffload);
    let args = server.build_launch_args("8080", "8192", 4, GpuLaunchMode::Enabled);
    assert!(args.windows(2).any(|w| w == ["-ot", ".ffn_.*_exps.=CPU"]));

    // Confirm classify_fit_mode is exported and works on Gemma 4 26B
    let gemma_rec = records
        .iter()
        .find(|r| r.repo_id.contains("gemma-4-26B-A4B"))
        .ok_or_else(|| anyhow::anyhow!("missing gemma record"))?;
    assert_eq!(
        classify_fit_mode(gemma_rec, &hw, 15.8),
        FitMode::MoeExpertOffload
    );
    Ok(())
}

#[test]
fn reasoning_splitter_handles_qwen_think_and_gemma4_channel_formats() {
    // Qwen <think>...</think>
    let mut qwen = ReasoningSplitter::default();
    let mut chunks = Vec::new();
    for piece in ["<thi", "nk>step 1", " step 2</th", "ink>Final answer."] {
        chunks.extend(qwen.push(piece));
    }
    chunks.extend(qwen.finish());
    let thought: String = chunks
        .iter()
        .filter_map(|c| match c {
            SplitChunk::Thought(s) => Some(s.as_str()),
            SplitChunk::Answer(_) => None,
        })
        .collect();
    let answer: String = chunks
        .iter()
        .filter_map(|c| match c {
            SplitChunk::Answer(s) => Some(s.as_str()),
            SplitChunk::Thought(_) => None,
        })
        .collect();
    assert_eq!(thought, "step 1 step 2");
    assert_eq!(answer, "Final answer.");

    // Gemma 4 <|channel>thought\n...<channel|>
    let mut gemma = ReasoningSplitter::default();
    let mut g_chunks = Vec::new();
    for piece in [
        "<|chan",
        "nel>thought\nLet me check ",
        "the math.<chan",
        "nel|>42 is the answer.",
    ] {
        g_chunks.extend(gemma.push(piece));
    }
    g_chunks.extend(gemma.finish());
    let g_thought: String = g_chunks
        .iter()
        .filter_map(|c| match c {
            SplitChunk::Thought(s) => Some(s.as_str()),
            SplitChunk::Answer(_) => None,
        })
        .collect();
    let g_answer: String = g_chunks
        .iter()
        .filter_map(|c| match c {
            SplitChunk::Answer(s) => Some(s.as_str()),
            SplitChunk::Thought(_) => None,
        })
        .collect();
    assert_eq!(g_thought, "Let me check the math.");
    assert_eq!(g_answer, "42 is the answer.");

    assert_eq!(ReasoningLevel::parse("xhigh"), Some(ReasoningLevel::XHigh));
    assert_eq!(
        ReasoningLevel::Off.template_kwargs()["enable_thinking"],
        false
    );
}

#[test]
fn qwen35_small_models_classify_as_full_gpu_on_4gb_vram_with_capped_kv() {
    use helix_core::model_hub::governor::HardwareGovernor;
    use helix_core::model_hub::profiler::select_best_vram_gb;

    // Select discrete 4 GB GPU over 512 MB AMD iGPU carveout
    assert!((select_best_vram_gb(&[0.5, 4.0]) - 4.0).abs() < f32::EPSILON);

    // ranking_profile preserves full 4 GB discrete VRAM even while another model uses 3 GB
    let gov = HardwareGovernor {
        hardware: HardwareProfile {
            cpu_cores: 8,
            ram_gb: 24.0,
            vram_gb: 4.0,
            free_disk_gb: 50.0,
            on_battery: false,
        },
        available_ram_gb: 11.0,
        available_vram_gb: Some(0.9),
        temperature_c: None,
        load_percent: 25.0,
    };
    let hw = gov.ranking_profile();
    assert!((hw.vram_gb - 4.0).abs() < f32::EPSILON);
    assert!((hw.ram_gb - 24.0).abs() < f32::EPSILON);

    for (repo_id, param_b, size_gb) in [
        ("unsloth/Qwen3.5-0.8B-GGUF", 0.8_f32, 0.5_f32),
        ("unsloth/Qwen3.5-2B-GGUF", 2.0_f32, 1.2_f32),
        ("unsloth/Qwen3.5-4B-GGUF", 4.0_f32, 2.7_f32),
    ] {
        let mut quants = BTreeMap::new();
        quants.insert("UD-Q4_K_XL".to_string(), size_gb);
        let record = ModelRecord {
            repo_id: repo_id.to_string(),
            gguf_repo: Some(repo_id.to_string()),
            fallback_gguf_repos: Vec::new(),
            family: "qwen3.5".to_string(),
            param_count_b: param_b,
            active_params_b: None,
            is_moe: false,
            supports_ssd_engram: false,
            context_length: Some(262_144),
            reasoning_format: Some("think_tag".to_string()),
            recommended_sampling: None,
            quant_sizes_gb: quants,
            coding_score: 76.0,
            math_score: 78.0,
            min_vram_gb: size_gb,
            tags: Vec::new(),
            trending_score: None,
            last_modified_epoch: None,
            source: Some("hf_discovery".to_string()),
        };
        assert_eq!(
            classify_fit_mode(&record, &hw, size_gb),
            FitMode::FullGpu,
            "{repo_id} ({size_gb} GB, 262K ctx) must classify as FullGpu on 4 GB VRAM"
        );
    }
}
