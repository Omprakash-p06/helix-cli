# Helix CLI v2.0 — Master Refactoring & Architecture Plan

> **Canonical source of truth (authoritative).** This document is the final authority for the scope, architecture, engineering constraints, and target design of all upcoming `helix-cli` application work. Any conflicts with `.planning/PROJECT.md`, `.planning/ROADMAP.md`, `.planning/REQUIREMENTS.md`, ADRs, older notes, or agent memory must be resolved in favor of this file, and the conflict must be reported before implementation begins. `.planning/STATE.md` remains authoritative only for current execution status and phase progress. Changes to this plan require an explicit user decision and a conventional commit that updates this file; agents must not silently reinterpret it. Historical command examples (for example, the Phase 0 waves below) describe the intended work and may already be complete — check the repository and `.planning/STATE.md` for current status before executing them.

---

## 1. Project Name & Purpose

* **Project Name:** `helix-cli` (`v2.0.0`)
* **Project Purpose:** A single-binary, Rust-native, local-first AI CLI, OS assistant, and future GPUI desktop application. It profiles host hardware and power state, ranks the latest open-weight models by real `tok/s` + coding/math benchmarks, parses Hugging Face orchestration specs *before* downloading weights, auto-configures **Magnitude** (with `llama-server` fallback), and executes sandboxed OS/Git workflows within a strict laptop disk-space budget.

---

## 2. Phase 0: Slop-Code Purge & Disk-Space Reclamation Plan

Because development happens on a laptop with limited disk space and AI coding agents will execute the refactor, **Phase 0 must be completed before writing any new features.**

### 2.1. Wave 1 — Agent Guardrails & Immediate Dead-File Deletion
1. **Install `ohmyrust` (`agnogad/ohmyrust`):**
   * Run `node bin/install.js` and `init.mjs` inside `agent-rs/` to scaffold strict `clippy.toml`, `[lints]` in `Cargo.toml`, and `deny.toml` (blocks `.unwrap()`, silent `as` casts, `std::sync::Mutex` across `.await`, and stacked `RUSTC_WRAPPER` conflicts).
   * Enforce `ohmyrust`'s `gate.mjs` as the mandatory pre-commit check for all AI agents.
2. **Delete dead files, duplicate directories, and legacy Web UI:**
   ```bash
   # Remove dead logs, stray root files, and 0-byte SVGs
   rm -f agent-rs/error.log agent-rs/error.txt 03-VALIDATION.md \
         misc/architecture_2026-04-25.svg misc/architecture_2026-04-26.svg

   # Remove duplicate nested planning directory (root .planning/ is canonical)
   rm -rf agent-rs/.planning

   # Remove legacy React/Vite web-ui (reclaims ~300–500MB; replaced later by GPUI)
   rm -rf web-ui
   ```
3. **Commit & Baseline:**
   ```bash
   git add -A && git commit -m "chore(cleanup): purge dead logs, duplicate planning dir, and legacy web-ui"
   cd agent-rs && cargo test
   ```

### 2.2. Wave 2 — Disk-Space Protection for Rust Builds
Add these profiles to the workspace `Cargo.toml` to cut `target/` disk usage by ~60% while keeping stack traces intact:
```toml
[profile.dev]
debug = "line-tables-only"
split-debuginfo = "unpacked"

[profile.release]
lto = "thin"
codegen-units = 1
strip = "symbols"
opt-level = "z"
```
Install `cargo-sweep` and `cargo-machete` once:
```bash
cargo install cargo-sweep cargo-machete
```
* Run `cargo machete` inside `agent-rs/` and delete every unused crate from `Cargo.toml`.
* Run `cargo sweep --time 7` weekly to purge stale incremental artifacts.
* Also set `[profile.dev.package."*"] debug = 0` so third-party dependencies carry no debug info while first-party code keeps line tables. This cuts `target/` by ~80% and makes `mold` linking much faster. (`[profile.test]` inherits from `[profile.dev]`.)
* Install `kache` as the only `RUSTC_WRAPPER` (`kache init -y`) and cap its store at `KACHE_MAX_SIZE=4GiB` in `~/.config/kache/config.toml`. Verify with `kache doctor --probe`. Never stack `sccache`/`cargo-steward`/`cargo-gc` on top of it; `mold` is a linker, not a wrapper.

**Mandatory integration-test consolidation:** `agent-rs/tests/` currently contains 26 separate `.rs` files. Cargo compiles each into its own standalone test binary that statically links `tokio`, `reqwest`, `rusqlite`, `bollard`, and `tree-sitter` with full debug symbols (~300–400 MB each, ~10.5 GiB total). Consolidate them into **one** entry point: `tests/integration.rs`, with the former files as `mod` submodules (for example `tests/integration/main.rs` plus `tests/integration/*.rs`). Delete the superseded top-level files in the same change so no duplicates remain. Verify with `cargo test --lib` and `cargo test --test integration`; this reduces Cargo from 26 linked binaries to 1 and permanently removes the disk spike.

### 2.3. Wave 3 — Automated Dead-Code Sweep
1. Temporarily add `#![deny(dead_code, unused_imports, unused_variables)]` to the top of `agent-rs/src/lib.rs` and `agent-rs/src/main.rs`.
2. Run `cargo check --all-targets`.
3. **Agent Directive:** Delete all unreachable functions, unused structs, and dead imports reported by `rustc`. **Never** silence warnings with `#[allow(dead_code)]`.

### 2.4. Wave 4 — Break Up the 3 Monolith God-Files
Refactor these three files one PR at a time, running `gate.mjs` + `cargo test` after each:

| Target File | Current Size | Exact Refactoring Action |
| :--- | :--- | :--- |
| `agent-rs/src/tui.rs` | 79.7 KB | Conflicts with existing `agent-rs/src/tui/` directory. Move widget rendering into `src/tui/render.rs`, move the main event loop into `src/tui/mod.rs`, and **delete `src/tui.rs`**. |
| `agent-rs/src/tools.rs` | 36.0 KB | Split into `src/tools/mod.rs` (registry trait), `src/tools/fs.rs` (file read/edit), and `src/tools/shell.rs` (sandboxed command execution). Deduplicate overlapping execution logic in `src/agent_core/tool_runtime.rs`. |
| `agent-rs/src/main.rs` | 96.5 KB | Shrink to `< 150` lines (entrypoint + tracing/config init only). Extract Clap structs to `src/cli.rs` and subcommand handlers to `src/commands/` (`chat.rs`, `doctor.rs`, `models.rs`, `review.rs`). |

### 2.5. Wave 5 — Workspace Split & Python Layer Deletion
1. Convert `agent-rs/` into a 3-crate Cargo workspace (`crates/helix-core`, `crates/helix-cli`, `crates/helix-gui`) with `default-members = ["crates/helix-core", "crates/helix-cli"]` so GPUI crates never compile during CLI work.
2. Once `helix-core/src/model_hub/` and `helix-core/src/runtime/magnitude.rs` pass all tests, delete the legacy Python wrapper layer:
   ```bash
   rm -rf scripts/ tests/ setup.py start.py
   ```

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
* **FR-2 (Composite Model Ranker):** Fetch latest open-weight model catalog + Coding (LiveCodeBench/SWE-bench) and Math (MATH/AIME) scores; rank compatible models via:
  $$\text{Score} = 0.40 \cdot \text{Norm}(\text{tok/s}) + 0.35 \cdot \text{Coding} + 0.25 \cdot \text{Math}$$
  Apply a $0.6\times$ penalty to SSD-offloaded MoE models when running on battery power.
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

## 5. Dependencies (Latest — Dec 2026)

### Workspace Root `Cargo.toml`
```toml
[workspace]
resolver = "2"
members = ["crates/helix-core", "crates/helix-cli", "crates/helix-gui"]
default-members = ["crates/helix-core", "crates/helix-cli"]

[workspace.dependencies]
tokio = { version = "1", features = ["full"] }
tokio-util = { version = "0.7", features = ["rt"] }
clap = { version = "4.5", features = ["derive"] }
reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls", "stream"] }
eventsource-stream = "0.2"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
sysinfo = "0.33"
redb = "2.4"                                                                 # Pure-Rust ACID KV store (replaces C SQLite)
minijinja = "2"                                                              # Native HF Jinja2 chat template parser
rmcp = { version = "0.16", features = ["client", "transport-child-process"] }
gix = { version = "0.70", default-features = false, features = ["status", "diff"] }
ignore = "0.4"
grep-searcher = "0.1"
ast-grep-core = "0.36"
ratatui = "0.29"
crossterm = "0.28"
anyhow = "1"
thiserror = "2"
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
```

### `crates/helix-gui/Cargo.toml` (Phase 3 — Isolated from CLI builds)
```toml
[dependencies]
helix-core = { path = "../helix-core" }
gpui = "0.2"
gpui-kit = "0.13"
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
├── renovate.json                  # Weekly grouped dependency updates
├── .github/workflows/
│   ├── ci.yml                     # fmt, clippy, test, cargo-audit
│   └── release.yml                # Cross-platform stripped binaries
├── docs/adr/
│   ├── 001-magnitude-runtime.md
│   ├── 002-python-and-webui-removal.md
│   ├── 003-mcp-tool-harness.md
│   └── 004-gpui-workspace-isolation.md
└── crates/
    ├── helix-core/
    │   ├── Cargo.toml
    │   ├── src/
    │   │   ├── lib.rs
    │   │   ├── config.rs
    │   │   ├── audit.rs
    │   │   ├── model_hub/
    │   │   │   ├── mod.rs
    │   │   │   ├── profiler.rs
    │   │   │   ├── spec_reader.rs
    │   │   │   ├── catalog.rs     # redb cache
    │   │   │   └── ranker.rs
    │   │   ├── runtime/
    │   │   │   ├── mod.rs
    │   │   │   ├── magnitude.rs
    │   │   │   ├── llamacpp.rs
    │   │   │   └── probe.rs
    │   │   ├── tools/             # Split from legacy 36KB tools.rs
    │   │   │   ├── mod.rs
    │   │   │   ├── fs.rs
    │   │   │   ├── shell.rs
    │   │   │   └── mcp_bridge.rs
    │   │   ├── agent_core/        # diagnostics/, repair/, routing/, git_reviewer.rs
    │   │   ├── context/           # indexer.rs (ignore + ast-grep), memory.rs
    │   │   └── security/          # sandbox.rs, policy.rs, capabilities.rs
    │   └── tests/
    ├── helix-cli/
    │   ├── Cargo.toml
    │   └── src/
    │       ├── main.rs            # < 150 lines
    │       ├── cli.rs
    │       ├── commands/          # chat.rs, doctor.rs, models.rs, review.rs
    │       └── tui/               # Consolidated from legacy 79KB tui.rs
    └── helix-gui/                 # Phase 3: gpui + gpui-kit (excluded from default builds)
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

```yaml
# .github/workflows/ci.yml
name: CI
on: [push, pull_request]

jobs:
  rust-check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy
      - uses: Swatinem/rust-cache@v2
      - run: cargo fmt --all -- --check
      - run: cargo clippy --workspace --all-targets -- -D warnings
      - run: cargo test --workspace
      - uses: rustsec/audit-check@v2
        with:
          token: ${{ secrets.GITHUB_TOKEN }}
```
* **Dependency Freshness:** Configure `renovate.json` for weekly grouped Rust & GitHub Actions PRs.
* **Release (`release.yml` on tag `v*`):** Use `cargo-dist` to build stripped static binaries for `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`, and `x86_64-pc-windows-msvc`.

---

## 12. Architecture Decision Records (ADRs)

* **ADR-001 (Magnitude as Primary Runtime):** Selected over Ollama/`llama.cpp` for on-device kernel tuning, GPU-RAM-SSD MoE streaming, and prefix caching. Mitigated by keeping `llama-server` as an automatic fallback.
* **ADR-002 (Delete Python Layer & Legacy Web UI):** Eliminates dual-runtime maintenance, `venv` and `node_modules` disk bloat (~500MB+), and ships `helix-cli` as a single native binary.
* **ADR-003 (MCP via `rmcp` + `gix` for OS & Git Tools):** Standardizes tool execution across open-weight models and eliminates C `libgit2` build overhead.
* **ADR-004 (Isolate GPUI in `crates/helix-gui`):** Keeps `default-members` limited to `helix-core` and `helix-cli` so heavy GPU/windowing crates never slow down daily CLI builds or bloat `target/`.

---

## 13. Deployment Platform

* **Primary:** Native single binary distributed via **GitHub Releases**, **Cargo** (`cargo install helix-cli`), and **Homebrew**.
* **Secondary (Headless/Remote):** Minimal distroless **Docker** image (`ghcr.io/omprakash-p06/helix-cli`) for running `helix` + `magnitude serve` on remote Linux workstations.

---

## 14. Phased Release Plan & Milestones

Delivery is organized as four tagged milestones. A tag is cut only when every exit criterion below is verified and the Section 8 quality gates pass; never tag a branch that has not met them. Record the exact commands and results for each gate.

### 14.1 `v2.0.0-alpha.1` — Slop Purge & Workspace Split

**Exit criteria**
- Dead files, `web-ui/`, and the duplicate `agent-rs/.planning/` are removed; the root `.planning/` remains canonical.
- `main.rs` is `< 150` lines, and `tui.rs` and `tools.rs` are split into their module directories.
- A 3-crate Cargo workspace exists: `crates/helix-core`, `crates/helix-cli`, and a `crates/helix-gui` stub that is excluded from `default-members`.
- `ohmyrust` lints and `cargo machete` pass with **0 warnings**.

**Git tag:** `v2.0.0-alpha.1`

### 14.2 `v2.0.0` — Hardware-Adaptive Local Runtime

**Exit criteria**
- `model_hub/` is complete: `profiler.rs`, `spec_reader.rs`, `ranker.rs`, and the `redb` model catalog.
- `runtime/` is complete: `magnitude.rs` managing `:10100`, `llamacpp.rs` fallback, and `probe.rs` performing a 10-second `tok/s` measurement plus 1-shot tool-call verification.
- The legacy Python layer is deleted: `scripts/`, `setup.py`, and `start.py`.
- A single-binary release is produced via `cargo-dist`.

**Git tag:** `v2.0.0`

### 14.3 `v2.1.0` — OS & Git Review Agent

**Exit criteria**
- `rmcp` client integrated with the official MCP servers `server-filesystem`, `server-git`, and `server-github`.
- `gix` (gitoxide) diff parser wired into `agent_core/git_reviewer.rs`.
- Every reviewer action is gated by `security/policy.rs` + `tui/approval.rs` + `agent_core/repair/snapshots.rs`.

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