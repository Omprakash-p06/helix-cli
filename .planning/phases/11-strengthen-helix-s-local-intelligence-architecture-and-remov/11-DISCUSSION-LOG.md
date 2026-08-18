# Phase 11: Deterministic-Tool-First Intelligence & GSD Runtime Removal - Discussion Log

> **Audit trail only.** Do not use as input to planning, research, or execution agents.
> Decisions are captured in CONTEXT.md — this log preserves the alternatives considered.

**Date:** 2026-08-18
**Phase:** 11-strengthen-helix-s-local-intelligence-architecture-and-remov
**Areas discussed:** Exact token accounting, GSD removal depth + autofill fate, Routing placement + tool-only path, Research invocation model

---

## Exact Token Accounting

Context: `agent-rs/src/tokens.rs` and `agent-rs/src/context/budget.rs` use `tiktoken_rs::cl100k_base` (GPT tokenizer) for all models — a heuristic flagged in CONCERNS.md; llama-server exposes a `/tokenize` endpoint for exact counts.

| Option | Description | Selected |
|--------|-------------|----------|
| Llama /tokenize, cl100k fallback | TokenCounter facade: exact via /tokenize, fallback to cl100k when unavailable/offline | ✓ |
| Hybrid: exact only for compaction | /tokenize only for the 70% threshold, cl100k for cheap per-item checks | |
| Stay with cl100k heuristics | Keep tiktoken everywhere; lowest risk, thresholds stay approximate | |

| Option | Description | Selected |
|--------|-------------|----------|
| In-process LRU cache | Bounded LRU (~256 entries) keyed by text hash; avoids /tokenize per retrieval candidate | ✓ |
| No caching | Every count hits the server; simple but slow retrieval | |
| Persistent SQLite cache | Survives restarts; heavier, requires schema + invalidation | |

| Option | Description | Selected |
|--------|-------------|----------|
| Single facade, all call sites | Replace tiktoken everywhere (compaction, tokens.rs, budget.rs) — one source of truth | ✓ |
| Only compaction + budget | Route only the two hot paths; leave count_message_tokens as-is | |
| Opt-in via config flag | Keep tiktoken default; TokenCounter behind a flag | |

| Option | Description | Selected |
|--------|-------------|----------|
| Fail-fast to fallback, count fallbacks | /tokenize on error → cl100k immediately; never block the loop; track fallback count | ✓ |
| Probe once at startup | Check /tokenize availability once; whole session uses one path | |
| Timeout-based with retry | Short timeout then fallback; slower in degraded conditions | |

**User's choice:** All recommended options — Llama `/tokenize` with fail-fast cl100k fallback, in-process LRU cache, single facade at all call sites, fallback counting.
**Notes:** Emphasis on "counting must never block or fail the agent loop."

---

## GSD Removal Depth + Autofill Fate

Context: Runtime GSD surface = `agent_core/orchestration/` module + `/gsd` dispatch with 18+ `gsd-sdk` subprocess calls (`main.rs:969-1134`) + TUI autofill/command palette implementing validated requirement UX-01.

| Option | Description | Selected |
|--------|-------------|----------|
| Remove entirely | Delete orchestration/ + all /gsd dispatch; GSD becomes purely external | ✓ |
| Keep as internal workflow | Keep Phase state machine as non-GSD internal planning/verification loop | |
| Keep files, no invocation | Keep orchestration/ files, stop gsd-sdk calls; leaves GSD-flavored dead path | |

| Option | Description | Selected |
|--------|-------------|----------|
| Repurpose to Helix commands | Autofill suggests Helix's own commands (research, diagnostics, repair, context inspect) | ✓ |
| Remove autofill entirely | Simplest; drops a validated UX feature from Phase 05 | |
| Suggest-but-don't-execute GSD | Keep /gsd suggestions as copy-paste text for power users | |

| Option | Description | Selected |
|--------|-------------|----------|
| Full clean sweep | Remove GSD env vars, config keys, README refs, hardcoded phase 1 (main.rs:1011), dead gsd_* registry entries | ✓ |
| Remove code, note in README | Keep a documented note that GSD was used to build the project | |
| Minimal removal | Only gsd-sdk invocations; leaves config/README remnants | |

| Option | Description | Selected |
|--------|-------------|----------|
| Delete + update refs | Delete GSD-only tests (gsd_orchestration_validation.rs, slash-command contracts), update eval refs | ✓ |
| Rewrite as native tests | Rewrite to validate Helix's native workflow instead | |
| Leave as-is | Tests would fail to compile once orchestration/ is removed | |

**User's choice:** All recommended options — remove orchestration module + /gsd dispatch entirely; repurpose autofill to Helix commands; full clean sweep of config/env/README; delete GSD-only tests + update references.
**Notes:** "Remove entirely" and "Full clean sweep" chosen over incremental approaches.

---

## Routing Placement + Tool-Only Path

Context: Today `main.rs:602` picks one `RuntimeProfile` at startup; agent always runs the LLM loop. Spec requires HardwareCapabilities/ModelCapabilities/TaskRequirements/RoutingDecision separated, replaceable, testable.

| Option | Description | Selected |
|--------|-------------|----------|
| Per-request classifier | Classify each request before building context; route deterministic vs LLM | ✓ |
| Startup-only decision | Decide once from hardware/model capability; same path for all requests | |
| Startup tiers + per-request pick | Hybrid; more moving parts | |

| Option | Description | Selected |
|--------|-------------|----------|
| Rule-based deterministic set | Self-contained requests (explain code, find callers, git history, run tests) route through tools, no LLM | ✓ |
| LLM-classified | Model decides its own route; adds a round-trip, bad for weak hardware | |
| Rules + LLM fallback | Rules for obvious cases, LLM when ambiguous | |

| Option | Description | Selected |
|--------|-------------|----------|
| Automatic no-model fallback | Model down/unusable → Helix stays operational tool-only; UI states no-LLM mode | ✓ |
| Explicit flag + auto fallback | HELIX_MODE=tool-only or picker choice alongside auto fallback | |
| No tool-only mode | Agent errors if model is down; violates low-hardware goal | |

| Option | Description | Selected |
|--------|-------------|----------|
| Budget tiers per routing tier | local_lite = reduced budget (8-16k), smaller skeleton, priority-only retrieval, shorter max_tokens | ✓ |
| Model-only differentiation | local_lite only changes model choice | |
| Interface only, defer semantics | Build routing interface, defer local_lite meaning until real weak-hardware model tested | |

**User's choice:** All recommended options — per-request rule-based classifier; rule-based deterministic set; automatic no-model fallback (no explicit flag); budget tiers per routing tier.
**Notes:** No hardcoded model names in routing logic.

---

## Research Invocation Model

Context: `WebResearchPipeline` (Phase 09) is gated by `FreshnessClassifier` and invoked via `ContextEngine::enrich_with_research`. Phase adds a clean research decision point.

| Option | Description | Selected |
|--------|-------------|----------|
| Deterministic gate in classifier | Routing classifier flags research_required from query signals; triggers FreshnessClassifier before planning | ✓ |
| Model-callable research tool | Model calls research mid-workflow; unreliable on small models | |
| Gate + tool both | Deterministic gate for obvious cases + research tool for model | |

| Option | Description | Selected |
|--------|-------------|----------|
| Feed brief into context pre-plan | ResearchBrief assembled into context (citations + provenance) before planning | ✓ |
| Reference-by-ID | Brief referenced by ID; planner reads only when needed | |
| Decision point only | No change to brief flow | |

| Option | Description | Selected |
|--------|-------------|----------|
| Reuse FreshnessClassifier | Existing classifier is the staleness arbiter; no new machinery | |
| Freshness + query signals | Add query-type signals (explicit "current version/API" phrasing) on top of freshness | ✓ |
| Flag bypasses freshness | research_required always runs research for flagged queries | |

| Option | Description | Selected |
|--------|-------------|----------|
| Share signals with routing | research_required feeds ResearchBrief AND routing decision (per TaskRequirements model) | ✓ |
| Keep research separate from routing | research_required standalone; routing only looks at reasoning/tool complexity | |

**User's choice:** Deterministic gate in classifier; FreshnessClassifier + query-type signals (chosen over reuse-only to reduce over-triggering); ResearchBrief into context pre-plan; research_required shared with routing.
**Notes:** Research only when stale AND external knowledge is needed.

---

## the agent's Discretion

- `TokenCounter` struct shape and construction (follow `Arc` singleton pattern from `main.rs:608-633`).
- LRU implementation (existing crate vs simple map) — no new heavy dependency.
- Routing module location (suggest `agent-rs/src/agent_core/routing/`).
- Exact `local_lite` budget numbers (8–16k band) and which ContextEngine knobs scale per tier.
- Wave-1 grouping of the spec E correctness fixes.

## Deferred Ideas

- Suggest-but-don't-execute GSD commands in autofill (power-user bridge to external GSD).
- Model-callable research tool (rejected for small-model reliability).
- Persistent SQLite token-count cache.
- Internal non-GSD planning/verification workflow replacing the orchestration module (would be its own phase).