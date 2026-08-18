# Phase 11: Deterministic-Tool-First Intelligence & GSD Runtime Removal — Context

**Gathered:** 2026-08-18
**Status:** Ready for planning

<domain>
## Phase Boundary

This phase re-architects Helix's agent loop around deterministic subsystems. It makes existing deterministic capabilities (context engine, research pipeline, tool runtime, runtime profiles) the foundation of agent intelligence, adds a capability-aware routing layer with a per-request classifier and automatic tool-only fallback, improves token accounting to be model-exact, makes research a first-class evidence-producing step before planning, and removes GSD as a runtime/application dependency. It does NOT add new capabilities — it composes and strengthens what exists (Phases 07, 08, 09) and cleanly removes the embedded GSD integration (Phase 04 surface).

**In scope:** ContextEngine retrieval strengthening; model-budget-aware context construction; model-exact token accounting; long-session memory preservation; web-research decision point + ResearchBrief → context; hardware/model/task capability separation; routing interface with deterministic/tool-only path; full GSD runtime dependency removal; targeted correctness fixes (compaction duplication, empty-response panic, approximate token accounting, security-policy duplication where touched, audit concurrency, GSD dead paths, backend capability probe bug, schema-drift panic in memory path).

**Out of scope:** cloud LLM providers; OAuth/accounts; hosted multi-user deployment; a GSD replacement; new vector DB; new RAG subsystem; TUI rewrite; unrelated UI redesign; model training; internet-wide autonomous agents; speculative multi-agent complexity.

</domain>

<spec_lock>
## Requirements (locked via PHASE-SPEC.md)

**Requirements are locked.** See `11-strengthen-helix-s-local-intelligence-architecture-and-remov/PHASE-SPEC.md` for full requirements, boundaries, and success criteria.

Downstream agents MUST read `11-strengthen-helix-s-local-intelligence-architecture-and-remov/PHASE-SPEC.md` before planning or implementing. Requirements are not duplicated here.

**In scope (from PHASE-SPEC.md):** Context architecture (A), Research architecture (B), Hardware/model architecture (C), GSD removal (D), Correctness work (E).
**Out of scope (from PHASE-SPEC.md):** cloud LLM providers, OAuth/account systems, hosted multi-user deployment, a GSD replacement, new vector database, new RAG subsystem, TUI rewrite, unrelated UI redesign, model training, autonomous internet-wide coding agents, speculative multi-agent complexity.

</spec_lock>

<decisions>
## Implementation Decisions

### Token Accounting (model-exact counting)
- **D-01:** Introduce a single `TokenCounter` facade. Exact counts via llama-server `/tokenize`; **fail-fast to cl100k fallback** on any error (connection, HTTP 4xx/5xx, timeout), recording a fallback counter. Counting must never block or fail the agent loop. — **Reversibility:** costly — replaces `tiktoken-rs` at every call site (`tokens.rs`, `context/budget.rs`, compaction threshold in all three loops).
- **D-02:** Cache token counts in an in-process LRU (≈256 entries) keyed by text hash inside `TokenCounter`, to avoid a `/tokenize` HTTP call per retrieval candidate. — **Reversibility:** reversible.
- **D-03:** `TokenCounter` replaces tiktoken at ALL call sites (single source of truth): `main.rs` compaction threshold (70% of context), `tokens.rs::count_tokens` / `count_message_tokens`, and `context/budget.rs::apply_budget`. No opt-in flag — the facade is the counter.

### GSD Runtime Removal
- **D-04:** Delete `agent-rs/src/agent_core/orchestration/` entirely AND all `/gsd` slash-command dispatch in `main.rs` (lines ~969–1134). GSD becomes purely external — the user runs its CLI; Helix never invokes it. — **Reversibility:** one-way — removing the module and dispatch deletes the embedded phase-state machine, artifacts, and context-reset code from Phase 04.
- **D-05:** Repurpose the TUI autofill slot (validated requirement UX-01 from Phase 05) to suggest **Helix's own commands** (research, diagnostics, repair, context inspect) based on conversation state. The autofill mechanism survives; its `/gsd` content is replaced. — **Reversibility:** reversible.
- **D-06:** Full clean sweep of GSD remnants: remove GSD-specific env vars, config keys, README references, the hardcoded phase number 1 at `main.rs:1011` (existed only for `/gsd`), and dead `gsd_*` tool-registry entries in `tui/commands.rs`. — **Reversibility:** reversible.
- **D-07:** Delete tests that only validate embedded GSD integration (e.g. `gsd_orchestration_validation.rs`, slash-command dispatch contracts) and update any eval-suite references that assume `/gsd` commands.

### Routing & Tool-Only Path
- **D-08:** Per-request routing: classify each user request **before** building context; route deterministic-only vs LLM-assisted per request. — **Reversibility:** costly — a classifier sits between request and context build across all three UI paths.
- **D-09:** `deterministic_possible` decided by a **rule-based classifier** for a self-contained request set (explain code, find callers, git history, run tests, repository architecture questions) that needs no LLM reasoning; these route through existing deterministic tools. No model round-trip for classification.
- **D-10:** Automatic tool-only mode: if the model server is unreachable or the capability probe says no usable model, Helix stays operational in tool-only mode — deterministic tools answer what they can, and the UI states no-LLM mode. (Explicit flag not required; auto-fallback only.)
- **D-11:** `local_lite` maps to a reduced context budget tier (≈8–16k), smaller skeleton, priority-only retrieval, shorter max_tokens — for ~4GB VRAM / CPU-only. `local_standard` gets the full budget. No model names hardcoded into routing logic.

### Research Invocation
- **D-12:** Deterministic research gate in the routing classifier: flags `research_required` from query signals (library/API names, version questions, unfamiliar tech) and triggers the existing `FreshnessClassifier` before planning. Research is never a model-decided step.
- **D-13:** ResearchBrief is assembled into context pre-plan (with citations + provenance) so the model consumes high-value evidence instead of re-researching. — **Reversibility:** costly — changes how the Planner receives evidence.
- **D-14:** Avoid over-triggering research by combining the existing `FreshnessClassifier` (stale vs fresh) WITH query-type signals (explicit "current version/API" phrasing) — research runs only when freshness says stale AND signals say external knowledge is needed.
- **D-15:** `research_required` also feeds the routing decision (it is a `TaskRequirements` field per the spec's routing model) — research need affects capability routing, not just research execution.

### the agent's Discretion
- `TokenCounter` struct shape and where it's constructed/threaded (parallel to existing `Arc` singletons pattern in `main.rs:608-633`).
- Exact LRU implementation (existing `lru` crate vs a simple `HashMap`+order map) — no new heavy dependency without reason.
- Where the routing classifier lives (suggest `agent-rs/src/agent_core/routing/` module with `HardwareCapabilities`/`ModelCapabilities`/`TaskRequirements`/`RoutingDecision` types).
- `local_lite` exact budget numbers (8–16k band given) and which ContextEngine knobs (skeleton depth, retrieval count, priority threshold) scale per tier.
- Which correctness fixes (spec E list) are grouped into wave 1 vs deferred within the phase.

</decisions>

<canonical_refs>
## Canonical References

**Downstream agents MUST read these before planning or implementing.**

### Phase Spec (locked requirements)
- `.planning/phases/11-strengthen-helix-s-local-intelligence-architecture-and-remov/PHASE-SPEC.md` — the canonical phase request: objective, in/out-of-scope, routing model, research workflow, GSD-removal checklist, testing requirements, wave structure, success criteria.

### Codebase Maps (2026-08-18 refresh)
- `.planning/codebase/ARCHITECTURE.md` — layered architecture, data flow (terminal/web), key abstractions (`ContextEngine`, `ToolRuntime`, `WebResearchPipeline`, `RuntimeProfile`), the triplicated LLM loop anti-pattern, config-bridge coupling.
- `.planning/codebase/STACK.md` — tiktoken-rs cl100k counting, `runtime_profile.rs`, dependency surface (incl. dead `async-openai`).
- `.planning/codebase/CONCERNS.md` — exact fixes targeted by spec E: compaction duplication (lines 1233–1273, 1711–1750, server 190–233), empty-`choices` panic, `/v1/v1` backend probe bug (`config.rs:147-205`), audit chain fork (`audit.rs:66-132`), `resume_session` panic (`context/memory.rs:266`), `gsd-sdk` external dependency fragility.
- `.planning/codebase/CONVENTIONS.md` — Rust/Python/TS conventions, error handling, test conventions.
- `.planning/codebase/TESTING.md` — 39 inline Rust test modules + 23 integration suites, pytest layout, eval harness (`tests/eval.py`) requires live model.
- `.planning/codebase/INTEGRATIONS.md` — external integrations (llama.cpp, KoboldCPP, HF).

### Key Source Files
- `agent-rs/src/main.rs` — startup wiring (`:576-707`), triplicated LLM loop (`:1220-1437` terminal, `:1711-1750` TUI), `/gsd` dispatch (`:969-1134`, to be removed), hardcoded phase 1 (`:1011`).
- `agent-rs/src/tui.rs` + `agent-rs/src/tui/commands.rs` — autofill + GSD command palette (to be repurposed).
- `agent-rs/src/server.rs` — web chat handler (`:153-448`), third compaction copy (`:190-233`).
- `agent-rs/src/tokens.rs`, `agent-rs/src/context/budget.rs` — tiktoken counting (to be replaced by `TokenCounter`).
- `agent-rs/src/context/` — `ContextEngine` facade (`mod.rs`), `indexer.rs`, `memory.rs` (`resume_session` panic at `:266`), retrieval, skeleton.
- `agent-rs/src/config.rs` — `load_from_python` bridge (`:43`), `probe_backend_capabilities` (`:147-205`, double-`/v1` bug).
- `agent-rs/src/runtime_profile.rs` — `select_runtime_profile`, CPU-first profiles (model for `HardwareCapabilities`).
- `agent-rs/src/agent_core/web_research/` — `WebResearchPipeline`, `FreshnessClassifier`, evidence store, synthesizer.
- `agent-rs/src/audit.rs` — `get_last_hash`/`append_event` concurrency fork (`:66-132`).
- `agent-rs/src/agent_core/orchestration/` — ENTIRE MODULE TO BE DELETED (D-04).

### Prior-Phase Context
- `.planning/phases/07-security-hardening-logical-vulnerability-remediation/07-CONTEXT.md` — `Provenance` enum, `ToolRuntime` sole-gateway, capability-based security decisions that must stay intact.

</canonical_refs>

<code_context>
## Existing Code Insights

### Reusable Assets
- **`ContextEngine` facade** (`agent-rs/src/context/mod.rs`) — Indexer/Retrieval/Memory/Skeleton/Budget; extend for relevance-aware + model-budget-aware retrieval; `enrich_with_research` already exists as the research integration seam.
- **`WebResearchPipeline`** (`agent-rs/src/agent_core/web_research/`) — freshness classifier, planner, worker pool, evidence store, synthesizer; invoke as-is for the research gate.
- **`RuntimeProfile`** (`agent-rs/src/runtime_profile.rs`) — CPU-first profile selection; the natural seed for `HardwareCapabilities` (VRAM, cores, backend, context).
- **`ToolRuntime` + `ToolRegistry`** — deterministic execution gateway; route rule-detected deterministic requests through these without the LLM.
- **Existing eval harness** (`tests/eval.py`, `tests/test_accuracy.py`) — use for model-behavior tests; do not invent a parallel benchmark.

### Established Patterns
- `Arc`-shared singletons built once in `main.rs:608-633` and threaded to all three UIs — `TokenCounter` and the routing layer should follow this pattern.
- `Provenance`-tagged content filtering keeps `Untrusted` content out of privileged prompt positions — ResearchBrief into context must preserve this.
- SQLite-backed subsystems in `helix_context.db` with per-subsystem `rusqlite::Connection` — memory preservation extends this, does not replace it.

### Integration Points
- Research gate: in the routing classifier, before `ContextEngine::build_context` / `enrich_with_research`.
- ResearchBrief → context: the planner/context-assembly path in the agent loop (all three UI paths via shared loop once extracted).
- TokenCounter: replaces `count_tokens` call sites; constructed alongside other singletons.
- Routing: a new `agent_core/routing/` module consumed by the request-entry points (terminal REPL, `run_llm_loop_tui`, `chat_handler`).

</code_context>

<specifics>
## Specific Ideas

- Spec E correctness list is the wave-1 seed: compaction extraction (shared `context::compact`), empty-response guard, `TokenCounter`, security-policy single-source where touched, audit lock fix, GSD dead paths, `/v1` probe fix, `resume_session` panic fix.
- Spec's wave preference (1: correctness+GSD removal, 2: ContextEngine+capability/routing, 3: research integration+E2E eval) is the default structure — adjust only if research finds a better dependency graph.

</specifics>

<deferred>
## Deferred Ideas

- **Suggest-but-don't-execute GSD commands** in the autofill (power-user copy-paste bridge to external GSD) — rejected in favor of D-05 (Helix-native commands); could return as an optional external-devworkflow nicety in a future phase.
- **Model-callable research tool** (model decides when to research mid-workflow) — rejected for small-model reliability; D-12 deterministic gate chosen instead.
- **Persistent SQLite token-count cache** — deferred; in-process LRU (D-02) chosen for phase 11.
- **Internal non-GSD planning/verification workflow** replacing the orchestration module — deferred; D-04 removes the module, an internal workflow would be its own phase.

</deferred>

---

*Phase: 11-strengthen-helix-s-local-intelligence-architecture-and-remov*
*Context gathered: 2026-08-18*