---
phase: 11
slug: strengthen-helix-s-local-intelligence-architecture-and-remov
status: draft
nyquist_compliant: true
wave_0_complete: false
created: 2026-08-18
---

# Phase 11 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.

---

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | Rust `cargo test` (built-in + tokio) & Python `pytest` |
| **Config file** | `agent-rs/Cargo.toml` & `setup.py` / `tests/` |
| **Quick run command** | `cargo test --package agent-rs -q` |
| **Full suite command** | `cargo test --package agent-rs -q && pytest tests/ -q` |
| **Estimated runtime** | ~35 seconds |

---

## Sampling Rate

- **After every task commit:** Run `cargo test --package agent-rs -q`
- **After every plan wave:** Run `cargo test --package agent-rs -q && pytest tests/ -q`
- **Before `/gsd:verify-work`:** Full suite must be green
- **Max feedback latency:** 40 seconds

---

## Per-Task Verification Map

| Task ID | Plan | Wave | Requirement | Test Type | Automated Command | File Exists | Status |
|---------|------|------|-------------|-----------|-------------------|-------------|--------|
| 11-01-T1 | 01 | 1 | Spec E (Compaction) | unit | `cargo test --package agent-rs --test correctness_fixes_validation -- test_compaction_` | ❌ W0 | ⬜ pending |
| 11-01-T2 | 01 | 1 | Spec E (Probe & Audit) | unit | `cargo test --package agent-rs --test correctness_fixes_validation -- test_probe_` | ❌ W0 | ⬜ pending |
| 11-01-T3 | 01 | 1 | Spec E (Memory Panic) | unit | `cargo test --package agent-rs --test correctness_fixes_validation -- test_memory_` | ❌ W0 | ⬜ pending |
| 11-02-T1 | 02 | 1 | Spec D (Delete Orchestration) | unit | `cargo test --package agent-rs -q` | ✅ | ⬜ pending |
| 11-02-T2 | 02 | 1 | Spec D (Clean main & TUI) | unit | `cargo test --package agent-rs --test gsd_removal_validation` | ❌ W0 | ⬜ pending |
| 11-03-T1 | 03 | 2 | Spec A (TokenCounter Facade) | unit | `cargo test --package agent-rs --test token_counter_validation` | ❌ W0 | ⬜ pending |
| 11-03-T2 | 03 | 2 | Spec A (TokenCounter Call Sites) | integration | `cargo test --package agent-rs -q` | ✅ | ⬜ pending |
| 11-04-T1 | 04 | 2 | Spec A (Relevance & Graph Retrieval) | unit | `cargo test --package agent-rs --test context_engine_strengthening -- test_relevance_` | ❌ W0 | ⬜ pending |
| 11-04-T2 | 04 | 2 | Spec A (Budget Tiers & Debug Info) | unit | `cargo test --package agent-rs --test context_engine_strengthening -- test_budget_` | ❌ W0 | ⬜ pending |
| 11-05-T1 | 05 | 3 | Spec C (Capabilities Model) | unit | `cargo test --package agent-rs --test routing_capability_validation -- test_capabilities_` | ❌ W0 | ⬜ pending |
| 11-05-T2 | 05 | 3 | Spec C (Deterministic Classifier & Fallback) | integration | `cargo test --package agent-rs --test routing_capability_validation -- test_routing_` | ❌ W0 | ⬜ pending |
| 11-06-T1 | 06 | 3 | Spec B (Pre-Plan Research Gate) | unit | `cargo test --package agent-rs --test eval_suite_deterministic_first -- test_research_gate_` | ❌ W0 | ⬜ pending |
| 11-06-T2 | 06 | 3 | Spec B & Eval (E2E & Reporting) | integration | `cargo test --package agent-rs --test eval_suite_reporting -q` | ✅ | ⬜ pending |

*Status: ⬜ pending · ✅ green · ❌ red · ⚠️ flaky*

---

## Wave 0 Requirements

- [ ] `agent-rs/tests/correctness_fixes_validation.rs` — unit test suite for compaction, capability probe, audit lock, memory schema drift
- [ ] `agent-rs/tests/gsd_removal_validation.rs` — verification that Helix runs without GSD runtime dependencies
- [ ] `agent-rs/tests/token_counter_validation.rs` — unit tests for `TokenCounter` LRU caching and fallback
- [ ] `agent-rs/tests/context_engine_strengthening.rs` — tests for graph neighbor expansion, relevance scoring, and budget tiers
- [ ] `agent-rs/tests/routing_capability_validation.rs` — tests for request classification and tool-only fallback
- [ ] `agent-rs/tests/eval_suite_deterministic_first.rs` — end-to-end evaluation for deterministic intelligence pipeline

---

## Manual-Only Verifications

| Behavior | Requirement | Why Manual | Test Instructions |
|----------|-------------|------------|-------------------|
| Real llama.cpp live inference | Low-Hardware Goal | Requires running local GPU/CPU llama-server binary with model loaded | Start llama-server with Gemma 4 E4B, execute a prompt in terminal and TUI mode, observe memory and response. |

---

## Validation Sign-Off

- [x] All tasks have `<automated>` verify or Wave 0 dependencies
- [x] Sampling continuity: no 3 consecutive tasks without automated verify
- [x] Wave 0 covers all MISSING references
- [x] No watch-mode flags
- [x] Feedback latency < 40s
- [x] `nyquist_compliant: true` set in frontmatter

**Approval:** approved 2026-08-18
