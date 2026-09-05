# Codebase Concerns

**Analysis Date:** 2026-09-05

## Recently Resolved (verified at this mapping)

These issues were fixed by the Phase-12 code-review passes and are no longer actionable — listed so they are not re-reported:

- **Hardcoded Razorpay API key removed** (CR-01) — `RazorpayAdapter` now reads `RAZORPAY_API_KEY` from the environment only; `test_mode` defaults to true.
- **Integer overflow in `gen_range_u64` / `gen_range_u32`** (CR-02/CR-03) — `agent-rs/src/razorpay/simulator.rs` now widens to `u64` with checked arithmetic / `wrapping`-free range math.
- **Idempotency TTL timestamp tracking** (WR-01) — `IdempotencyStore` stores the insert timestamp per key and `cleanup_expired()` drops entries older than TTL (see `agent-rs/src/razorpay/idempotency.rs`).
- **Heuristic classification for `UNKNOWN_FAILURE`** (WR-06) — `DiagnosisEngine::classify()` now maps EXPIRED status / high attempt counts instead of always escalating (see `agent-rs/src/razorpay/diagnosis.rs`).
- **CI security audit** (WR-12) — `.github/workflows/ci.yml` now runs `rustsec/audit-check` after `cargo test`.
- **Stale "compilation failure" reports** — the codebase builds cleanly (`cargo check` passes) and all razorpay validation suites pass (22 + 2 + 3 tests). Files like `agent-rs/error.txt` / `error.log` are gitignored leftovers from an earlier build state and should be deleted.

## Tech Debt

### `main.rs` monolith (~2,100 lines)
- **Issue:** `agent-rs/src/main.rs` holds server-flavor detection, watchdog boot, system prompts, HTTP retry/recovery helpers, the TUI event loop, the terminal REPL loop, the LLM round-trip loop, and the audit-query path in one file.
- **Impact:** Hard to test in isolation; a change to one mode risks breaking another; several helper functions (`send_with_recovery`, `send_with_retry`, `send_with_forced_retry`) are only reachable from this file.
- **Fix approach:** Extract `llm_loop.rs`, `http_client.rs`, `mode_handler.rs`; keep `main.rs` as a thin dispatcher.

### Duplicated/contradictory command-policy lists
- **Issue:** `DANGEROUS_COMMANDS` exists in both `scripts/config.py:439` and `agent-rs/src/security/policy.rs:154` (the Rust list adds `sudo`), and entries `chmod`/`systemctl` also appear in the `ALLOWLIST` at `policy.rs:149-151`. Classification logic for these commands is split across `validate_command` and the `matches!(first_lower, "chmod" | "chown" | "systemctl")` check at `policy.rs:522`.
- **Why:** Lists evolved independently in the Python and Rust layers.
- **Impact:** Ambiguous allow/dangerous semantics; risk that a future edit to one list silently changes enforcement in only one language.
- **Fix approach:** Make the Rust policy the single source of truth (Python config already feeds Rust at startup) and remove overlapping allowlist entries or document the precedence explicitly.

### Razorpay `expected_policy_decision` / `is_recoverable` mirror policy rules
- **Issue:** `agent-rs/src/razorpay/simulator.rs` re-encodes the recovery policy (functions `expected_policy_decision`, `is_recoverable`, and the `EvaluationDataset` known-outcome generation) so eval metrics can compute accuracy/false-recovery without a live policy run.
- **Why:** Needed to score the pipeline against labeled data.
- **Impact:** Changing a rule in `policy.rs` without updating the simulator mirror silently skews the accuracy metrics (tests catch only a subset — see coverage gaps).
- **Fix approach:** Derive expected outcomes from `PolicyEngine` itself during dataset generation, or add a cross-check test that `expected_policy_decision` matches `PolicyEngine::evaluate` across all categories/attempt counts.

### Razorpay subsystem is library-only with duplicated state concepts
- **Issue:** `agent-rs/src/razorpay/` is a self-contained buildathon subsystem with its own `FinancialAuditLedger` (SQLite, `razorpay/audit.rs`) that duplicates the pattern of the main `AuditStore` (`src/audit.rs`), and its own `IdempotencyStore` concept.
- **Why:** Deliberate isolation for the hackathon deliverable.
- **Impact:** Two audit implementations to maintain; razorpay concepts (idempotency, hash chain) could be shared abstractions if the subsystem becomes a product feature.
- **Fix approach:** If kept beyond the buildathon, extract `agent-rs` razorpay code into its own crate or gate behind a feature flag; otherwise leave as a documented demo module.

### Python→Rust config via subprocess
- **Issue:** `agent-rs/src/config.rs` `load_from_python()` shells out to `python` and parses stdout as JSON; `main.rs` also text-parses `scripts/config.py` for GPU-layer hints (`read_config_layer_values()`).
- **Impact:** Fragile (any `print()` in config output breaks parsing), requires Python at runtime, and is an arbitrary-code-execution surface.
- **Fix approach:** Generate a JSON/TOML config artifact during setup and load that from Rust.

## Known Bugs

**`chmod`/`systemctl` in both allowlist and dangerous list** (`agent-rs/src/security/policy.rs:149-155`):
- **Symptoms:** Ambiguous policy classification for these commands across the two checks at lines 276 and 522.
- **Trigger:** Policy evaluation of commands named in both lists.
- **Workaround:** None needed today (extra checks at line 522 treat them as dangerous), but the contradiction invites future regressions.
- **Root cause:** List drift between Python and Rust.

**Context-engine init failure silently degrades** (`agent-rs/src/main.rs:650`):
- **Symptoms:** `ctx_engine.initialize()` failure is swallowed via `unwrap_or_else` → agent continues with no symbol index.
- **Impact:** `search_codebase`/repo-skeleton features silently unavailable; user sees only a warning line.
- **Fix approach:** Surface a clear `/status`-visible degraded state and allow retry.

**Hardcoded relative log paths** (`agent-rs/src/main.rs:read_server_stderr_log`, `resolve_server_launch_context`):
- **Symptoms:** OOM-excerpt and server-boot helpers check `logs/...` and `../logs/...` relative to cwd.
- **Impact:** Fails silently when the agent runs from an unexpected working directory (e.g., `cargo run` from repo root vs. `agent-rs/`).
- **Fix approach:** Resolve paths from the executable/manifest location or a config value.

## Security Considerations

**Python-subprocess config bridge** (`agent-rs/src/config.rs`):
- **Risk:** Inline Python executed via `Command::new("python")`; a tampered `config.py` or Python env runs code with agent privileges.
- **Current mitigation:** The invoked script is a hardcoded literal; only reads `config.py`.
- **Recommendations:** Prefer a generated JSON config; if kept, verify the python path and don't interpolate user input.

**Razorpay API key handling** (`agent-rs/src/razorpay/adapters/razorpay.rs`):
- **Risk:** A live `RAZORPAY_API_KEY` in the environment plus a non-`mock://` base URL would perform real capture POSTs.
- **Current mitigation:** `test_mode` always true; `mock://`/empty URL short-circuits; empty key → `AdapterError::Authentication`; policy + idempotency gates run first.
- **Recommendations:** For any real deployment, add explicit opt-in (feature/env flag) for live endpoints and log/alert every non-mock capture.

**Docker sandbox unavailable ⇒ silent host fallback** (`agent-rs/src/security/sandbox.rs`, `agent-rs/src/agent_core/tool_runtime.rs`):
- **Risk:** When Docker is absent, `try_sandboxed_command` falls back to host execution, defeating the sandbox intent.
- **Current mitigation:** Command policy, blocklist, path checks still apply.
- **Recommendations:** Log a prominent warning when sandboxing is requested but unavailable; consider denying by default in strict personas.

**Audit chain correctness** (`agent-rs/src/razorpay/audit.rs`, `agent-rs/src/audit.rs`):
- **Risk:** If record IDs collide or ordering assumptions break, chain validation could silently pass invalid histories.
- **Current mitigation:** `record_id` embeds payment id + timestamp micros + a global counter; `validate_chain()` walks hashes.
- **Recommendations:** Add monotonic per-ledger sequence enforced by SQLite AUTOINCREMENT rather than a process-global `AtomicU64`.

## Performance Bottlenecks

**Mutex-serialized SQLite writes** (`agent-rs/src/audit.rs` and `agent-rs/src/razorpay/audit.rs`):
- **Problem:** `std::sync::Mutex<rusqlite::Connection>` serializes every append/verify; every tool call appends audit events.
- **Measurement:** Not profiled; contention scales with concurrent tool executions (web/server mode).
- **Improvement path:** Batch appends, use a single writer task + channel, or `tokio::sync::Mutex` off the async path.

**Token counter lock contention** (`agent-rs/src/tokens.rs`):
- **Problem:** `Mutex<TokenLruCache>` guards every count; `count_message_tokens` counts per message.
- **Improvement path:** `parking_lot::Mutex`/`dashmap`, or precompute per-message counts at append time.

**`send_with_recovery` compounding retries** (`agent-rs/src/main.rs`):
- **Problem:** 3 attempts (`send_with_retry`) then, on transient failure, model-server boot + up to 45 forced retries.
- **Impact:** Worst case ~48 sequential requests with delays when the server is down; the watchdog caps restarts/backoff, so impact is bounded but slow.
- **Improvement path:** Single retry budget shared across phases; surface a clear "server unreachable" state earlier.

## Fragile Areas

**`server.rs` spawned chat tasks** (`agent-rs/src/server.rs`):
- **Why fragile:** `tokio::spawn` per chat request with inner spawned lifecycle-forwarding tasks and `mpsc` channels; client disconnect handling relies on channel drop propagation.
- **Safe modification:** Add explicit cancellation via `tokio::select!` on a shutdown/abort signal; track JoinHandles.
- **Test coverage:** End-to-end server streaming covered by eval suites, not unit tests.

**`SnapshotManager` Windows path unimplemented** (`agent-rs/src/agent_core/repair/snapshots.rs`):
- **Why fragile:** Windows VSS restore is `#[allow(dead_code)]`/not implemented; transactional repair rollback is effectively Linux-only.
- **Safe modification:** Gate with `#[cfg(target_os = "linux")]` and return a clear unsupported error on Windows.

**Razorpay generator arithmetic** (`agent-rs/src/razorpay/simulator.rs`):
- **Why fragile:** Range math on `u32`/`u64` with modulo bias; recent overflows (CR-02/CR-03) show it is easy to regress.
- **Safe modification:** Keep `SimpleRng`'s checked-range helpers unit-tested (property tests for `min..=max` bounds).

## Scaling Limits

- **Audit DB growth** — `AuditStore`/`FinancialAuditLedger` SQLite tables have no retention/rotation; `query_events` is unbounded. Add TTL/pagination for long-lived sessions.
- **In-memory idempotency** — `IdempotencyStore` (`HashMap` + TTL) does not survive restart or scale across processes; fine for the demo/eval scope, insufficient for a real retry pipeline (would need a durable store).
- **Context-engine index** — full-workspace Tree-sitter indexing on huge repos is slow (incremental indexing helps); compaction sends early history to the LLM, which can itself be expensive.

## Dependencies at Risk

- **`mockito` (dev)** — declared in `agent-rs/Cargo.toml` but unused anywhere in source/tests. Either write the missing adapter HTTP integration test with it (recommended) or drop it.
- **`windows-service` / `service-manager`** — Windows-only crates compiled unconditionally; add `#[cfg(target_os = "windows")]` target deps to trim Linux/macOS builds.
- **`bollard`** — heavy Docker client used only when sandboxing is active; systems without Docker silently skip it (see security note above).
- **Local llama.cpp/KoboldCPP builds** — no third-party risk but setup-time cost (multi-backend CMake builds, GPU-layer sweeps).

## Missing Critical Features

- **No structured logging** (`println!`/`eprintln!` everywhere) — can't filter/route logs; stdout mixes with server output in web mode. Priority: High.
- **No graceful shutdown in the Rust binary** — SIGINT handling lives in `start.py`; orphaned model-server processes possible. Priority: High.
- **`governor` rate limiting not applied to LLM request path** (`agent-rs/src/server.rs`) — dependency present, per-request throttling absent. Priority: Medium.
- **Razorpay has no durable, restart-safe dedupe/ledger lifecycle** — an eval/demo artifact; would need storage-backed idempotency + ledger rotation to be production-viable.

## Test Coverage Gaps

- **Razorpay adapter live-HTTP path untested** — `mock://` short-circuit and policy/duplicate rejection paths are covered; the real `POST /payments/{id}/capture` serialization/auth flow is not (that is what `mockito` was added for). Priority: Medium.
- **`eval_validation.rs` metrics use synthetic `RecoveryResult`s** (all events "recovered") rather than a full `RecoveryWorkflow.process_batch()` run — so end-to-end metric accuracy vs. policy isn't asserted. Priority: Medium.
- **Policy↔simulator mirror** — no test asserts `expected_policy_decision`/`is_recoverable` agree with `PolicyEngine::evaluate` across all categories and attempt counts. Priority: High (cheap to add).
- **`main.rs` monolith** has no unit coverage (REPL loop, watchdog retry ladder, OOM-excerpt parsing). Priority: Low-Medium.
- **Python integration tests** (`tests/test_accuracy.py`, `tests/eval.py`) require a live LLM server and don't run in the pytest CI job deterministically.

---

*Concerns audit: 2026-09-05*
*Update as issues are fixed or new ones discovered*
