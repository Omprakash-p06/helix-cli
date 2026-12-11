# Helix CLI v2.0 — Master Refactoring & Architecture Plan

> **Canonical source of truth (authoritative).** This document is the final authority for the scope, architecture, engineering constraints, and target design of all upcoming `helix-cli` application work. Any conflicts with `.planning/PROJECT.md`, `.planning/ROADMAP.md`, `.planning/REQUIREMENTS.md`, ADRs, older notes, or agent memory must be resolved in favor of this file, and the conflict must be reported before implementation begins. `.planning/STATE.md` remains authoritative only for current execution status and phase progress. Changes to this plan require an explicit user decision and a conventional commit that updates this file; agents must not silently reinterpret it. Historical command examples (for example, the Phase 0 waves below) describe the intended work and may already be complete — check the repository and `.planning/STATE.md` for current status before executing them.

---

## 1. Project Name & Purpose

* **Project Name:** `helix-cli` (`v2.0.0`)
* **Project Purpose:** A single-binary, Rust-native, local-first AI CLI, OS assistant, and future GPUI desktop application. It profiles host hardware and power state, ranks the latest open-weight models by real `tok/s` + coding/math benchmarks, parses Hugging Face orchestration specs *before* downloading weights, auto-configures **Magnitude** (with `llama-server` fallback), and executes sandboxed OS/Git workflows within a strict laptop disk-space budget.

---

## 2. Phase 0: Slop-Code Purge & Disk-Space Reclamation Plan — **[COMPLETED]**

Because development happens on a laptop with limited disk space and AI coding agents will execute the refactor, **Phase 0 must be completed before writing any new features.**

### 2.1. Wave 1 — Agent Guardrails & Immediate Dead-File Deletion — **[COMPLETED]**
1. [x] **Install `ohmyrust` (`agnogad/ohmyrust`):**
   * Scaffolded strict `clippy.toml`, `[workspace.lints]` in `Cargo.toml`, `deny.toml`, `justfile`, and `.cargo/config.toml` (`mold` linker) at the workspace root.
   * Enforced `ohmyrust` audit and verification gates for all AI agents.
2. [x] **Delete dead files, duplicate directories, and legacy Web UI:**
   * Removed dead logs (`agent-rs/error.log`, `agent-rs/error.txt`), 0-byte SVGs (`docs/misc/architecture_2026-04-25.svg`, `docs/misc/architecture_2026-04-26.svg`), duplicate `agent-rs/.planning/`, and legacy React/Vite `web-ui/`.

### 2.2. Wave 2 — Disk-Space Protection for Rust Builds — **[COMPLETED]**
- [x] Lean `[profile.dev]`, `[profile.dev.package."*"]`, and `[profile.release]` configured in root `Cargo.toml`.
- [x] `cargo machete` passes with zero unused dependencies across the workspace.
- [x] `kache` installed as the sole `RUSTC_WRAPPER` and capped at `KACHE_MAX_SIZE=4GiB`.
- [x] **Integration-test consolidation:** Consolidated 28 integration test files into a single `crates/helix-cli/tests/integration/main.rs` binary (`autotests = false`), eliminating the multi-binary disk spike.

### 2.3. Wave 3 — Automated Dead-Code Sweep — **[COMPLETED]**
- [x] Added `#![deny(dead_code, unused_imports, unused_variables)]` to `crates/helix-core/src/lib.rs`, `crates/helix-cli/src/lib.rs`, `crates/helix-cli/src/main.rs`, and `crates/helix-gui/src/main.rs`.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passes with **0 errors and 0 warnings**.

### 2.4. Wave 4 — Break Up the 3 Monolith God-Files — **[COMPLETED]**

| Target File | Previous Size | Completed Refactoring |
| :--- | :--- | :--- |
| `tui.rs` | 79.7 KB | Split into `crates/helix-cli/src/tui/{mod.rs,render.rs,state.rs,events.rs,commands.rs,approval.rs,themes.rs,api.rs}` and deleted monolith `tui.rs`. |
| `tools.rs` | 36.0 KB | Split into `crates/helix-core/src/tools/{mod.rs,fs.rs,shell.rs}` with shared execution delegated through `agent_core/tool_runtime.rs`. |
| `main.rs` | 96.5 KB | Shrunk to 9 lines (`crates/helix-cli/src/main.rs`); extracted `cli.rs`, `app.rs`, `runtime_client.rs`, and `commands/{mod.rs,chat.rs,web.rs,audit.rs}`. |

### 2.5. Wave 5 — Workspace Split & Python Layer Deletion — **[WORKSPACE SPLIT COMPLETED; PYTHON REMOVAL DEFERRED TO PHASE 1]**
1. [x] Converted `agent-rs/` into the 3-crate root Cargo workspace (`crates/helix-core`, `crates/helix-cli`, `crates/helix-gui` stub) with `default-members = ["crates/helix-core", "crates/helix-cli"]`.
2. [ ] Delete the legacy Python wrapper layer (`scripts/`, `tests/`) once `helix-core/src/model_hub/` and `helix-core/src/runtime/magnitude.rs` pass all tests in Phase 1 (`v2.0.0`). (`setup.py` and `start.py` are already absent.)

---

## 3. Existing GitHub Applications & Reusable Components

| GitHub Repository | License / Lang | Exact Component to Reuse |
| :--- | :--- | :--- |
| **`magnitudedev/magnitude`** | Apache-2.0 / Rust | Primary headless inference runtime (`magnitude serve` on `:10100`). Provides on-device kernel tuning, GPU → RAM → NVMe SSD MoE streaming, `DFlash2` speculative decoding, and OpenAI/Anthropic-compatible APIs. |
| **`AlexsJones/llmfit`** | MIT / Rust | Hardware-to-model fit scoring (`hardware.rs`, `fit.rs`). Vendor its VRAM/RAM/MoE fit heuristics into `helix-core/src/model_hub/ranker.rs` or invoke `llmfit recommend --json`. |
| **`modelcontextprotocol/rust-sdk` (`rmcp`)** | MIT / Rust | Official Rust MCP SDK. Connects `helix-core` to `@modelcontextprotocol/server-git`, `server-filesystem`, and `server-github` without bespoke wrappers. |
| **`zed-industries/gpui`** + **`gpui-kit`** | Apache-2.0 / Rust | Standalone GPU-accelerated UI framework + 75+ components (virtualized lists, dockable panels, Rope + Tree-sitter code/diff viewer) for the future T3 Code-like `helix-gui`. |
| **`agnogad/ohmyrust`** | MIT / Node+Rust | Automated Rust linting, `target/` disk hygiene, and verification gate (`gate.mjs`) for AI coding agents. |
| **`kunobi-ninja/kache`** | Apache-2.0 / Rust | Content-addressed compiler cache and the single `RUSTC_WRAPPER`; deduplicates build artifacts across worktrees. Cap the local store with `KACHE_MAX_SIZE=4GiB` so the laptop drive stays bounded. |
| **`joshrotenberg/cratesio-mcp`** | MIT OR Apache-2.0 / Rust | API-only MCP server for crates.io versions and metadata; prevents agents from inventing outdated `Cargo.toml` versions with no local crate cache. |
| **`Aider-AI/aider`** | Apache-2.0 / Python | Architectural reference for Tree-sitter repo-map + per-change Git commit loops (upgrade existing `context/indexer.rs`). |
| **`ggml-org/llama.cpp`** | MIT / C++ | Fallback `llama-server` binary for model families Magnitude does not yet support with tuned kernels. |

*(Explicitly skipped: `GoogleChrome/modern-web-guidance-src` because `web-ui/` is being deleted in favor of GPUI; `finiteloop/truss` because it is an experimental language with no Rust/GPUI/MCP ecosystem.)*

---

## 4. Functional & Non-Functional Requirements

### Functional Requirements
* **FR-1 (Hardware, Disk & Power Profiler):** Detect CPU cores/ISA, system RAM, GPU VRAM, free disk space (GB), and AC/battery power status.
* **FR-2 (Composite Model Ranker):** Maintain a versioned seed catalog (`crates/helix-core/data/model_catalog.json`) + `helix models sync` refresh (configurable manifest URL or Hugging Face Hub API `/api/models?filter=gguf&sort=downloads`) cached in `catalog.redb` (`CATALOG_MODELS`), with Coding (LiveCodeBench/SWE-bench) and Math (MATH/AIME) scores; rank compatible models via:
  $$\text{Score} = 0.40 \cdot \text{Norm}(\text{tok/s}) + 0.35 \cdot \text{Coding} + 0.25 \cdot \text{Math}$$
  Apply a $0.6\times$ penalty to SSD-offloaded MoE models when running on battery power. (See §7.2.1 for exact upstream sources and `redb` table schemas.)
* **FR-3 (Pre-Download Orchestration Spec Reader):** Fetch `config.json`, `tokenizer_config.json`, and `generation_config.json` from Hugging Face *before* downloading model weights to auto-detect `ToolCallFormat`, `max_context`, MoE status, and sampling parameters.
* **FR-4 (Managed Runtime & Smoke Probe):** Manage `magnitude serve` lifecycle on `127.0.0.1:10100`, run a 10-second live `tok/s` + 1-shot synthetic tool-call JSON probe, and auto-fallback to `llama-server` if unsupported or degraded.
* **FR-5 (Sandboxed OS & Git Review Agent — Phase 2):** Execute file edits, disk cleanup, `git commit`, PR creation, and iterative diff-based PR reviews via `rmcp` + `gix`, strictly gated by `security/policy.rs` and `agent_core/repair/snapshots.rs`.
* **FR-6 (T3 Code-Like GUI — Phase 3):** Provide a native 120 FPS desktop interface in `crates/helix-gui` using `gpui` + `gpui-kit` sharing `helix-core`.

### Non-Functional Requirements
* **NFR-1 (Strict Disk Budget):** Repo + Rust debug `target/` must stay `< 2.5 GB`. Model downloader must hard-abort if `free_disk_gb - model_size_gb < 5.0`.
* **NFR-2 (Zero-Leak Privacy):** 100% local inference. Outbound network calls are strictly restricted to explicit HF metadata syncs, model downloads, and opt-in GitHub PR operations.
* **NFR-3 (Latency):** CLI cold start `< 150 ms`; hardware profile + cached `redb` model ranking `< 1.5 s`.
* **NFR-4 (Safety & Auditability):** Every mutating OS/Git tool call requires explicit TUI/GUI approval and writes an immutable entry to `audit.rs`.
* **NFR-5 (Stack Freshness):** Automated weekly dependency updates via Renovate with CI regression gates.

---

## 5. Dependencies & Version Progression

### Workspace Version Progression (`[workspace.package] version`)
* **Current (`Cargo.toml` baseline):** `0.1.0`
* **Target progression:** `2.0.0-alpha.1` (Phase 0 tag) → `2.0.0` (Phase 1) → `2.1.0` (Phase 2) → `2.2.0` (Phase 3)

### Reconciled Workspace Root `Cargo.toml`
Pinned versions below preserve existing `Cargo.toml` floors (never downgrade `sysinfo` or `rusqlite`) while separating Phase 1 prep-PR upgrades and new Phase 1–2 crates (checked via `cratesio-mcp`):

```toml
[workspace]
resolver = "2"
members = ["crates/helix-core", "crates/helix-cli", "crates/helix-gui"]
default-members = ["crates/helix-core", "crates/helix-cli"]

[workspace.package]
version = "2.0.0-alpha.1" # -> "2.0.0" (Phase 1) -> "2.1.0" (Phase 2) -> "2.2.0" (Phase 3)
edition = "2024"

[workspace.dependencies]
# --- Already pinned in Cargo.toml (preserve current floors) ---
async-trait = "0.1"
bollard = "0.20.2"
chrono = "0.4.44"
clap = { version = "4.5", features = ["derive"] }
futures-util = "0.3"
ignore = "0.4"
rusqlite = { version = "0.39.0", features = ["bundled"] } # Retained ONLY for context/ FTS5 & audit.rs
serde = { version = "1.0.228", features = ["derive"] }
serde_json = "1.0.149"
sysinfo = "0.38.4"
tokio = { version = "1.43.0", features = ["rt-multi-thread", "macros", "sync", "time", "net", "io-util"] }
tree-sitter = "0.24"
tree-sitter-rust = "0.23"

# --- Phase 1 Prep PR upgrades & removals ---
# reqwest: switch from default native-tls to pure-Rust rustls-tls to drop openssl-sys
reqwest = { version = "0.12.9", default-features = false, features = ["json", "rustls-tls", "stream"] }
ratatui = "0.29"    # Upgrade from current 0.26 in dedicated Phase 1 prep PR
crossterm = "0.28"  # Upgrade from current 0.27 in dedicated Phase 1 prep PR (verify tui-input compat)
# Remove in Phase 1 (Wave 5.2): `axum = "0.7"` and `tower-http = "0.5"` (deleted with server.rs & commands/web.rs)

# --- New crates for Phase 1 (model_hub/ & runtime/) ---
redb = "5.0"                                                                  # Pure-Rust KV store (~/.local/share/helix/catalog.redb)
minijinja = "3.1"                                                             # Native HF Jinja2 chat template parser
eventsource-stream = "0.2"                                                    # SSE streaming for :10100 runtime
anyhow = "1.0"
thiserror = "2.0"

# --- New crates for Phase 2 (MCP harness, git review, AST search) ---
rmcp = { version = "3.13", features = ["client", "transport-child-process"] }
gix = { version = "0.91", default-features = false, features = ["status", "diff"] }
grep-searcher = "0.1"
ast-grep-core = "0.51"
```

### `crates/helix-gui/Cargo.toml` (Phase 3 — Isolated from CLI builds)
```toml
[dependencies]
helix-core = { path = "../helix-core" }
gpui-kit = "0.13" # Umbrella crate pinning matching gpui + gpui-base + gpui-component + assets (no standalone gpui pin)
```

### External Managed Binaries
* `magnitude` (`>= 0.3.25`, Apache-2.0)
* `llama-server` (optional fallback)

---

## 6. API Keys Documentation

* **Core Local Operation:** **None.** Local inference via Magnitude requires zero API keys.
* **Optional Environment Variables (stored in OS keyring or `.env`, never committed to Git):**
  * `HF_TOKEN`: Optional. Only required to download gated Hugging Face repositories (e.g., Llama family) or to avoid anonymous rate limits during `spec_reader` metadata fetches.
  * `GITHUB_TOKEN`: Optional (Phase 2). Required only for `helix pr create` and `helix pr review`. Minimum PAT scopes: `repo`, `pull_requests:write`.

---

## 7. Functions Definition (Concrete Rust Implementations)

### 7.1. Hardware & Power Profiler (`crates/helix-core/src/model_hub/profiler.rs`)
```rust
use sysinfo::{Disks, System};

#[derive(Debug, Clone)]
pub struct HardwareProfile {
    pub cpu_cores: usize,
    pub ram_gb: f32,
    pub vram_gb: f32,
    pub free_disk_gb: f32,
    pub on_battery: bool,
}

pub fn detect_hardware() -> HardwareProfile {
    let mut sys = System::new_all();
    sys.refresh_all();

    let ram_gb = sys.total_memory() as f32 / (1024.0 * 1024.0 * 1024.0);
    let disks = Disks::new_with_refreshed_list();
    let free_disk_gb = disks
        .iter()
        .map(|d| d.available_space())
        .max()
        .unwrap_or(0) as f32
        / (1024.0 * 1024.0 * 1024.0);

    HardwareProfile {
        cpu_cores: sys.cpus().len(),
        ram_gb,
        vram_gb: detect_gpu_vram_gb(), // Probes nvidia-smi / rocm-smi / Apple unified memory
        free_disk_gb,
        on_battery: detect_on_battery(), // Reads /sys/class/power_supply or platform API
    }
}
```

### 7.2. Pre-Download Orchestration Spec Reader (`crates/helix-core/src/model_hub/spec_reader.rs`)
```rust
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCallFormat {
    OpenAiJson,
    HermesXml,
    QwenXml,
    LlamaJson,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationProfile {
    pub repo_id: String,
    pub max_context: usize,
    pub is_moe: bool,
    pub tool_format: ToolCallFormat,
    pub temperature: f32,
    pub top_p: f32,
}

pub async fn fetch_orchestration_spec(
    client: &reqwest::Client,
    repo_id: &str,
    hf_token: Option<&str>,
) -> Result<OrchestrationProfile> {
    let get_json = |file: &str| async move {
        let mut req = client.get(format!("https://huggingface.co/{repo_id}/resolve/main/{file}"));
        if let Some(tok) = hf_token {
            req = req.bearer_auth(tok);
        }
        Ok::<serde_json::Value, anyhow::Error>(req.send().await?.error_for_status()?.json().await?)
    };

    let config = get_json("config.json").await?;
    let tok_cfg = get_json("tokenizer_config.json").await?;
    let gen_cfg = get_json("generation_config.json").await.unwrap_or_default();

    let template = tok_cfg["chat_template"].as_str().unwrap_or("");
    let tool_format = if template.contains("<tool_call>") {
        ToolCallFormat::HermesXml
    } else if template.contains("tools") && template.contains("function") {
        ToolCallFormat::OpenAiJson
    } else {
        ToolCallFormat::None
    };

    Ok(OrchestrationProfile {
        repo_id: repo_id.to_string(),
        max_context: config["max_position_embeddings"].as_u64().unwrap_or(8192) as usize,
        is_moe: config.get("num_local_experts").is_some() || config.get("n_routed_experts").is_some(),
        tool_format,
        temperature: gen_cfg["temperature"].as_f64().unwrap_or(0.6) as f32,
        top_p: gen_cfg["top_p"].as_f64().unwrap_or(0.95) as f32,
    })
}
```

### 7.2.1 Benchmark & Catalog Data Sources + `redb` Schema (`crates/helix-core/src/model_hub/catalog.rs`)

#### Upstream Data Sources
1. **Curated Benchmark Manifest (checked in + remote sync):**
   * Ship a versioned seed catalog at `crates/helix-core/data/model_catalog.json` containing top open-weight models with:
     * `repo_id`, `family`, `param_count_b`, `active_params_b`, `quant_sizes_gb`, `coding_score` (LiveCodeBench / SWE-bench), `math_score` (MATH / AIME), `min_vram_gb`, and `requires_ssd_offload`.
   * `helix models sync` refreshes `CATALOG_MODELS` from a configurable manifest URL (`HELIX_CATALOG_URL` or config file) or falls back to the Hugging Face Hub API (`GET https://huggingface.co/api/models?filter=gguf&sort=downloads`) merged with seed benchmark scores.
2. **Pre-Download Spec Cache:**
   * `spec_reader::fetch_orchestration_spec` fetches `config.json`, `tokenizer_config.json`, and `generation_config.json` from `https://huggingface.co/{repo_id}/resolve/main/{file}` and caches the parsed `OrchestrationProfile` in `redb` with a **7-day (`604_800s`) TTL**.

#### Exact `redb` Tables (`~/.local/share/helix/catalog.redb`)
```rust
use redb::TableDefinition;

/// Key: `repo_id` (e.g. "Qwen/Qwen2.5-Coder-32B-Instruct-GGUF")
/// Value: JSON-serialized `ModelCandidate` (including benchmark & quant metadata)
pub const CATALOG_MODELS: TableDefinition<&str, &[u8]> = TableDefinition::new("catalog_models");

/// Key: `repo_id`
/// Value: JSON-serialized `CachedSpec { fetched_at_unix: u64, profile: OrchestrationProfile }` (7-day TTL)
pub const ORCHESTRATION_SPECS: TableDefinition<&str, &[u8]> = TableDefinition::new("orchestration_specs");

/// Key: `"{repo_id}@{runtime}"` (e.g. "Qwen/Qwen2.5-Coder-32B-Instruct-GGUF@magnitude")
/// Value: JSON-serialized `ProbeResult { tok_per_sec: f32, tool_call_ok: bool, measured_at_unix: u64 }`
pub const LOCAL_PROBES: TableDefinition<&str, &[u8]> = TableDefinition::new("local_probes");
```

### 7.3. Composite Model Ranker (`crates/helix-core/src/model_hub/ranker.rs`)
```rust
use super::profiler::HardwareProfile;

#[derive(Debug, Clone)]
pub struct ModelCandidate {
    pub repo_id: String,
    pub size_gb: f32,
    pub est_tok_per_sec: f32,
    pub coding_score: f32, // 0.0..=100.0
    pub math_score: f32,   // 0.0..=100.0
    pub requires_ssd_offload: bool,
}

pub fn rank_models(hw: &HardwareProfile, models: &[ModelCandidate]) -> Vec<(String, f32)> {
    const DISK_SAFETY_BUFFER_GB: f32 = 5.0;

    let mut scored: Vec<(String, f32)> = models
        .iter()
        .filter(|m| m.size_gb + DISK_SAFETY_BUFFER_GB <= hw.free_disk_gb)
        .filter(|m| m.size_gb <= hw.vram_gb + hw.ram_gb || m.requires_ssd_offload)
        .map(|m| {
            let speed_norm = (m.est_tok_per_sec / 100.0).min(1.0) * 100.0;
            let mut score = 0.40 * speed_norm + 0.35 * m.coding_score + 0.25 * m.math_score;
            if hw.on_battery && m.requires_ssd_offload {
                score *= 0.60; // Mitigate 4.9x SSD MoE energy penalty on battery
            }
            (m.repo_id.clone(), score)
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored
}
```

### 7.4. Magnitude Runtime & Tool-Call Probe (`crates/helix-core/src/runtime/magnitude.rs`)
* `pub async fn ensure_magnitude_running(model: &str, profile: &OrchestrationProfile) -> Result<String>` — Checks `GET http://127.0.0.1:10100/v1/models`; if down, spawns `magnitude serve --model <model>`, polls readiness with timeout, and triggers `probe::verify_tool_calling()`.
* `pub async fn verify_tool_calling(endpoint: &str, model: &str) -> Result<ProbeReport>` — Sends a 1-shot synthetic `get_disk_usage` tool schema, measures real `tok/s`, and verifies valid JSON tool call output.

### 7.5. Iterative Git Reviewer (`crates/helix-core/src/agent_core/git_reviewer.rs` — Phase 2)
* `pub async fn review_diff(repo_path: &Path, base_ref: &str, head_ref: &str) -> Result<Vec<ReviewComment>>` — Uses `gix` to extract diff hunks, enriches with AST context via `ast-grep-core`, and returns structured line-level review comments.

---

## 8. Project Tree Definition (Target Clean Workspace)

```text
helix-cli/
├── Cargo.toml                     # Workspace root (default-members = helix-core, helix-cli)
├── clippy.toml                    # Scaffolded by ohmyrust
├── deny.toml                      # License & vulnerability bans
├── renovate.json                  # Weekly grouped dependency updates (Phase 1)
├── deploy/
│   └── Dockerfile                 # Multi-stage distroless image (Deferred to v2.1.0)
├── .github/workflows/
│   ├── ci.yml                     # fmt, clippy, test, cargo-audit, cargo-machete, ohmyrust audit
│   └── release.yml                # cargo-dist stripped binaries on v* tags (Phase 1)
├── docs/adr/
│   ├── 001-magnitude-runtime.md
│   ├── 002-python-and-webui-removal.md
│   ├── 003-mcp-tool-harness.md
│   └── 004-gpui-workspace-isolation.md
└── crates/
    ├── helix-core/
    │   ├── Cargo.toml
    │   ├── data/
    │   │   └── model_catalog.json # Seed open-weight model catalog + benchmark scores
    │   ├── src/
    │   │   ├── lib.rs
    │   │   ├── config.rs
    │   │   ├── audit.rs           # Keeps rusqlite (tamper-evident hash-chained logs)
    │   │   ├── model_hub/
    │   │   │   ├── mod.rs
    │   │   │   ├── profiler.rs
    │   │   │   ├── spec_reader.rs
    │   │   │   ├── catalog.rs     # Pure-Rust redb cache (~/.local/share/helix/catalog.redb)
    │   │   │   └── ranker.rs
    │   │   ├── runtime/           # Replaces legacy helix-cli/src/runtime_client.rs
    │   │   │   ├── mod.rs
    │   │   │   ├── magnitude.rs
    │   │   │   ├── llamacpp.rs
    │   │   │   └── probe.rs
    │   │   ├── tools/             # Split from legacy 36KB tools.rs
    │   │   │   ├── mod.rs
    │   │   │   ├── fs.rs
    │   │   │   ├── shell.rs
    │   │   │   └── mcp_bridge.rs  # Phase 2 (rmcp)
    │   │   ├── agent_core/        # diagnostics/, repair/, routing/, git_reviewer.rs (Phase 2)
    │   │   ├── context/           # indexer.rs, memory.rs (keeps rusqlite FTS5), retrieval.rs
    │   │   └── security/
    │   │       ├── sandbox.rs
    │   │       ├── capabilities.rs
    │   │       └── policy/        # Split from >800-LOC policy.rs: mod.rs, rules.rs, path_guard.rs
    │   └── tests/
    ├── helix-cli/
    │   ├── Cargo.toml             # Binary: helix-agent (expose/alias `helix` CLI surface in Phase 1)
    │   ├── src/
    │   │   ├── main.rs            # < 150 lines (currently 9 lines)
    │   │   ├── cli.rs
    │   │   ├── commands/          # mod.rs, chat/{mod,session_loop,tool_dispatch,format}.rs, audit.rs, doctor.rs, models.rs, review.rs (Phase 2)
    │   │   └── tui/               # mod.rs, runner.rs, render.rs, widgets/{chat,status,palette,approval}.rs, state.rs, events.rs, commands.rs, approval.rs, themes.rs, api.rs
    │   └── tests/integration/     # Consolidated single binary (`autotests = false`)
    └── helix-gui/                 # Phase 3: gpui-kit (excluded from default-members)
        ├── Cargo.toml
        └── src/main.rs
```

---

## 9. Test Cases & Expected Output

| Test File | Scenario | Expected Output |
| :--- | :--- | :--- |
| `tests/model_hub_disk_guard.rs` | `free_disk_gb = 8.0`, model `size_gb = 6.0` | `rank_models` excludes the model (`6.0 + 5.0 > 8.0`). |
| `tests/model_hub_battery.rs` | `on_battery = true`, compare dense 8B vs. SSD-offloaded MoE 35B with equal base scores | Dense 8B ranks higher because SSD-offloaded MoE receives $0.60\times$ battery penalty. |
| `tests/spec_reader_parsing.rs` | Mock HF `tokenizer_config.json` containing `<tool_call>` | Returns `ToolCallFormat::HermesXml` and `max_context` without downloading weights. |
| `tests/magnitude_probe.rs` | Mock `:10100/v1/chat/completions` returning malformed tool JSON | `verify_tool_calling` returns `ToolCalling::Degraded` and triggers grammar-constrained fallback. |
| `tests/git_reviewer_diff.rs` | 3-hunk `gix` diff containing an `.unwrap()` and hardcoded secret | Emits 2 structured `ReviewComment` items mapped to exact file paths and line numbers. |

---

## 10. Git Commit & PR Standards

* **Commit Format:** Conventional Commits (`feat(model-hub): add HF spec_reader`, `refactor(tui): dissolve monolith tui.rs`, `chore(cleanup): remove legacy python scripts`).
* **Branch Naming:** `refactor/slop-purge`, `feat/model-hub`, `feat/magnitude-runtime`, `feat/gpui-shell`.
* **PR Gate (Mandatory for Humans & AI Agents):**
  1. `ohmyrust` `gate.mjs` passes (0 warnings under `cargo clippy --all-targets -- -D warnings`).
  2. `cargo fmt --check` passes.
  3. `cargo test --workspace` passes.
  4. Any PR touching `runtime/`, `security/`, or storage schemas must include or update an ADR in `docs/adr/`.

---

## 11. CI/CD Pipeline Standards

CI and release jobs follow the concrete artifact specs in **§19**:
* **PR & Push Gate (`.github/workflows/ci.yml`):** Installs `clang` + `mold`, caches with `Swatinem/rust-cache@v2`, runs `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo machete`, `rustsec/audit-check@v2`, and `ohmyrust audit --cwd . --format github`. Drop `test-python` once Wave 5.2 deletes `scripts/` and `tests/`.
* **Dependency Freshness (`renovate.json`):** Weekly grouped Rust & GitHub Actions PRs (see §19.2).
* **Release (`.github/workflows/release.yml` on tag `v*`):** Uses `cargo-dist` to build stripped static binaries for `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`, and `x86_64-pc-windows-msvc` (see §19.4).

---

## 12. Architecture Decision Records (ADRs)

* **ADR-001 (Magnitude as Primary Runtime):** Selected over Ollama/`llama.cpp` for on-device kernel tuning, GPU-RAM-SSD MoE streaming, and prefix caching. Mitigated by keeping `llama-server` as an automatic fallback.
* **ADR-002 (Delete Python Layer & Legacy Web UI):** Eliminates dual-runtime maintenance, `venv` and `node_modules` disk bloat (~500MB+), and ships `helix-cli` as a single native binary.
* **ADR-003 (MCP via `rmcp` + `gix` for OS & Git Tools):** Standardizes tool execution across open-weight models and eliminates C `libgit2` build overhead.
* **ADR-004 (Isolate GPUI in `crates/helix-gui`):** Keeps `default-members` limited to `helix-core` and `helix-cli` so heavy GPU/windowing crates never slow down daily CLI builds or bloat `target/`.

---

## 13. Deployment Platform

* **Primary (`v2.0.0`):** Native single binary distributed via **GitHub Releases** (`cargo-dist`), **Cargo** (`cargo install helix-cli`), and **Homebrew**.
* **Secondary (Headless/Remote — Deferred to `v2.1.0`):** Minimal distroless **Docker** image (`ghcr.io/omprakash-p06/helix-cli` built from `deploy/Dockerfile`) for running `helix` + `magnitude serve` on remote Linux workstations. Explicitly out of scope for `v2.0.0`.

---

## 14. Phased Release Plan & Milestones

Delivery is organized as four tagged milestones. A tag is cut only when every exit criterion below is verified and the Section 8 quality gates pass; never tag a branch that has not met them. Record the exact commands and results for each gate.

### 14.1 `v2.0.0-alpha.1` — Slop Purge & Workspace Split — **[READY]**

**Exit criteria**
- [x] Dead files (`error.log`, `error.txt`, 0-byte SVGs), `web-ui/`, and the duplicate `agent-rs/.planning/` are removed; the root `.planning/` remains canonical.
- [x] `main.rs` is `< 150` lines (9 lines), and `tui.rs` and `tools.rs` are split into their module directories.
- [x] A 3-crate Cargo workspace exists at root: `crates/helix-core`, `crates/helix-cli`, and a `crates/helix-gui` stub that is excluded from `default-members`.
- [x] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo machete` pass with **0 warnings**. (Legacy `ohmyrust audit` pre-existing `SILENT_ERROR_DROP` / `RAW_BOOL_PARAM` items remain tracked for Phase 1–2 remediation.)

**Git tag:** `v2.0.0-alpha.1`

### 14.2 `v2.0.0` — Hardware-Adaptive Local Runtime

**Exit criteria**
- `model_hub/` is complete (`profiler.rs`, `spec_reader.rs`, `ranker.rs`, `catalog.rs` `redb` tables, `data/model_catalog.json`) and `helix doctor` / `helix models` contracts (§18) pass tests.
- `runtime/` is complete (`magnitude.rs` on `:10100`, `llamacpp.rs` fallback, `probe.rs` 10-second `tok/s` + 1-shot tool-call verification), replacing `helix-cli/src/runtime_client.rs`.
- Wave 5.2 cleanup is complete: `scripts/`, `tests/`, `server.rs`, `commands/web.rs`, `axum`, and `tower-http` removed; `reqwest` switched to `rustls-tls` (§16).
- Code hygiene targets (§17) met: `chat.rs`, `tui/`, and `policy.rs` split below 500 LOC/file and `ohmyrust audit --cwd .` passes with **0 errors**.
- `docs/adr/001`–`004`, `renovate.json`, updated `.github/workflows/ci.yml`, and `.github/workflows/release.yml` (`cargo-dist` single-binary release) are live (§19).

**Git tag:** `v2.0.0`

### 14.3 `v2.1.0` — OS & Git Review Agent

**Exit criteria**
- `rmcp` client integrated with the official MCP servers `server-filesystem`, `server-git`, and `server-github`.
- `gix` (gitoxide) diff parser wired into `agent_core/git_reviewer.rs` and exposed via `helix review` (§18.3).
- Every reviewer action is gated by `security/policy/` + `tui/approval.rs` + `agent_core/repair/snapshots.rs` + `audit.rs`.
- Minimal distroless Docker image (`deploy/Dockerfile` → `ghcr.io/omprakash-p06/helix-cli`) implemented and published.

**Git tag:** `v2.1.0`

### 14.4 `v2.2.0` — Native GPUI Desktop App

**Exit criteria**
- `crates/helix-gui` implemented with `gpui-kit` providing a T3 Code-style dockable workspace, streaming chat/tool log, and inline diff viewer.
- Headless UI interaction tests run in CI without a display server.

**Git tag:** `v2.2.0`

---

## 15. GPUI Desktop Implementation Plan (`crates/helix-gui`)

The desktop UI follows the architecture below. Any agent writing UI code in this crate must also read `.agents/skills/gpui-taste/SKILL.md` before changing views, themes, layouts, or interactions.

### 15.1 Crate Stack

Depend on the umbrella **`gpui-kit`** crate. It pins matching `gpui` snapshots together with `gpui-base`, `gpui-component`, and default icons, so `helix-gui` never drifts onto mismatched GPUI versions. Do not add independent `gpui` or component-crate pins that can diverge from that set. `helix-gui` remains excluded from `default-members` in the root `Cargo.toml`.

### 15.2 Pane Layout (`DockArea` + `TabGroup`)

- **Left sidebar (`ResizableState`):** Use min/preferred/max width constraints — never raw `%` widths. Contains the repo tree (`TreeState`), an active model / VRAM / battery telemetry badge, and the session list.
- **Center primary pane:** Streaming chat and tool-execution log rendered with `VirtualList` for 120 FPS scrolling. Mutating OS/Git tools surface explicit approval cards before execution.
- **Right / split inspector pane (`EditorState`):** Rope + Tree-sitter code/diff viewer for reviewing agent edits and Git PR hunks.

### 15.3 State & Render Discipline

- Keep fine-grained GPUI `Entity` boundaries around fast-changing areas — token stream, scroll region, telemetry — so `cx.notify()` repaints only the dirty pane.
- Connect to `helix-core` through async Tokio channels bridged into GPUI's foreground executor; do not block the UI thread on core work.

### 15.4 Testing

- Write headless interaction tests with `gpui_kit::test` covering keyboard shortcuts, Escape overlay dismissal, and approval button states.
- These tests must run in CI without a display server.

---

## 16. v1 Legacy Migration & Deprecation Matrix

This matrix resolves every remaining v1 vs. v2 overlap in `Cargo.toml` and `crates/`:

| Legacy Component / Dep | Current Location / Pin | Target Phase | Migration / Deprecation Action |
| :--- | :--- | :--- | :--- |
| **`rusqlite` (SQLite + FTS5)** | `Cargo.toml`, `crates/helix-core/src/context/{indexer.rs, memory.rs}`, `audit.rs` | Keep in `v2.0+` (Split storage) | **Keep `rusqlite`** in `context/` (FTS5 full-text search) and `audit.rs` (existing tamper-evident hash-chained tables). Use pure-Rust **`redb`** (`~/.local/share/helix/catalog.redb`) for all new Phase 1+ caches (`model_hub/catalog.rs`). Never introduce new SQLite dependencies. |
| **Legacy Web Server (`server.rs`, `commands/web.rs`)** | `crates/helix-cli/src/server.rs`, `commands/web.rs`, `axum = "0.7"`, `tower-http = "0.5"` | Phase 1 (Wave 5.2) | Delete `server.rs`, `commands/web.rs`, and remove `axum` + `tower-http` from root `Cargo.toml` and `crates/helix-cli/Cargo.toml` (`web-ui/` is already deleted, and `helix-gui` calls `helix-core` in-process). |
| **CLI Runtime Client (`runtime_client.rs`)** | `crates/helix-cli/src/runtime_client.rs` | Phase 1 (`v2.0.0`) | Replace with `crates/helix-core/src/runtime/{mod.rs, magnitude.rs, llamacpp.rs, probe.rs}`; wire `commands/chat.rs` and `tui/` to `helix-core::runtime`, then delete `crates/helix-cli/src/runtime_client.rs`. |
| **TLS Stack (`reqwest` default features)** | `Cargo.toml`: `reqwest = { version = "0.12.9", features = ["json", "stream"] }` | Phase 1 Prep PR | Switch to `default-features = false, features = ["json", "rustls-tls", "stream"]` to drop `native-tls` / `openssl-sys` and eliminate `OPENSSL_SYS_DEP` warnings. |
| **Python Layer (`scripts/`, `tests/`)** | Repo root `scripts/`, `tests/`, `test-python` CI job | Phase 1 (Wave 5.2) | Delete `scripts/`, `tests/`, and remove `test-python` from `.github/workflows/ci.yml` once `model_hub/` and `runtime/` pass all Phase 1 Rust tests. |
| **TUI Crate Upgrades (`ratatui`, `crossterm`)** | `Cargo.toml`: `ratatui = "0.26"`, `crossterm = "0.27"` | Phase 1 Prep PR | Upgrade `ratatui` `0.26 → 0.29` and `crossterm` `0.27 → 0.28` in a dedicated prep PR (checking `tui-input` compatibility) before building new `models`/`doctor` views. |
| **Distroless Docker Image (`deploy/Dockerfile`)** | Not yet created | Deferred to `v2.1.0` | Explicitly deferred out of `v2.0.0` (`v2.0.0` ships native `cargo-dist` single binaries only; `deploy/Dockerfile` + `ghcr.io/omprakash-p06/helix-cli` workflow land in `v2.1.0`). |

---

## 17. Code Hygiene & Monolith Split Schedule

Before starting Phase 1 feature modules, resolve the remaining legacy `ohmyrust` findings (`86` errors, `55` warnings baseline) and >800-LOC files on dedicated cleanup PRs:

| Current File | Current LOC / Size | Target Split Layout (Each File `< 500` LOC) | Notes / Target Hygiene Fixes |
| :--- | :--- | :--- | :--- |
| `crates/helix-cli/src/commands/chat.rs` | `1,512` LOC (~73 KB) | `crates/helix-cli/src/commands/chat/{mod.rs, session_loop.rs, tool_dispatch.rs, format.rs}` | Replace silent `let _ = ...` channel/IO drops (`SILENT_ERROR_DROP`) with explicit error/debug handling and deduplicate repeated prompt/stream formatting. |
| `crates/helix-cli/src/tui/mod.rs` & `render.rs` | `1,282` LOC (~50 KB) + `934` LOC (~33 KB) | Extract widgets to `tui/widgets/{chat.rs, status.rs, palette.rs, approval.rs}` and move event loop to `tui/runner.rs` | Move blocking filesystem/process calls off the async loop (`spawn_blocking` / `tokio::fs`), bound TUI channels where applicable, and resolve `SILENT_ERROR_DROP`. |
| `crates/helix-core/src/security/policy.rs` | `813` LOC (~25 KB) | `crates/helix-core/src/security/policy/{mod.rs, rules.rs, path_guard.rs}` | Separate policy data types/verdicts (`mod.rs`), command rules (`rules.rs`), and workspace path canonicalization (`path_guard.rs`). |

### Milestone `ohmyrust audit --cwd .` Error-Count Targets
* **Phase 0 Baseline (Current):** `86` errors, `55` warnings (`0` `PROD_UNWRAP` regressions).
* **After `chat.rs` split + `server.rs` removal:** `<= 40` errors.
* **Before tagging `v2.0.0`:** **`0` errors** (`SILENT_ERROR_DROP`, `HARDCODED_SECRET`, `PROD_UNWRAP`, `MUTEX_ACROSS_AWAIT`, `UNDOCUMENTED_UNSAFE` all resolved) and all `> 800` LOC production files eliminated.

---

## 18. CLI Command & JSON Output Contracts (`doctor`, `models`, `review`)

> **Binary Naming Note:** `crates/helix-cli/Cargo.toml` currently names the binary `helix-agent`. In Phase 1, expose/alias `helix` (either rename `[[bin]]` or provide both `helix` and `helix-agent` entry points) and wire these `clap` subcommands in `crates/helix-cli/src/cli.rs`.

### 18.1 `helix doctor [--probe-runtime] [--json]`
Checks host `HardwareProfile`, available disk space (warns if `free_disk_gb < 10.0`, fails if `free_disk_gb < 5.0`), and `magnitude` / `llama-server` binary availability. When `--probe-runtime` is set, connects to `http://127.0.0.1:10100` (or spawns managed runtime if configured) and executes the 10-second `tok/s` + 1-shot `get_disk_usage` JSON tool-call probe.
* **Exit Codes:**
  * `0`: Healthy (hardware & disk checks pass; runtime healthy or `--probe-runtime` omitted with runtime binary found)
  * `1`: Degraded / missing runtime (binary missing, `:10100` unreachable with `--probe-runtime`, or `ToolCalling::Degraded`)
  * `2`: Hardware / disk check failed (`free_disk_gb < 5.0` or profiler failure)
* **`--json` Payload Schema:**
  ```json
  {
    "status": "healthy | degraded | failed",
    "hardware": { "cpu_cores": 12, "ram_gb": 32.0, "vram_gb": 8.0, "free_disk_gb": 42.5, "on_battery": false },
    "disk_warning": false,
    "binaries": { "magnitude": "/usr/local/bin/magnitude", "llama_server": null },
    "probe": { "endpoint": "http://127.0.0.1:10100", "model": "...", "tok_per_sec": 34.2, "tool_call_ok": true }
  }
  ```

### 18.2 `helix models <subcommand> [--json]`
* **`helix models list [--use-case coding|math|general] [--limit N] [--json]`:**
  * Ranks cached `CATALOG_MODELS` (seeded from `model_catalog.json` if empty) using `ranker::rank_models` (`--use-case` adjusts weights/display; default weights `0.40` speed + `0.35` coding + `0.25` math, with `0.60x` SSD MoE battery penalty).
  * Output fields per candidate: `repo_id`, `fit_tier` (`vram | ram | ssd_offload | too_large`), `size_gb`, `est_tok_per_sec`, `coding_score`, `math_score`, `composite_score`, `battery_penalized`.
* **`helix models sync [--json]`:**
  * Fetches remote manifest (`HELIX_CATALOG_URL`) or HF Hub API (`/api/models?filter=gguf&sort=downloads`) and upserts into `CATALOG_MODELS` in `catalog.redb`. Returns `{ "updated_count": 42, "source": "...", "catalog_path": "..." }`.
* **`helix models inspect <repo_id> [--json]`:**
  * Calls `spec_reader::fetch_orchestration_spec` *without* downloading model weights (using `ORCHESTRATION_SPECS` 7-day cache unless expired) and outputs `OrchestrationProfile { repo_id, max_context, is_moe, tool_format, temperature, top_p }`.
* **`helix models pull <repo_id> [--json]`:**
  * Reads cached/live `OrchestrationProfile` and candidate size *before* download; **hard-aborts** with non-zero exit if `size_gb + 5.0 > hw.free_disk_gb`; pulls weights via `magnitude` only after pre-download checks succeed.
* **`helix models bench <repo_id> [--json]`:**
  * Runs `runtime/probe.rs` (`verify_tool_calling` + 10s `tok/s` measurement) and stores `ProbeResult` under `"{repo_id}@{runtime}"` in `LOCAL_PROBES`.

### 18.3 `helix review [--base <ref>] [--head <ref>] [--post-pr <number>] [--json]` *(Phase 2)*
* Uses `gix` to diff `--base` (default `origin/main`) against `--head` (default `HEAD`), enriches changed hunks with `ast-grep-core` AST context, and runs `agent_core::git_reviewer::review_diff`.
* **`--json` Payload Schema:**
  ```json
  [
    {
      "file": "crates/helix-core/src/example.rs",
      "line": 42,
      "severity": "error | warn | info",
      "message": "Production .unwrap() violates workspace policy; propagate with `?`.",
      "suggested_patch": "..."
    }
  ]
  ```
* **Safety Gate:** When `--post-pr <number>` is passed, **every** outbound PR review post MUST pass `security/policy.rs`, display a confirmation prompt in `tui/approval.rs` (or CLI HITL prompt), and record an audit entry in `audit.rs` before calling `server-github` via `rmcp`.

---

## 19. Missing Repository, ADR & CI/CD Artifact Specs

### 19.1 Architecture Decision Records (`docs/adr/`)
Required files (5-line Context / Decision / Consequences summaries for authoring):

1. **`docs/adr/001-magnitude-runtime.md`**
   * **Context:** Local coding agents require high-throughput tool calling and large-model execution on consumer laptops with limited VRAM and disk.
   * **Decision:** Use `magnitude serve` (`127.0.0.1:10100`) as the primary managed runtime (kernel tuning, GPU→RAM→SSD MoE streaming, `DFlash2`) with `llama-server` as an automatic fallback gated by `probe.rs`.
   * **Consequences:** Single `:10100` OpenAI-compatible runtime surface with hardware-aware fallback; requires managing external `magnitude` binary health in `helix doctor`.
2. **`docs/adr/002-python-and-webui-removal.md`**
   * **Context:** Maintaining dual Rust + Python (`scripts/`) runtimes alongside a React/Vite `web-ui/` bloated repo disk usage (~500 MB+ deps) and split logic across languages.
   * **Decision:** Delete `web-ui/` in Phase 0, delete `scripts/` + Python `tests/` + `server.rs`/`commands/web.rs` in Phase 1 (Wave 5.2) once Rust `model_hub/` and `runtime/` pass tests, while keeping `rusqlite` strictly scoped to existing `context/` FTS5 + `audit.rs` and using `redb` for new caches.
   * **Consequences:** Single Rust binary (`cargo-dist`) and unified workspace CI; `test-python` CI job is removed at Wave 5.2 completion.
3. **`docs/adr/003-mcp-tool-harness.md`**
   * **Context:** Bespoke Rust wrappers for filesystem, Git, and GitHub operations duplicate protocol logic and pull C `libgit2` build overhead.
   * **Decision:** Adopt `rmcp` in `crates/helix-core/src/tools/mcp_bridge.rs` connected to `server-filesystem`, `server-git`, and `server-github`, paired with pure-Rust `gix` (`gitoxide`) for local diff inspection, all gated through `security/policy.rs`, `approval.rs`, `snapshots.rs`, and `audit.rs`.
   * **Consequences:** Standardized MCP tool schemas with zero `libgit2` C build cost and preserved HITL + snapshot safety guarantees.
4. **`docs/adr/004-gpui-workspace-isolation.md`**
   * **Context:** Desktop GPU/windowing crates (`gpui`, `gpui-kit`, Wayland/X11/Vulkan bindings) slow compilation and balloon `./target` on constrained laptops.
   * **Decision:** Isolate desktop UI in `crates/helix-gui`, exclude it from `default-members` in root `Cargo.toml`, and depend strictly on the umbrella `gpui-kit` crate plus `.agents/skills/gpui-taste/SKILL.md` rules.
   * **Consequences:** Everyday `cargo check`/`clippy`/`test` in `helix-core` and `helix-cli` stay fast and lean while allowing opt-in `cargo build -p helix-gui` for Phase 3 desktop builds.

### 19.2 `renovate.json` Spec
* Weekly schedule (`before 6am on monday`), timezone UTC.
* Group updates into two weekly PRs:
  1. `rust-workspace`: Cargo dependencies (`matchManagers: ["cargo"]`, `groupName: "Rust dependencies"`).
  2. `github-actions`: Workflow actions (`matchManagers: ["github-actions"]`, `groupName: "GitHub Actions"`).
* Enable Cargo lockfile maintenance (`lockFileMaintenance: { enabled: true }`) and require all CI checks (`ci.yml`) before auto-merge is considered (no unreviewed major bumps auto-merged).

### 19.3 `.github/workflows/ci.yml` Required Additions
Retain `clang` + `mold` setup, `dtolnay/rust-toolchain@stable`, and `Swatinem/rust-cache@v2`, and add:
1. **Unused dependency check:** `cargo machete` (install or cache `cargo-machete`; fail on any unused workspace dependency).
2. **Security advisory audit:** `uses: rustsec/audit-check@v2` with `token: ${{ secrets.GITHUB_TOKEN }}`.
3. **Static hygiene scan:** `ohmyrust audit --cwd . --format github` (emit GitHub annotations; enforce error ceiling per §17 milestone targets once installed in CI via Node/cargo).
*(Remove the `test-python` job cleanly when Wave 5.2 deletes `scripts/` and `tests/`.)*

### 19.4 `.github/workflows/release.yml` Spec (`v*` Tags)
* **Trigger:** `on.push.tags: ["v*"]`.
* **Tooling:** `cargo-dist` (`dist` plan + build/host/publish workflow).
* **Target Matrix:**
  * `x86_64-unknown-linux-gnu`
  * `aarch64-apple-darwin`
  * `x86_64-pc-windows-msvc`
* **Artifacts:** Stripped static CLI archives (`[profile.release]` with `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `opt-level = "z"`), SHA-256 checksums, and Homebrew formula tap update (when configured). Exclude `helix-gui` from CLI `v2.0.0` release binaries until `v2.2.0`.