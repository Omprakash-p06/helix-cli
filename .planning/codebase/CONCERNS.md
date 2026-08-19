# Codebase Concerns

**Analysis Date:** 2026-08-19

## Tech Debt

**[Monolith files — orchestration, TUI, setup]:** 
- Issue: The agent entry point, terminal REPL, TUI orchestration glue, and tool loop all live in a few oversized files with mixed responsibilities:
  - `agent-rs/src/main.rs` — 1930 lines (CLI parsing, retry logic, watchdog boot, terminal REPL, streaming parser, tool dispatch, TUI event loop, slash commands)
  - `agent-rs/src/tui.rs` — 1920 lines with `#![allow(dead_code)]` at module top (line 1)
  - `agent-rs/src/tools.rs` — 897 lines of tool registrations + execution
  - `setup.py` — 1169 lines (dependency install, Rust toolchain, llama.cpp build, CUDA detection, config generation)
  - `scripts/system_check.py` — 734 lines (hardware detection, tier mapping, config writing)
- Impact: Any change to the REPL/streaming/tool loop risks touching unrelated logic; review difficulty scales with file size; the `#![allow(dead_code)]` in `tui.rs` hides genuinely unused code paths (confirmed still present).
- Fix approach: Split `main.rs`'s terminal loop into a `terminal.rs` module; merge the two LLM loops (see Fragile Areas); split `setup.py` by concern (deps/build/config).

**[Two parallel LLM loop implementations]:** 
- Issue: The agentic conversation loop exists twice: the terminal REPL loop in `agent-rs/src/main.rs:1193` (default `HELIX_UI_MODE=terminal`) and `run_llm_loop_tui` in `agent-rs/src/main.rs:1610-1628` (`HELIX_UI_MODE=tui`, 17 parameters including the unused `_diagnostic_engine` at line 1625). Each has its own action-round guard (lines 1194 and 1636), its own compaction call site (1204, 1651), and its own streaming/tool-dispatch code.
- Impact: Behavior drift between terminal and TUI modes; a fix applied to one loop (e.g. temperature handling, error recovery) silently misses the other. The unused `_diagnostic_engine` parameter is passed at both call sites (`main.rs:827`, `main.rs:888`) but never read inside.
- Fix approach: Extract one shared `run_agentic_round(...)` used by both loops; drop `_diagnostic_engine`.

**[Near-duplicate retry functions]:** 
- Issue: `send_with_retry` (`agent-rs/src/main.rs:338`) and `send_with_forced_retry` (`agent-rs/src/main.rs:521`) are identical except for the retryable check; the retry policy env `HELIX_HTTP_RETRY_DELAY_MS` is parsed twice (lines 345 and 528).
- Impact: Behavior drift risk; a retry-policy change must be made in two places.
- Fix approach: Collapse into one function with a `retry_filter: fn(&Error) -> bool` argument.

**[Duplicated security policy across Python and Rust]:** 
- Issue: Destructive-command blacklists are maintained twice: `BLOCKLIST`/`is_blocked_command`/`DANGEROUS_COMMANDS` in `scripts/config.py` (lines 147-188, 439) vs `BLOCKED_COMMAND_PATTERNS`/`DANGEROUS_COMMANDS`/`blocked_command_reason` in `agent-rs/src/security/policy.rs` (lines 154-239). `setup.py:1101` writes a third copy into generated config.
- Impact: A block added to one side silently doesn't apply to the other.
- Fix approach: Single source of truth (shared JSON/policy file consumed by both), or documented ownership with a drift test.

**[Config-as-code bridge]:** 
- Issue: `AppConfig::load_from_python()` in `agent-rs/src/config.rs:64-131` embeds a Python script as a raw string and shells out to `python -c` at every agent startup; `scripts/config.py` is a generated, user-editable file whose code executes with full user privileges.
- Impact: Requires `python` on PATH at runtime (fails with confusing error if absent); a tampered/generated config executes arbitrary code at startup; no JSON schema contract between the Python side and the Rust `AppConfig` struct (silent defaults on mismatch).
- Fix approach: Generate a `runtime_config.json` from Python at launch instead of executing Python from Rust, or vendor a `config.json` loader.

**[Generated config dual-path fragility]:** 
- Issue: `setup.py:1025-1108` (`generate_config`) has two code paths — regex in-place edits when `scan_models_directory` exists in the file, full rewrite otherwise. A user-edited line that fails to match `^VAR\s*=.*$` (e.g. leading whitespace, comments) silently appends a duplicate variable; last-definition-wins in Python.
- Fix approach: Move runtime-tunable values into a separate `runtime_settings.json` merged at load, leaving `config.py` read-only.

**[Stale/incorrect comments and dead params]:** 
- Issue: `start.py:378` claims "Using shell=True for npm command wrapper" but the code passes a list with no `shell=True`; `run_llm_loop_tui` carries the unused `_diagnostic_engine` param; `agent-rs/src/tui.rs:1` has `#![allow(dead_code)]`.
- Impact: Misleads future maintainers; dead parameters invite misuse.
- Fix approach: Delete or correct the comment; drop unused params; remove the allow or enumerate the dead items.

**[Test artifacts left in the working tree]:** 
- Issue: `agent-rs/test_audit.db`, `agent-rs/test_audit_filters.db`, `agent-rs/test_audit_tamper.db` are gitignored but present in the working tree (written to cwd by cargo test).
- Impact: Repo hygiene; harmless but indicates tests write to cwd rather than a temp dir.
- Fix approach: Point tests at `std::env::temp_dir()` (the memory.rs tests already do this).

## Known Bugs

**[`HELIX_SERVER_PORT` non-numeric crashes the launcher]:** 
- Symptoms: `ValueError` traceback at startup.
- Files: `start.py:158` — `int(os.environ.get("HELIX_SERVER_PORT", str(config.SERVER_PORT)))`
- Trigger: `HELIX_SERVER_PORT=abc python start.py`.
- Fix: Parse defensively and fall back to `config.SERVER_PORT`.

**[Eval harness points at a nonexistent binary]:** 
- Symptoms: `tests/eval.py` silently runs a binary that does not exist; the agentic eval suite never actually executes the agent unless `AGENT_BIN` is set.
- Files: `tests/eval.py:39-49` looks for `agent-rs/target/debug/agent-rs(.exe)`, but the crate's only binary is named `helix-agent` (`agent-rs/Cargo.toml:10-12`) and the built artifact is `agent-rs/target/debug/helix-agent.exe`.
- Trigger: `python tests/eval.py` after a normal `cargo build`.
- Fix: Update candidate names to `helix-agent`/`helix-agent.exe`.

**[Orphaned-server cleanup can kill an unrelated process]:** 
- Symptoms: `logs/server.pid` holds a stale PID that the OS has reused by another process; `clean_orphaned_servers()` in `start.py:236-252` runs `taskkill /F /PID` / `os.kill(pid, 9)` on it without ownership verification.
- Files: `start.py:236-252`
- Impact: Data loss or corruption of an unrelated application on startup.
- Mitigation note: The Rust watchdog (`agent-rs/src/watchdog.rs:172-228`) correctly verifies `started_by` + PID match before killing — the Python path bypasses this safety contract.
- Fix: Port the ownership check (JSON ownership file with `started_by`) into `clean_orphaned_servers`.

**[Watchdog `terminate` is Unix-only]:** 
- Symptoms: `kill -TERM` command fails on Windows (no `kill` binary), so server termination via the watchdog errors.
- Files: `agent-rs/src/watchdog.rs:177-191`
- Trigger: Recovery path on Windows after model server failure.
- Fix: `cfg(target_os = "windows")` branch using `taskkill` or `TerminateProcess`.

## Security Considerations

**[Web API: permissive CORS + no authentication + tool execution]:** 
- Risk: `agent-rs/src/server.rs:105` uses `CorsLayer::permissive()` on an Axum server whose `/chat` endpoint executes terminal commands and writes files (deterministic tool path at `server.rs:176-188` calls `tool.execute` directly). Bound to `127.0.0.1` only (server.rs:119), but any website open in the user's browser can POST to `http://127.0.0.1:3000/chat` (CSRF / DNS-rebinding); permissive CORS lets the browser read the SSE responses too. No API key/token is checked anywhere; the web UI (`web-ui/src/App.tsx:38`) fetches `/chat` with no auth header.
- Files: `agent-rs/src/server.rs:99-129, 162-448`; `web-ui/src/App.tsx:38`
- Current mitigation: Bind to loopback; policy engine still applies via the `ToolRuntime` for non-deterministic paths; SSRF guard on web-research fetch.
- Recommendations: Replace with `CorsLayer::allow_origin("http://localhost:5173")` or same-origin; add a per-launch bearer token passed to the web UI; add per-IP rate limiting on `/chat` (the `governor` crate is a dependency but only used in `agent-rs/src/agent_core/web_research/worker.rs:6-43`).

**[Shell tool lacks its own policy enforcement (defense-in-depth gap)]:** 
- Risk: `execute_run_terminal_command` (`agent-rs/src/tools.rs:491-535`) invokes `cmd /C` / `sh -c` with full shell semantics and only checks `blocked_command_reason` plus the `dangerous_commands` list — metacharacter and allowlist enforcement exists solely in the `ToolRuntime` wrapper (`execute_sync` → `evaluate_tool_call`, `agent-rs/src/agent_core/tool_runtime.rs:138-292`). Two call sites invoke registry tools directly, bypassing the wrapper: the deterministic routing path in `agent-rs/src/server.rs:176-188` and the terminal REPL in `agent-rs/src/main.rs:1162-1166`.
- Files: `agent-rs/src/tools.rs:180-191, 491-535`; `agent-rs/src/server.rs:176-188`; `agent-rs/src/main.rs:1162-1166`
- Recommendations: Make `RunTerminalCommandTool::execute` validate via `PolicyEngine` before spawning the shell.

**[Silent sandbox fallback to host execution]:** 
- Risk: `try_sandboxed_command` in `agent-rs/src/agent_core/tool_runtime.rs:294-308` returns `None` (→ host execution) when Docker is unavailable, even though `sandbox_interpreters=true` is the configured security posture. Users who believe interpreter commands run inside a container get them executed directly on the host.
- Files: `agent-rs/src/agent_core/tool_runtime.rs:240-242, 294-308`
- Current mitigation: Policy engine still gates the command string before the fallback path.
- Recommendations: Log a prominent warning on fallback, or fail closed with an explicit config opt-out.

**[Destructive `git` commands escape risk classification]:** 
- Risk: `is_medium_risk_command` (`agent-rs/src/security/policy.rs:514-531`) flags only `git commit|push|reset|rebase`. `git clean -fdx` (deletes all untracked files) and `git checkout -- .` (discards all local edits) run without approval under the default `workspace_write` tier.
- Files: `agent-rs/src/security/policy.rs:526-531`
- Recommendations: Add `clean`, `checkout`, `restore`, `stash drop`, `branch -D` to the medium-risk set.

**[Untrusted-URL attribute injection in web-research wrapper]:** 
- Risk: `wrap_untrusted` in `agent-rs/src/agent_core/web_research/sanitize.rs:163-165` interpolates the raw URL into the `source="..."` XML attribute without escaping quotes — a URL containing `"` can break out of the attribute and inject markup into the prompt.
- Files: `agent-rs/src/agent_core/web_research/sanitize.rs:163-165`
- Recommendations: Escape quotes/`<`/`>` or use XML escaping when embedding the source URL.

**[Python: broad exception swallowing and `os.system`]:** 
- Risk: Bare `except Exception: pass` is pervasive across `start.py`, `setup.py`, `scripts/*.py` (e.g. `start.py:251-252, 283-284, 300-301`), hiding real failures (notably the PID write and orphan cleanup failures). `os.system('cls'...)` at `start.py:354` is a shell invocation.
- Files: `start.py`, `setup.py`, `scripts/system_check.py`, `scripts/start_server.py`
- Recommendations: Log at debug level instead of swallowing; replace `os.system` with `subprocess.run([...])`.

**[Windows snapshot creation requires admin and is hardcoded to C:]** 
- Risk: `create_snapshot` on Windows (`agent-rs/src/agent_core/repair/snapshots.rs:42-53`) runs `vssadmin create shadow /for=C:` — requires elevated privileges and only covers the C: drive; `restore_snapshot` on Windows (`snapshots.rs:90-96`) is a stub returning `PlatformNotSupported("VSS restore not yet implemented in MVP")`, so a failed repair on Windows always reports rollback failure with no recovery.
- Files: `agent-rs/src/agent_core/repair/snapshots.rs:42-53, 90-96`
- Recommendations: Fail repair tools early on Windows with a clear message, or implement file-level shadow copy. Additionally, on Linux `sources` is hardcoded to `vec![PathBuf::from("/etc")]` (`snapshots.rs:29`) — snapshots never cover the workspace being repaired.

## Performance Bottlenecks

**[`cargo run` (debug build) launches the agent]:** 
- Problem: `start.py:376-383` runs `cargo run --quiet` — a debug build of a 1930-line `main.rs` with heavy deps (ratatui, axum, tree-sitter). Cold start includes a full cargo recompile check each launch; debug builds are 10-50x slower than release for the token loop.
- Files: `start.py:376-383`
- Improvement path: Build `--release` once in `setup.py` and invoke the binary directly.

**[Synchronous context indexing at startup]:** 
- Problem: `ctx_engine.initialize()` (`agent-rs/src/main.rs:649-655`) scans and symbol-indexes the workspace synchronously before the UI starts. It is incremental (only changed files re-indexed) but still blocks startup on first run of a large repo.
- Files: `agent-rs/src/main.rs:644-655`; `agent-rs/src/context/indexer.rs`
- Improvement path: Stream the index build behind the UI with a progress event, or cap initial scan to top-N files.

**[Config import spawns `nvidia-smi` every launch]:** 
- Problem: `detect_gpu_vram_gb()` (`scripts/config.py:40-63`) runs an `nvidia-smi` subprocess at import time, and `config.py` is imported by `start.py`, `start_server.py`, `setup.py`, `system_check.py`, **and** the Rust `load_from_python` bridge — 2-4 subprocess spawns per launch.
- Files: `scripts/config.py:40-63`
- Improvement path: Cache to a small JSON file with an mtime check.

**[Compaction rewinds context with a full-history summary request]:** 
- Problem: At 70% context usage the agent blocks the conversation for a full non-streamed summary round-trip (`agent-rs/src/context/compaction.rs:41-52`), then re-injects the tail. During that window no user input is processed and the request can double latency on slow local models.
- Files: `agent-rs/src/context/compaction.rs`
- Improvement path: Run compaction asynchronously into a stashed summary, or pre-compact incrementally.

**[Audit queries load the full table into memory]:** 
- Problem: `query_events` (`agent-rs/src/audit.rs:138-212`) builds SQL with no `LIMIT`; `--audit-query` (`agent-rs/src/main.rs:730-752`) fetches every row into a `Vec` and `verify_chain` (`audit.rs:214-273`) scans all rows.
- Files: `agent-rs/src/audit.rs:138-212, 214-273`; `agent-rs/src/main.rs:730-752`
- Improvement path: Add a `LIMIT`/pagination to `query_events`.

## Fragile Areas

**[Web-mode approvals block on the terminal]:** 
- Files: `agent-rs/src/main.rs:622-626` (requester always installed unless `exec_mode == "server"`), `agent-rs/src/agent_core/tool_runtime.rs` (`handle.block_on` on the requester)
- Why fragile: In `HELIX_UI_MODE=web`, high-risk tools require approval from `InquirePermissionRequester`, a terminal-only prompt. The browser SSE stream hangs until someone answers in the terminal; there is no web-based approval UI.
- Safe modification: Add a web approval channel or auto-deny in web mode unless a `server`-mode config explicitly permits.

**[Repair/safety-loop rollback is effectively Linux-only]:** 
- Files: `agent-rs/src/agent_core/repair/snapshots.rs:42-53` (Windows `vssadmin`, C: only, admin required), `snapshots.rs:90-96` (Windows restore stub), `snapshots.rs:29` (Linux sources hardcoded to `/etc`), `agent-rs/src/agent_core/repair/workflow.rs` (test cfg-gated to Linux)
- Why fragile: On Windows, `restore_snapshot` always fails, so a failed repair reports "Repair failed AND rollback failed" with no recovery; on Linux, the snapshot only captures `/etc`, not the workspace a repair tool modifies, so rollback cannot restore repaired files.
- Test coverage: Snapshot tests are `#[cfg(target_os = "linux")]` only; Windows path has no coverage.
- Safe modification: Fail repair tools early on unsupported paths, or implement VSS restore / workspace-scoped snapshots.

**[Rust↔Python runtime coupling]:** 
- Files: `agent-rs/src/config.rs:64-131` (executes `python -c`), `agent-rs/src/main.rs:467` (spawns `python scripts/start_server.py`)
- Why fragile: The Rust agent cannot start without a `python` executable on PATH and a functioning `scripts/config.py`; version/venv mismatches produce opaque failures at the wrong layer.
- Test coverage: No test covers the bridge (all config tests are pure Rust).
- Safe modification: Replace with a generated JSON config file loaded directly by Rust.

**[`run_llm_loop_tui` signature churn]:** 
- Files: `agent-rs/src/main.rs:1610-1628` (17 parameters, one unused)
- Why fragile: Every new cross-cutting dependency (audit, registry, runtime, token counter) is threaded through the call site at `main.rs:812-830` and `main.rs:873-890` as another argument; the unused `_diagnostic_engine` is a symptom of param sprawl.
- Safe modification: Bundle dependencies into a `LoopContext` struct.

## Scaling Limits

**[Audit database grows without bound]:** 
- Current capacity: Every tool invocation appends 2 events (`policy` + `execution`) to `logs/audit.db` (`agent-rs/src/audit.rs:82-136`); no retention, pruning, or WAL checkpointing exists.
- Limit: Long agentic sessions generate thousands of rows; `--audit-query` loads the full table into memory (no LIMIT), and hash-chain verification scans every row.
- Scaling path: Add row-count/age-based pruning and a `LIMIT` on `query_events`.

**[Long-session context (compaction ceiling)]:** 
- Current capacity: 20 action rounds per user turn (`main.rs:1194`, `main.rs:1636`) and 70% context compaction are the only guards.
- Limit: Each agentic turn can still produce ~20 tool round-trips; multi-hour sessions rely on repeated summarization, and each summary loses fidelity.
- Scaling path: Persist summarized working memory to the SQLite memory engine (`agent-rs/src/context/memory.rs`) and restore via `resume_session` instead of in-message summaries.

## Dependencies at Risk

**[`tiktoken-rs` cl100k fallback for token counting]:** 
- Risk: `agent-rs/src/tokens.rs:8-14` uses `cl100k_base` as a fallback tokenizer for **all** models — a heuristic, not the model's actual tokenizer. Mitigation exists: `TokenCounter` queries llama-server's `/tokenize` endpoint first (`tokens.rs:140-143`) and only falls back to cl100k when the server is unreachable.
- Impact: When the server is down, compaction thresholds (`context_size * 0.70`) and `chat_max_tokens` are approximate for non-GPT models.
- Migration plan: Keep `/tokenize` as the only path; drop the cl100k fallback or select per-model tokenizers.

**[`htmd` HTML→Markdown converter (0.1) + `scraper`]:** 
- Risk: `htmd` is a young crate (`agent-rs/Cargo.toml:55`) with a `.unwrap()` on its own internal regex (`sanitize.rs:18`); failures fall back to `extract_text_nodes` (`sanitize.rs:149-155`), but edge-case HTML can produce noisy content injected into the prompt.
- Impact: Web-research quality degrades on unusual HTML; no hard failure (fallback exists).

**[Niche platform crates]:** 
- Risk: `evtx` 0.8.1 (Windows event log parsing), `windows-service` 0.8.0, `service-manager` 0.11 (`agent-rs/Cargo.toml:39, 61-62`) are low-activity crates; the Windows code paths that use them have no CI coverage.
- Impact: Windows-only regressions ship undetected (see Test Coverage Gaps).

## Missing Critical Features

**[No web API authentication or approval channel]:** 
- Problem: The web interface (the recommended default in `start.py`) exposes full agent tool execution with no auth and no web-native approval UI. See Security Considerations.
- Blocks: Safe multi-user or untrusted-network use of the web UI.

**[Windows rollback for the safety loop]:** 
- Problem: `restore_snapshot` on Windows is a stub (`agent-rs/src/agent_core/repair/snapshots.rs:90-96`); repair workflows cannot roll back on the primary supported OS.
- Blocks: `service_repair`/`package_repair`/`permission_repair` reliability on Windows.

**[No CI coverage for Windows/macOS or the Python↔Rust bridge]:** 
- Problem: `.github/workflows/ci.yml` runs `cargo test` + `pytest` on `ubuntu-latest` only. The project's orchestration (start.py, setup.py) is Windows-first, and multiple code paths are `cfg(target_os = "windows")` — none are exercised in CI.
- Blocks: Confidence in the primary target platform; platform-specific regressions (watchdog `kill`, VSS, `taskkill`) ship untested.

**[web-ui has zero tests]:** 
- Problem: No test files exist under `web-ui/` (no unit, no component, no e2e); the recommended default UI is entirely untested.
- Blocks: UI regressions in the chat/SSE flow ship undetected.

## Test Coverage Gaps

**[`server.rs` has no tests]:** 
- What's not tested: `/chat` SSE flow, tool dispatch, CORS/auth behavior, error paths.
- Files: `agent-rs/src/server.rs`
- Risk: Web mode regressions (the recommended default UI) go unnoticed.
- Priority: High

**[Context compaction untested]:** 
- What's not tested: `compact_conversation_if_needed` (`agent-rs/src/context/compaction.rs`, 65 lines) has no `#[cfg(test)]` module; the empty-`choices` guard added in the extraction fix is unverified; threshold/mid-point math is unverified.
- Files: `agent-rs/src/context/compaction.rs`
- Risk: Mid-session crashes or data loss on long conversations.
- Priority: High

**[`start.py` launcher entirely untested]:** 
- What's not tested: Port resolution, orphan cleanup, model selection, teardown paths; the `HELIX_SERVER_PORT` ValueError and PID-reuse kill bug shipped.
- Files: `start.py`, `tests/`
- Risk: First-run UX failures; unrelated process termination.
- Priority: Medium

**[Platform-specific Rust code untested in CI]:** 
- What's not tested: All `#[cfg(target_os = "windows")]` / `#[cfg(target_os = "linux")]` branches (snapshots, watchdog terminate, diagnostics providers, repair tools).
- Files: `agent-rs/src/watchdog.rs`, `agent-rs/src/agent_core/repair/snapshots.rs`, `agent-rs/src/agent_core/diagnostics/{logs,system}.rs`
- Risk: Broken recovery and repair on Windows/macOS ships undetected.
- Priority: Medium

**[Eval harness requires a live model server (and points at a wrong binary)]:** 
- What's not tested: `tests/eval.py`, `tests/test_accuracy.py`, and `tests/dataset.json` all require a running model at `127.0.0.1:8080`; additionally `tests/eval.py:39-49` resolves `agent-rs/target/debug/agent-rs(.exe)` while the built binary is `helix-agent(.exe)`, so the harness fails to find the agent even when the server is up.
- Files: `tests/eval.py`, `tests/test_accuracy.py`
- Risk: Agentic capability regression is only caught by manual runs, and currently not even then without `AGENT_BIN` set.
- Priority: Medium

**[Capability probe endpoint behavior untested]:** 
- What's not tested: `probe_backend_capabilities` (`agent-rs/src/config.rs:168-235`) has no mocked-endpoint test (mockito is a dev-dependency); the earlier double-`/v1` bug shipped for this reason. The existing tests (`config.rs:241-277`) only cover defaults and tier mapping.
- Files: `agent-rs/src/config.rs`
- Risk: Silent misconfiguration on endpoint/URL changes.
- Priority: Medium

---

*Concerns audit: 2026-08-19*