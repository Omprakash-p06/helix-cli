---
plan: 11-01
phase: "11"
status: completed
completed_at: 2026-08-19T00:46:30+05:30
files_modified:
  - agent-rs/src/context/mod.rs
  - agent-rs/src/context/compaction.rs
  - agent-rs/src/main.rs
  - agent-rs/src/server.rs
  - agent-rs/src/config.rs
  - agent-rs/src/audit.rs
  - agent-rs/src/context/memory.rs
  - agent-rs/tests/correctness_fixes_validation.rs
  - agent-rs/tests/plugin_sdk_ide_bridge_validation.rs
---

# Plan 11-01 Summary: Correctness Fixes Completed

## Objective Accomplished
Fixed the 4 critical correctness and reliability bugs identified in PHASE-SPEC.md (Spec E):
1. **Compaction Duplication & Empty-Choices Panic:** Extracted triplicated compaction logic (`main.rs:1233`, `main.rs:1711`, `server.rs:190`) into shared `context::compaction::compact_conversation_if_needed`, guarded against empty `choices` array using `parsed.choices.first()`, and unified all 3 call sites.
2. **Backend Capability Probe Bug:** Fixed double `/v1/v1` URL construction in `config.rs:147-205` by stripping `/v1` from base URL before building `/v1/models` and `/props`, correctly parsing `has_jinja` and `n_ctx` for `context_window`.
3. **Audit Concurrency Lock Fix:** Synchronized `append_event` in `audit.rs` to hold the connection lock across previous hash lookup, SHA-256 calculation, and insert, preventing hash chain forks.
4. **Memory Schema Drift Panic Fix:** Replaced `panic!("prepare failed")` at `context/memory.rs:266` with defensive error handling returning an empty edit ledger.

## Verification
- Created `agent-rs/tests/correctness_fixes_validation.rs` with 4 test scenarios.
- All 4 tests in `correctness_fixes_validation.rs` passed.
- Entire `cargo test --package agent-rs` test suite (33 unit tests + 24 integration suites) passed 100% green.
