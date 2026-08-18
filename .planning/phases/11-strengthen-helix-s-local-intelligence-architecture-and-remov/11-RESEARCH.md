# Phase 11 Research: Deterministic-Tool-First Intelligence & GSD Runtime Removal

**Phase:** 11 — Deterministic-Tool-First Intelligence & GSD Runtime Removal  
**Status:** RESEARCH COMPLETE  
**Date:** 2026-08-18  

---

## Executive Summary

Phase 11 fundamentally evolves Helix from a **model-centric local coding agent** into a **deterministic-tool-first, model-assisted developer platform** optimized for weak and resource-constrained hardware (e.g. 4GB VRAM or CPU-only).

Rather than forcing a small local model to discover repository structure, budget context, execute web searches, and verify state via fragile prompt instructions, Helix's existing deterministic subsystems (ContextEngine, WebResearchPipeline, ToolRuntime, RuntimeProfiles) are elevated to form the primary foundation of agent intelligence. The local model becomes an execution and reasoning assistant that consumes high-value, pre-structured evidence.

Furthermore, this phase removes GSD (`gsd-sdk` and embedded `agent_core/orchestration`) as a runtime dependency of Helix. GSD remains an external planning and development workflow tool for developers building Helix, but Helix itself operates completely independently without any `gsd-sdk` subprocess calls or embedded orchestration state machines.

---

## Current Architecture & Codebase Map

### 1. ContextEngine (`agent-rs/src/context/`)
- **`Indexer` (`indexer.rs`):**
  - Uses `tree-sitter-rust` to parse `.rs` files and extract top-level symbol signatures (Level 0 skeleton) and doc comments into SQLite `symbols` table.
  - Extracts import statements into SQLite `import_edges` table (`from_file`, `to_path`).
  - Implements SHA-256 caching in `symbol_cache` table to skip unchanged files on re-index.
- **`RetrievalEngine` (`retrieval.rs`):**
  - Currently executes Stage 1 (exact symbol match via SQLite index) and Stage 2 (substring LIKE search).
  - *Gaps identified:* Does not yet traverse `import_edges` for 1-hop dependency neighbor expansion (relationship-aware retrieval); does not score doc comments or provide inspectable debug information explaining why specific symbols/evidence were selected; does not adjust retrieval density based on hardware/model budget tiers.
- **`MemoryEngine` (`memory.rs`):**
  - Stores sessions, categorized memory entries (`Goal`, `Constraint`, `Decision`, `Failure`, `Edit`, `Observation`), and edit ledger with SQLite FTS5 search.
  - *Known bug:* `resume_session` at line 266 calls `.unwrap_or_else(|_| panic!("prepare failed"))` on SQLite prepare, causing a hard panic if table schemas change or queries fail.
- **`Skeleton` (`skeleton.rs`):**
  - Generates compact codebase signatures for session pre-injection.
- **`Budget` (`budget.rs`):**
  - Currently invokes `tiktoken_rs::cl100k_base()` directly. Must be transitioned to the unified `TokenCounter` facade.

### 2. Web Research Pipeline (`agent-rs/src/agent_core/web_research/`)
- **`FreshnessClassifier` (`classifier.rs`):**
  - Detects staleness signals (keywords: `latest`, `new release`, `migration`, `breaking change`, `deprecated`, compiler error patterns `E0xxx`).
- **`Planner` (`planner.rs`), `Worker` (`worker.rs`), `Sanitizer` (`sanitize.rs`), `Store` (`store.rs`), `Synthesizer` (`synthesizer.rs`):**
  - Executes parallel fetching with rate limiting via `governor`, sanitizes HTML with prompt-injection defense (`<untrusted_web_content>`), caches in SQLite `evidence_store`, and synthesizes a token-bounded `ResearchBrief` (`MAX_BRIEF_CHARS = 6000` / ~1500 tokens).
- **Integration Seam:**
  - `ContextEngine::enrich_with_research` exists in `context/mod.rs:128-149`. It needs to be hooked into the pre-plan routing classifier so research runs automatically when external knowledge is required.

### 3. Hardware Detection & Runtime Profiles (`runtime_profile.rs`, `scripts/system_check.py`, `scripts/config.py`)
- **`RuntimeProfile` (`runtime_profile.rs`):**
  - `LatencyCpu`, `BalancedCpu`, `SafeRecovery` profiles tuning TTFT targets, batch size, ubatch size, CPU threads, and context size.
- **Hardware Profile Mapping:**
  - Need to separate `HardwareCapabilities` (VRAM, RAM, CPU cores, GPU backend, latency tier), `ModelCapabilities` (context length, tool calling support, parameter scale), and `TaskRequirements` (`deterministic_possible`, `reasoning_complexity`, `context_complexity`, `research_required`).
  - Need a deterministic rule-based request classifier to route self-contained commands (explain code, find callers, git log/status, run tests, diagnose) without model inference, and support graceful tool-only operation when the model server is offline.

### 4. Triplicated LLM Loop & Compaction (`main.rs`, `server.rs`)
- The agent loop is currently triplicated across:
  1. Terminal REPL loop (`agent-rs/src/main.rs:1220-1437`)
  2. TUI event loop (`agent-rs/src/main.rs:1711-1750` / `tui.rs`)
  3. Web server chat handler (`agent-rs/src/server.rs:153-448`)
- Context compaction (70% context limit trigger, midpoint slice, summary directive, history rewrite) is copy-pasted in all 3 locations.
- *Known bug:* All three copies evaluate `&parsed.choices[0].message.content`, crashing the agent with an out-of-bounds panic if `choices` is empty.

### 5. Embedded GSD Runtime Touchpoints (To Be Removed)
- `agent-rs/src/agent_core/orchestration/` (5 files: `mod.rs`, `artifacts.rs`, `context_reset.rs`, `phase_state.rs`, `recovery.rs`) — entire directory to delete.
- `agent-rs/src/main.rs:969-1134` — `/gsd` slash-command dispatch and `gsd-sdk` CLI subprocess calls.
- `agent-rs/src/tui.rs:207-292` & `agent-rs/src/tui/commands.rs:92-185` — GSD command palette entries and autofill state.
- `agent-rs/tests/gsd_orchestration_validation.rs` — integration test for embedded GSD orchestration.

---

## Standard Stack & Technology Choices

| Component | Standard / Technology | Rationale & Trade-offs |
|---|---|---|
| **Token Counting** | `TokenCounter` facade with llama-server `/tokenize` + LRU cache (256 entries) + `cl100k_base` fallback | Model-exact counts for llama.cpp/Gemma models; LRU prevents HTTP overhead per candidate; fail-safe fallback ensures counting never blocks the agent loop. |
| **Context Retrieval** | SQLite + Tree-sitter + Petgraph / `import_edges` 1-hop traversal | Reuses existing SQLite index and grammar parser without adding new heavy vector DB dependencies. |
| **Compaction Engine** | Shared `context::compaction` module | Single source of truth for context compaction across Terminal, TUI, and Web modes; eliminates 3x code duplication and guards against empty choices. |
| **Request Routing** | Rule-based Rust classifier (`agent_core::routing`) | 0ms latency classification; evaluates query keywords, intent patterns, and freshness signals without model round-trips. |
| **Memory Preservation** | SQLite `MemoryEngine` (`sessions`, `memory`, `edit_ledger`) | Persistent cross-compaction state; allows small context windows by offloading durable facts to disk. |

---

## Architecture Patterns & Implementation Seams

### 1. Unified TokenCounter Facade
```rust
// In agent-rs/src/tokens.rs
pub struct TokenCounter {
    client: reqwest::Client,
    tokenize_url: String,
    cache: std::sync::Mutex<lru::LruCache<u64, usize>>, // or simple VecDeque/HashMap LRU
    fallback_count: std::sync::atomic::AtomicUsize,
}

impl TokenCounter {
    pub fn new(base_url: &str) -> Self;
    pub async fn count_tokens(&self, text: &str) -> usize;
    pub fn count_tokens_sync_fallback(&self, text: &str) -> usize;
    pub async fn count_message_tokens(&self, messages: &[ChatMessage]) -> usize;
    pub fn fallback_invocations(&self) -> usize;
}
```

### 2. Capability-Aware Routing Model
```rust
// In agent-rs/src/agent_core/routing/mod.rs
#[derive(Debug, Clone, PartialEq)]
pub struct HardwareCapabilities {
    pub vram_gb: f32,
    pub ram_gb: f32,
    pub cpu_cores: usize,
    pub has_gpu: bool,
    pub backend: String, // "cuda", "vulkan", "cpu"
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelCapabilities {
    pub model_id: String,
    pub context_window: usize,
    pub function_calling: bool,
    pub parameter_scale_b: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskRequirements {
    pub deterministic_possible: bool,
    pub suggested_tool: Option<String>,
    pub reasoning_complexity: ComplexityTier,
    pub context_tier: ContextBudgetTier, // Lite (8k-16k) vs Standard (32k-40k)
    pub research_required: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RoutingDecision {
    Deterministic { tool_name: String, args: serde_json::Value },
    LocalLite { context_budget: usize },
    LocalStandard { context_budget: usize },
    ToolOnlyFallback { reason: String },
}
```

### 3. Relevance & Relationship-Aware Context Retrieval
```rust
// Enhanced RetrievalEngine in agent-rs/src/context/retrieval.rs
pub struct RetrievalDebugInfo {
    pub symbol_name: String,
    pub match_reason: MatchReason, // ExactName, Substring, DependencyNeighbor { from: String }, DocComment
    pub score: f32,
    pub token_count: usize,
}

pub struct ContextPayload {
    pub formatted_text: String,
    pub total_tokens: usize,
    pub debug_info: Vec<RetrievalDebugInfo>,
}
```

### 4. Shared Compaction Helper
```rust
// In agent-rs/src/context/compaction.rs
pub async fn compact_conversation(
    messages: &[ChatMessage],
    client: &reqwest::Client,
    endpoint_url: &str,
    model_name: &str,
    context_limit: usize,
    token_counter: &TokenCounter,
) -> Option<Vec<ChatMessage>> {
    // 1. Check threshold (70% of context_limit)
    // 2. Build summary messages slice
    // 3. Post summary request
    // 4. Safely inspect parsed.choices.first()
    // 5. Return condensed messages vec
}
```

---

## Don't Hand-Roll

- **Do NOT introduce a new vector database (e.g. Qdrant, Milvus, Chroma):** The existing SQLite FTS5 + Tree-sitter symbol index and `import_edges` graph provide symbol and relation awareness with zero extra binary footprint.
- **Do NOT implement cloud LLM integrations (OpenAI, Anthropic, Gemini):** Phase 11 explicitly targets low-hardware local execution.
- **Do NOT build a replacement internal GSD orchestration framework:** GSD removal means Helix acts as a direct agent without embedded phase-state machines.
- **Do NOT rewrite the TUI or terminal REPL from scratch:** Preserve existing Ratatui layout, keybindings, and widgets.

---

## Common Pitfalls & Edge Cases

1. **Backend URL Double `/v1` Probe Bug (`config.rs:147-205`):**
   - `AppConfig.base_url` is `http://127.0.0.1:8080/v1`.
   - Calling `format!("{}/v1/models", base)` produces `.../v1/v1/models` (404 Not Found).
   - Calling `format!("{}/props", base)` produces `.../v1/props` (404 Not Found, as `/props` is root-level).
   - *Fix:* Parse base URL: trim `/v1` suffix to get host root for `/props`, and append `/models` to base for the models endpoint.
2. **Audit Hash-Chain Race Condition (`audit.rs:66-132`):**
   - `append_event` calls `get_last_hash` (acquires and releases lock), computes hash, and acquires lock again for INSERT.
   - Concurrent tool calls cause hash-chain forks ("Tamper-evidence chain status: INVALID").
   - *Fix:* Perform `get_last_hash`, SHA256 computation, and `INSERT` under a single mutex lock.
3. **Empty Choices Out-of-Bounds Panic (`main.rs:1259`, `main.rs:1737`, `server.rs:220`):**
   - `&parsed.choices[0]` panics if `choices` is empty.
   - *Fix:* Use `parsed.choices.first().and_then(|c| c.message.content.as_ref())`.
4. **`resume_session` Panic on Schema Drift (`memory.rs:266`):**
   - `.unwrap_or_else(|_| panic!("prepare failed"))` panics if `edit_ledger` table is missing or query fails.
   - *Fix:* Handle prepare errors gracefully, returning empty edits rather than crashing.
5. **Token Counting Network Latency / Offline Resilience:**
   - Counting tokens via `/tokenize` must not hang or fail the agent when llama-server is busy or offline.
   - *Fix:* Fast timeout (200ms) with in-process LRU cache and automatic fallback to `cl100k_base`.

---

## GSD Removal Checklist & Dependency Audit

- [ ] **Delete `agent-rs/src/agent_core/orchestration/` directory entirely:**
  - `mod.rs`
  - `artifacts.rs`
  - `context_reset.rs`
  - `phase_state.rs`
  - `recovery.rs`
- [ ] **Remove orchestration module export in `agent-rs/src/agent_core/mod.rs`.**
- [ ] **Remove `/gsd` and `/gsd-*` command dispatch in `agent-rs/src/main.rs:969-1134`.**
- [ ] **Remove hardcoded phase 1 (`main.rs:1011`).**
- [ ] **Repurpose TUI command palette & autofill in `agent-rs/src/tui.rs` and `agent-rs/src/tui/commands.rs`:**
  - Remove `CommandCategory::GSD` and all `/gsd-*` commands.
  - Add native Helix commands (`/research`, `/diagnose`, `/repair`, `/context`, `/history`, `/tools`, `/status`, `/profile`, `/mode`).
  - Update `tui.rs` autofill to suggest native commands based on session state.
- [ ] **Delete `agent-rs/tests/gsd_orchestration_validation.rs`.**
- [ ] **Clean dead references in README or documentation that imply `gsd-sdk` is required to run Helix.**
- [ ] **Verify Helix launches and passes all tests with zero `gsd-sdk` binaries installed.**

---

## Recommended Wave Structure & Plan Breakdown

```mermaid
graph TD
    subgraph Wave 1: Correctness & GSD Removal
        P1[Plan 11-01: Correctness Fixes<br/>Compaction, Probe, Audit, Memory Panic] --> P2[Plan 11-02: GSD Runtime Removal<br/>Delete orchestration, clean main/TUI/tests]
    end

    subgraph Wave 2: TokenCounter & ContextEngine
        P2 --> P3[Plan 11-03: TokenCounter Facade<br/>llama-server /tokenize + LRU + Fallback]
        P3 --> P4[Plan 11-04: Strengthen ContextEngine<br/>Relevance/Graph Retrieval + Budget Tiers]
    end

    subgraph Wave 3: Routing & Research Integration
        P4 --> P5[Plan 11-05: Capability Routing Layer<br/>Hardware/Model/Task Separation + Tool-Only Fallback]
        P5 --> P6[Plan 11-06: Pre-Plan Web Research & E2E Eval<br/>Research Gate + ResearchBrief Context + Eval Suites]
    end
```

### Wave 1: Correctness Fixes & GSD Runtime Removal
- **Plan 11-01: Correctness Fixes (Spec E)**
  - Extract shared compaction helper `context::compaction` and guard against empty `choices`.
  - Fix double `/v1` backend capability probe in `config.rs`.
  - Fix audit log concurrency lock and chain fork in `audit.rs`.
  - Fix `MemoryEngine::resume_session` panic in `memory.rs`.
  - Add unit tests for all 4 fixes.
- **Plan 11-02: GSD Runtime Removal (Spec D)**
  - Delete `agent_core/orchestration/`.
  - Remove `/gsd` command dispatch and `gsd-sdk` process spawning from `main.rs`.
  - Clean `tui/commands.rs` and repurpose `tui.rs` autofill to native Helix commands.
  - Delete `gsd_orchestration_validation.rs`.
  - Verify complete standalone operation.

### Wave 2: TokenCounter Facade & ContextEngine Strengthening
- **Plan 11-03: Unified `TokenCounter` Facade (Spec A / D-01..D-03)**
  - Implement `TokenCounter` with llama-server `/tokenize` client, LRU cache (256 entries), and `cl100k_base` fallback.
  - Replace `tiktoken_rs` calls across `tokens.rs`, `context/budget.rs`, `main.rs`, and `server.rs`.
  - Unit test caching, error fallback, and token counting accuracy.
- **Plan 11-04: Strengthen ContextEngine (Spec A)**
  - Implement 1-hop dependency neighbor expansion from `import_edges` in `retrieval.rs`.
  - Implement relevance scoring (exact symbol > substring > doc-comment match > dependency neighbor).
  - Implement context budget tiers (`local_lite` 8-16k vs `local_standard` 32-40k).
  - Provide inspectable retrieval debug metadata (`match_reason`, `score`).
  - Enhance `MemoryEngine` compaction preservation.

### Wave 3: Capability Routing & Web Research Integration
- **Plan 11-05: Hardware/Model/Task Capability Routing (Spec C)**
  - Formalize `HardwareCapabilities`, `ModelCapabilities`, `TaskRequirements`, and `RoutingDecision`.
  - Implement rule-based request classifier for deterministic commands (0ms classification).
  - Implement automatic tool-only mode fallback when model server is unavailable.
  - Add comprehensive unit and integration tests for routing decisions.
- **Plan 11-06: Pre-Plan Web Research Integration & End-to-End Evaluation (Spec B & Verification)**
  - Wire deterministic research gate in the routing layer (triggers `FreshnessClassifier` before planning).
  - Assemble `ResearchBrief` into context pre-plan with source provenance and citations.
  - Execute full test suite (`cargo test`, `pytest`) and run evaluation scenarios to verify low-hardware performance and deterministic tool-first intelligence.

---

## Validation Strategy

1. **Deterministic Unit/Integration Tests:**
   - Run `cargo test --package agent-rs` on every plan task to verify Rust unit and integration suites.
   - Run `pytest tests/` to ensure Python setup and configuration tools remain synchronized.
2. **GSD Independence Verification:**
   - Verify agent compilation, startup, and execution with no `gsd-sdk` binary on PATH.
3. **No Regressions in Security or Tool Contracts:**
   - Verify `eval_suite_security.rs`, `tool_runtime_contracts.rs`, `web_research_adversarial.rs`, and `runtime_profile_watchdog.rs` pass cleanly.
