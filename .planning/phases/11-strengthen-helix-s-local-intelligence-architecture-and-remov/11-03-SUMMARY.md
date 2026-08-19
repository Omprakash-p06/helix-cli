---
plan: 11-03
phase: "11"
status: completed
completed_at: 2026-08-19T01:38:00+05:30
files_modified:
  - agent-rs/src/tokens.rs
  - agent-rs/src/context/budget.rs
  - agent-rs/src/server.rs
  - agent-rs/src/main.rs
  - agent-rs/tests/plugin_sdk_ide_bridge_validation.rs
  - agent-rs/tests/token_counter_validation.rs
---

# Plan 11-03 Summary: Unified TokenCounter Facade with llama-server Tokenization & LRU Cache

## Objective Accomplished
Replaced direct approximate `tiktoken-rs` token counting with a unified, model-exact `TokenCounter` facade (PHASE-SPEC.md Spec A & Decisions D-01, D-02, D-03):
1. **Unified TokenCounter Facade:** Implemented `TokenCounter` targeting the model server `/tokenize` endpoint for exact token counts matching the running model's tokenizer.
2. **In-Process LRU Cache:** Implemented a 256-entry LRU cache (`TokenLruCache`) keyed by 64-bit text hash to eliminate redundant HTTP round-trips for repeated strings/symbols.
3. **Resilient Fail-Fast Fallback:** Implemented 200ms timeout with automatic fallback to `cl100k_base` and character-based defensive estimation, tracking fallback invocations via `AtomicUsize`.
4. **Execution Loops & Server Integration:** Wired `TokenCounter` singleton through `main.rs` (TUI loop, Terminal REPL, HUD context snapshot updates) and `server.rs` (`AppState` and `chat_handler`). Documented synchronous budget calculation via `count_tokens_sync` in `context/budget.rs`.
5. **Validation Suite:** Created `agent-rs/tests/token_counter_validation.rs` covering offline fallback, LRU cache hit, empty string fast-path, and message token calculation with metadata framing.

## Verification
- `cargo test --manifest-path agent-rs/Cargo.toml --test token_counter_validation` passed (4/4 tests).
- Full test suite `cargo test --manifest-path agent-rs/Cargo.toml` passed 100% green (33 unit tests + 25 integration test suites).
