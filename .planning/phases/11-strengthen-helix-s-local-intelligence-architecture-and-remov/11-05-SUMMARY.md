---
plan: 11-05
phase: "11"
status: completed
completed_at: 2026-08-19T02:11:15+05:30
files_modified:
  - agent-rs/src/agent_core/mod.rs
  - agent-rs/src/agent_core/routing/mod.rs
  - agent-rs/src/agent_core/routing/classifier.rs
  - agent-rs/src/main.rs
  - agent-rs/src/server.rs
  - agent-rs/tests/routing_capability_validation.rs
  - agent-rs/tests/plugin_sdk_ide_bridge_validation.rs
---

# Plan 11-05 Summary: Capability-Aware Routing Layer & Tool-Only Operation Fallback

## Objective Accomplished
Established capability-aware request routing and deterministic tool execution (PHASE-SPEC.md Spec C & Decisions D-08, D-09, D-10, D-11):
1. **Capability Model Separation:** Defined `HardwareCapabilities`, `ModelCapabilities`, `TaskRequirements`, and `RoutingDecision` in `agent_core/routing/mod.rs` mapping directly from `RuntimeProfile` and `BackendCapabilities`.
2. **Pre-Compiled Rule-Based Per-Request Classifier:** Implemented `RoutingClassifier` with pre-compiled `regex::Regex` patterns (`git`, `cargo`/`pytest`, `diagnose`/system info, and `find_caller`/symbol usage). Routes deterministic requests directly to deterministic tools with 0ms classification latency.
3. **Graceful Tool-Only Fallback:** If the model server is offline or unreachable (`is_available = false`), Helix automatically routes to `RoutingDecision::ToolOnlyFallback`, executing deterministic commands and notifying the user instead of hanging or crashing.
4. **Hardware-Tuned Context Allocation:** Mapped `HardwareCapabilities` to `LocalLite` (8k) or `LocalStandard` (32k) context tiers based on VRAM and CPU constraints without hardcoding model names.
5. **Entry-Point Wiring:** Integrated `RoutingClassifier` into terminal interactive loop, TUI action submit loop, and Axum `/chat` web server endpoint.

## Verification
- `cargo test --manifest-path agent-rs/Cargo.toml --test routing_capability_validation` passed (5/5 tests).
- `cargo test --manifest-path agent-rs/Cargo.toml --test plugin_sdk_ide_bridge_validation` passed (15/15 tests).
- Entire workspace `cargo test --manifest-path agent-rs/Cargo.toml` passed 100% green (33 unit tests + 27 integration suites).
