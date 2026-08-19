---
plan: 11-06
phase: "11"
status: completed
completed_at: 2026-08-19T12:18:30+05:30
files_modified:
  - agent-rs/src/agent_core/routing/classifier.rs
  - agent-rs/src/context/mod.rs
  - agent-rs/tests/eval_suite_deterministic_first.rs
  - agent-rs/tests/eval_suite_reporting.rs
---

# Plan 11-06 Summary: Pre-Plan Web Research Integration & End-to-End Evaluation Suite

## Objective Accomplished
Integrated deterministic web research gating before planning and validated the entire deterministic-first intelligence architecture (PHASE-SPEC.md Spec B & Decisions D-12, D-13, D-14, D-15):
1. **Deterministic Pre-Plan Research Gate:** Added `research_pattern` regex to `RoutingClassifier` to detect stale keywords, version-specific queries, security advisories, and compiler error signals, setting `research_required: true`.
2. **Pre-Plan ResearchBrief Injection with Strict Provenance Tagging:** Implemented `ContextEngine::build_context_with_research` to run `WebResearchPipeline`, synthesizing a structured `ResearchBrief` and injecting it into context strictly enclosed within `<untrusted_web_content provenance="web_research" security_boundary="strict">` XML boundaries, preserving the Phase 07 security model invariant.
3. **End-to-End Evaluation Suite:** Implemented `agent-rs/tests/eval_suite_deterministic_first.rs` with 6 comprehensive scenarios:
   - `sc1_deterministic_request_bypasses_model`: Git status, diagnostics, and symbol caller lookups route directly to tools with 0ms model inference overhead.
   - `sc2_offline_model_graceful_tool_only_fallback`: Offline model backend triggers `ToolOnlyFallback` without hanging or crashing.
   - `sc3_model_exact_token_budget_enforced`: `TokenCounter` accurately counts tokens and caps context payload within budget.
   - `sc4_research_gate_injects_brief_before_planning`: Stale/version queries trigger research gate and inject briefs within sanitized boundaries.
   - `sc5_dependency_graph_retrieval_relevance`: 1-hop dependency neighbor symbols are retrieved from `import_edges` with score 3.0.
   - `sc6_long_session_memory_retention_across_compactions`: Session goals, constraints, and architectural decisions survive compaction cycles in SQLite memory engine.
4. **Aggregate Reporting Synchronization:** Updated `eval_suite_reporting.rs` and generated `eval-results.json` covering all 14 evaluation scenarios.

## Verification
- `cargo test --manifest-path agent-rs/Cargo.toml --test eval_suite_deterministic_first` passed (6/6 scenarios).
- `cargo test --manifest-path agent-rs/Cargo.toml --test eval_suite_reporting` passed (14/14 scenarios in `eval-results.json`).
- `pytest tests/ -q` passed (52/52 tests).
- Entire workspace `cargo test --manifest-path agent-rs/Cargo.toml` passed 100% green (33 unit tests + 28 integration suites).
