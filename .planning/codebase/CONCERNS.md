# Codebase Concerns

**Analysis Date:** 2026-08-18

## Tech Debt

**[Monolith files — orchestration, TUI, setup]:**
- Issue: The agent entry point, terminal REPL, TUI orchestration glue, and tool loop all live in a few oversized files with mixed responsibilities:
  - `agent-rs/src/main.rs` — 2210 lines (CLI parsing, retry logic, watchdog boot, terminal REPL, streaming parser, tool dispatch, TUI event loop)
  - `agent-rs/src/tui.rs` — 2077 lines with `#![allow(dead_code)]` at module top
  - `agent-rs/src/tools.rs` — 937 lines of tool registrations + execution
  - `setup.py` — 1355 lines (dependency install, Rust toolchain, llama.cpp build, CUDA detection, token-speed benchmarking, config generation)
  - `scripts/system_check.py` — 853 lines (hardware detection, tier mapping, config writing)
- Impact: Any change to the REPL/streaming/tool loop risks touching unrelated logic; review difficulty scales with file size; the `#![allow(dead_code)]` in `tui.rs` hides genuinely unused code paths.
- Fix approach: Split `main.rs`'s terminal loop into a `terminal.rs` module (mirroring `run_llm_loop_tui`); extract compaction (see below) into a shared `context::compaction` module; split `setup.py` by concern (deps/build/config).

**[Triplicated context-compaction logic]:**
- Issue: The identical ~60-line context-compaction block (70% threshold check, mid-point slice, "SYSTEM DIRECTIVE: Summarize..." prompt, response re-injection) is copy-pasted three times:
  - `agent-rs/src/main.rs` lines 1233-1273 (terminal REPL)
  - `agent-rs/src/main.rs` lines 1711-1750 (`run_llm_loop_tui`)
  - `agent-rs/src/server.rs` lines 190-233 (`chat_handler`)
- Impact: Three places to fix when compaction misbehaves; each copy already differs slightly (e.g. `max_tokens` handling); the same panic risk exists in all three (see Known Bugs).
- Fix approach: Extract into one shared helper (e.g. `context::compact(messages, client, url, model) -> Vec<ChatMessage>`) and unit-test it once.

**[Near-duplicate retry functions]:**
- Issue: `send_with_retry` (`agent-rs/src/main.rs:338`) and `send_with_forced_retry` (`agent-rs/src/main.rs:521`) are identical except for the retryable check.
- Impact: Behavior drift risk; the retry policy (env `HELIX_HTTP_RETRY_DELAY_MS`) is parsed twice.
- Fix approach: Collapse into one function with a `retry_filter: fn(&Error) -> bool` argument.

**[Duplicated security policy across Python and Rust]:**
- Issue: Destructive-command blacklists are maintained twice: `BLOCKLIST`/`is_blocked_command`/`DANGEROUS_COMMANDS` in `scripts/config.py` (lines 147-188, 439) vs `BLOCKED_COMMAND_PATTERNS`/`DANGEROUS_COMMANDS`/`blocked_command_reason` in `agent-rs/src/security/policy.rs` (lines 137-155, 197-234). `setup.py:1101` writes a third copy into generated config.
- Impact: A block added to one side silently doesn't apply to the other; the recent fix commit "security policy drift" shows this has already caused a real incident.
- Fix approach: Single source of truth (e.g. a shared JSON/policy file consumed by both), or documented ownership with a drift test.

**[Config-as-code bridge]:**
- Issue: `AppConfig::load_from_python()` in `agent-rs/src/config.rs:43` embeds a Python script as a raw string and shells out to `python -c` at every agent startup; `scripts/config.py` is a generated, user-editable file whose code executes with full user privileges.
- Impact: Requires `python` on PATH at runtime (fails with confusing error if absent); a tampered/generated config executes arbitrary code at startup; no JSON schema contract between the Python side and the Rust `AppConfig` struct (silent defaults on mismatch).
- Fix approach: Generate a `runtime_config.json` from Python at launch instead of executing Python from Rust, or vendor a `config.json` loader.

**[Hardcoded constants and scratch code]:**
- Issue: `agent-rs/src/main.rs:1011` hardcodes phase number `1` ("hardcoded phase number for MVP") in the `/gsd` orchestration path; the TUI `run_llm_loop_tui` takes 15 parameters with an unused `_diagnostic_engine`; `agent-rs/src/tui.rs` carries `#![allow(dead_code)]`.
- Impact: GSD slash-commands always advance phase 1 regardless of real state; dead parameters invite misuse.
- Fix approach: Wire the real phase number or remove the flag; drop unused params.

**[Stale/incorrect comments]:**
- Issue: `start.py:378` claims "Using shell=True for npm command wrapper" but the code passes a list with no `shell=True`.
- Impact: Misleads future maintainers about why the line exists.
- Fix approach: Delete or correct the comment.

## Known Bugs

**[Backend capability probe always fails (double `/v1`)]:**
- Symptoms: Startup always logs `model=` (empty), `function_calling=false` even for Gemma/functionary models; `/props` check never fires.
- Files: `agent-rs/src/config.rs:147-205`
- Trigger: `BASE_URL` is `http://127.0.0.1:8080/v1` (`scripts/config.py:410`), so `format!("{}/v1/models", base)` produces `/v1/v1/models` and `format!("{}/props", base)` produces `/v1/props`. llama-server serves `/v1/models` (already includes `/v1`) and root-level `/props` — both probes 404 silently.
- Workaround: None needed at runtime (tool grammar is driven by `server_flavor`, not this probe), but `app_config.backend_capabilities` is dead data consumed only by the startup log at `agent-rs/src/main.rs:583-589`.
- Fix: Use `{base}/models` for the model list and a root-relative `{scheme}://{host}/props` (or parse `/props` off the base host).

**[Compaction can index an empty `choices` array → panic]:**
- Symptoms: Agent crashes mid-session (terminal mode) or a spawned SSE task dies (web mode) when the model server returns a response with no `choices` during compaction.
- Files: `agent-rs/src/main.rs:1259` and `main.rs:1737` (`&parsed.choices[0].message.content`), `agent-rs/src/server.rs:220`
- Trigger: `messages.len() > 5` and tokens > 70% of context (compaction path); the summary request returns `{"choices": []}` (e.g. a streaming/protocol mismatch on llama-server).
- Workaround: Avoid very long sessions; restart the agent.
- Fix: Guard `!parsed.choices.is_empty()` before indexing in all three copies.

**[`resume_session` panics on schema drift]:**
- Symptoms: Agent hard-panics in `MemoryEngine::resume_session` when the `edit_ledger` table is missing/corrupt.
- Files: `agent-rs/src/context/memory.rs:266` — `stmt.prepare(...).unwrap_or_else(|_| panic!("prepare failed"))`
- Trigger: Corrupt/older `memory.db`, or migration gap between agent versions.
- Workaround: Delete `~/.helix/memory.db`.
- Fix: Return `String` result with an error message like every other method in the file.

**[Audit hash chain can fork under concurrent appends]:**
- Symptoms: `--audit-query` reports "Tamper-evidence chain status: INVALID" even though nothing was tampered.
- Files: `agent-rs/src/audit.rs:66-132` — `get_last_hash()` takes the mutex, releases it, then `append_event` re-takes it for the INSERT.
- Trigger: Two tool executions appending audit events concurrently (web mode with multiple SSE `/chat` sessions, or parallel tool loops) both read the same `prev_hash` and insert a fork.
- Workaround: None; chain validation becomes unreliable in web mode.
- Fix: Do the SELECT and INSERT under a single lock acquisition.

**[`HELIX_SERVER_PORT` non-numeric crashes the launcher]:**
- Symptoms: `ValueError` traceback at startup.
- Files: `start.py:158` — `int(os.environ.get("HELIX_SERVER_PORT", str(config.SERVER_PORT)))`
- Trigger: `HELIX_SERVER_PORT=abc python start.py`.
- Fix: Parse defensively and fall back to `config.SERVER_PORT` (same pattern used in `scripts/config.py:402-409`).

**[Orphaned-server cleanup can kill an unrelated process]:**
- Symptoms: `logs/server.pid` holds a stale PID that the OS has reused by another process; `clean_orphaned_servers()` in `start.py:236-252` runs `taskkill /F /PID` / `os.kill(pid, 9)` on it without ownership verification.
- Files: `start.py:236-252`
- Impact: Data loss or corruption of an unrelated application on startup.
- Mitigation note: The Rust watchdog (`agent-rs/src/watchdog.rs:204-229`) correctly verifies `started_by` + PID match before killing — the Python path bypasses this safety contract.
- Fix: Port the ownership check (JSON ownership file with `started_by`) into `clean_orphaned_servers`.

**[Watchdog `terminate` is Unix-only]:**
- Symptoms: `kill -TERM` command fails on Windows (no `kill` binary), so server termination via the watchdog errors.
- Files: `agent-rs/src/watchdog.rs:177-191`
- Trigger: Recovery path on Windows after model server failure.
- Fix: `cfg(target_os = "windows")` branch using `taskkill` or `TerminateProcess`.

**[Broken `llama.cpp` gitlink in the repo]:**
- Symptoms: `git ls-files -s llama.cpp` reports mode `160000` (gitlink/submodule) but there is **no `.gitmodules`** file; `git submodule status` fails with "no submodule mapping found"; the directory is empty on checkout.
- Files: repo root `llama.cpp` entry; consumers: `scripts/start_server.py:104` (looks for `llama.cpp/build/bin/llama-server`), `setup.py:497-503` (deletes and clones on demand).
- Impact: Fresh clones get an empty `llama.cpp/` directory; server boot fails until `python setup.py` re-clones the source (~GB-level build). CI (`cargo test`/`pytest`) passes only because neither needs llama.cpp.
- Fix: `git rm --cached llama.cpp`, commit the gitlink removal (and decide: real submodule with `.gitmodules`, or drop the path entirely since `setup.py` clones it).

## Security Considerations

**[Web API: permissive CORS + no authentication + tool execution]:**
- Risk: `agent-rs/src/server.rs:96` uses `CorsLayer::permissive()` on an Axum server whose `/chat` endpoint executes terminal commands, writes files, and runs `run_terminal_command` with high risk tolerance. Bound to `127.0.0.1` only (server.rs:110), but any website open in the user's browser can POST to `http://127.0.0.1:3000/chat` (CSRF / DNS-rebinding); permissive CORS lets the browser read the SSE responses too. No API key/token is checked anywhere.
- Files: `agent-rs/src/server.rs:63-120, 153-448`
- Current mitigation: Bind to loopback; policy engine still applies (workspace tier, blocklists); SSRF guard on web-research fetch.
- Recommendations: Replace with `CorsLayer::allow_origin("http://localhost:5173")` or same-origin; add a per-launch bearer token passed to the web UI; add per-IP rate limiting on `/chat` (the `governor` crate is already a dependency but is only used in `worker.rs`).

**[Silent sandbox fallback to host execution]:**
- Risk: `try_sandboxed_command` in `agent-rs/src/agent_core/tool_runtime.rs:294-308` returns `None` (→ host execution via `sh -c`/`cmd /C`) when Docker is unavailable, even though `sandbox_interpreters=true` is the configured security posture. Users who believe interpreter commands run inside a container get them executed directly on the host.
- Files: `agent-rs/src/agent_core/tool_runtime.rs:240-242, 294-308`
- Current mitigation: Policy engine still gates the command string (allowlist + metacharacter block) before the fallback path.
- Recommendations: Log a prominent warning on fallback, or fail closed with an explicit config opt-out.

**[Shell tool lacks its own policy enforcement (defense-in-depth gap)]:**
- Risk: `execute_run_terminal_command` (`agent-rs/src/tools.rs:491-569`) invokes `cmd /C` / `sh -c` with full shell semantics and only checks `blocked_command_reason` — metacharacter and allowlist enforcement exists solely in the `ToolRuntime` wrapper (`execute_sync` → `evaluate_tool_call`). Any future code path calling the registry tool directly bypasses all policy.
- Files: `agent-rs/src/tools.rs:180-191, 491-535`; `agent-rs/src/security/policy.rs:244-327`
- Recommendations: Make `RunTerminalCommandTool::execute` validate via `PolicyEngine` before spawning the shell.

**[Destructive `git` commands escape risk classification]:**
- Risk: `is_medium_risk_command` (`agent-rs/src/security/policy.rs:502-536`) flags only `git commit|push|reset|rebase`. `git clean -fdx` (deletes all untracked files) and `git checkout -- .` (discards all local edits) run without approval under the default `workspace_write` tier.
- Files: `agent-rs/src/security/policy.rs:514-519`
- Recommendations: Add `clean`, `checkout`, `restore`, `stash drop`, `branch -D` to the medium-risk set.

**[Untrusted-URL attribute injection in web-research wrapper]:**
- Risk: `wrap_untrusted` in `agent-rs/src/agent_core/web_research/sanitize.rs:167-169` interpolates the raw URL into the `source="..."` XML attribute without escaping quotes — a URL containing `"` can break out of the attribute.
- Files: `agent-rs/src/agent_core/web_research/sanitize.rs:167-169`
- Recommendations: Escape quotes/`<`/`>` or use XML escaping when embedding the source URL.

**[Python: broad exception swallowing and `os.system`]:**
- Risk: Bare `except Exception: pass` is pervasive across `start.py`, `setup.py`, `scripts/*.py` (e.g. `start.py:69,251,283,300,322`; `setup.py` has 17 sites), hiding real failures (notably the PID write and orphan cleanup failures). `os.system('cls'...)` at `start.py:354` is a shell invocation.
- Files: `start.py`, `setup.py`, `scripts/system_check.py`, `scripts/start_server.py`
- Recommendations: Log at debug level instead of swallowing; replace `os.system` with `subprocess.run([...])`.

## Performance Bottlenecks

**[`cargo run` (debug build) launches the agent]:**
- Problem: `start.py:376-383` runs `cargo run --quiet` — a debug build of a 100KB+ `main.rs` with heavy deps (ratatui, axum, tree-sitter). Cold start includes a full cargo recompile check each launch; debug builds are 10-50x slower than release for the token loop.
- Files: `start.py:376-383`
- Improvement path: Build `--release` once in `setup.py` and invoke the binary directly.

**[Synchronous context indexing at startup]:**
- Problem: `ctx_engine.initialize()` (`agent-rs/src/main.rs:640-646`) scans and symbol-indexes the whole workspace synchronously before the UI starts; on large repos this adds seconds-to-minutes of blocking startup.
- Files: `agent-rs/src/main.rs:636-646`; `agent-rs/src/context/indexer.rs`
- Improvement path: Stream the index build behind the UI with a progress event, or cap initial scan to top-N files.

**[Compaction rewinds context with a full-history summary request]:**
- Problem: At 70% context usage the agent blocks the conversation for a full non-streamed summary round-trip (`main.rs:1250-1272`, `server.rs:211-232`), then re-injects the tail. During that window no user input is processed and the request can double latency on slow local models.
- Files: `agent-rs/src/main.rs:1233-1273`; `agent-rs/src/server.rs:190-233`
- Improvement path: Run compaction asynchronously into a stashed summary, or pre-compact incrementally.

**[Config import spawns `nvidia-smi` every launch]:**
- Problem: `detect_gpu_vram_gb()` (`scripts/config.py:40-63`) runs an `nvidia-smi` subprocess at import time, and `config.py` is imported by `start.py`, `start_server.py`, `setup.py`, `system_check.py`, **and** the Rust `load_from_python` bridge — 2-4 subprocess spawns per launch.
- Files: `scripts/config.py:40-63`
- Improvement path: Cache to a small JSON file with an mtime check.

## Fragile Areas

**[Web-mode approvals block on the terminal]:**
- Files: `agent-rs/src/main.rs:622-626` (requester always installed unless `exec_mode == "server"`), `agent-rs/src/agent_core/tool_runtime.rs:190-213` (`handle.block_on` on the requester)
- Why fragile: In `HELIX_UI_MODE=web`, high-risk tools (`run_terminal_command`) require approval from `InquirePermissionRequester`, a terminal-only prompt. The browser SSE stream hangs until someone answers in the terminal; there is no web-based approval UI.
- Safe modification: Add a web approval channel or auto-deny in web mode unless a `server`-mode config explicitly permits.

**[Repair/safety-loop rollback is effectively Linux-only]:**
- Files: `agent-rs/src/agent_core/repair/snapshots.rs:90-96` (Windows `restore_snapshot` returns `PlatformNotSupported("VSS restore not yet implemented in MVP")`); `agent-rs/src/agent_core/repair/workflow.rs:52` (test cfg-gated to Linux)
- Why fragile: On Windows, `create_snapshot` needs admin (`vssadmin create shadow /for=C:` — only the C: drive) and rollback always fails, so a failed repair reports "Repair failed AND rollback failed" with no recovery.
- Test coverage: Snapshot tests are `#[cfg(target_os = "linux")]` only; Windows path has no coverage.
- Safe modification: Fail repair tools early on Windows with a clear message, or implement VSS restore (or file-level shadow copy via `WinAPI`).

**[Generated config dual-path fragility]:**
- Files: `setup.py:1025-1108` (`generate_config`), consumed by `start.py`, `scripts/start_server.py`, `agent-rs/src/config.rs:43-136`
- Why fragile: Two code paths — regex in-place edits when `scan_models_directory` exists in the file, full rewrite otherwise. A user-edited line that fails to match `^VAR\s*=.*$` (e.g. leading whitespace, comments) silently appends a duplicate variable; last-definition-wins in Python, which can surprise. The recent fix commit "resolve setup config overwrite" confirms this has already bitten once.
- Safe modification: Move runtime-tunable values into a separate `runtime_settings.json` merged at load, leaving `config.py` read-only.

**[`gsd-sdk` external binary dependency]:**
- Files: `agent-rs/src/main.rs:982-1122` (multiple `Command::new("gsd-sdk")` calls for `/gsd*` slash commands)
- Why fragile: If `gsd-sdk` is not installed, every `/gsd*` command silently returns an error message; behavior differs per machine. No graceful fallback or install hint beyond the error text.

**[Rust↔Python runtime coupling]:**
- Files: `agent-rs/src/config.rs:43-136` (executes `python -c`), `agent-rs/src/main.rs:467` (spawns `python scripts/start_server.py`)
- Why fragile: The Rust agent cannot start without a `python` executable on PATH and a functioning `scripts/config.py`; version/venv mismatches produce opaque failures at the wrong layer.
- Test coverage: No test covers the bridge (all config tests are pure Rust).

## Scaling Limits

**[Audit database grows without bound]:**
- Current capacity: Every tool invocation appends 2 events (`policy` + `execution`) to `logs/audit.db` (`agent-rs/src/audit.rs:78-132`); no retention, pruning, or WAL checkpointing exists.
- Limit: Long agentic sessions generate thousands of rows; `--audit-query` loads the full table into memory (`query_events` has no LIMIT), and hash-chain verification scans every row.
- Scaling path: Add row-count/age-based pruning and a `LIMIT` on `query_events`.

**[Long-session context (compaction ceiling)]:**
- Current capacity: 20 action rounds per user turn (`main.rs:1221`, `server.rs:174`) and 70% context compaction are the only guards.
- Limit: Each agentic turn can still produce ~20 tool round-trips; multi-hour sessions rely on repeated summarization, and each summary loses fidelity.
- Scaling path: Persist summarized working memory to the SQLite memory engine (`context/memory.rs`) and restore via `resume_session` instead of in-message summaries.

## Dependencies at Risk

**[`tiktoken-rs` for token counting]:**
- Risk: `agent-rs/src/tokens.rs` uses `tiktoken-rs`'s `cl100k_base` tokenizer for **all** models — it is a heuristic, not the model's actual tokenizer (llama.cpp uses its own BPE/`--jinja` template). Counts drift from the real context window, which can either over-compact (wasted summarization) or under-count (context overflow).
- Impact: Compaction thresholds (`context_size * 0.70`) and `chat_max_tokens` are approximate for non-GPT models.
- Migration plan: Use llama-server's `/tokenize` endpoint for exact counts, or per-model tokenizer selection.

**[`htmd` HTML→Markdown converter (0.1) + `scraper`]:**
- Risk: `htmd` is a young crate (`agent-rs/Cargo.toml:55`) with a `.unwrap()` on its own internal regex (`sanitize.rs:18`); failures fall back to `extract_text_nodes`, but edge-case HTML can produce noisy content injected into the prompt.
- Impact: Web-research quality degrades on unusual HTML; no hard failure (fallback exists).

## Missing Critical Features

**[No web API authentication or approval channel]:**
- Problem: The web interface (the *recommended* default in `start.py:113-123`) exposes full agent tool execution with no auth and no web-native approval UI. See Security Considerations.
- Blocks: Safe multi-user or untrusted-network use of the web UI.

**[Windows rollback for the safety loop]:**
- Problem: `restore_snapshot` on Windows is a stub (`snapshots.rs:90-96`); repair workflows cannot roll back on the primary supported OS.
- Blocks: `service_repair`/`package_repair`/`permission_repair` reliability on Windows.

**[No CI coverage for Windows/macOS or the Python↔Rust bridge]:**
- Problem: `.github/workflows/ci.yml` runs `cargo test` + `pytest` on `ubuntu-latest` only. The project's orchestration (start.py, setup.py) is Windows-first, and multiple code paths are `cfg(target_os = "windows")` — none are exercised in CI.
- Blocks: Confidence in the primary target platform; platform-specific regressions (watchdog `kill`, VSS, `taskkill`) ship untested.

## Test Coverage Gaps

**[Capability probe untested (and buggy)]:**
- What's not tested: `probe_backend_capabilities` (`agent-rs/src/config.rs:147-205`) has no test; the double-`/v1` bug shipped.
- Files: `agent-rs/src/config.rs`
- Risk: Silent misconfiguration; would have been caught by a mocked-endpoint test (mockito is already a dev-dependency).
- Priority: High

**[Context compaction untested]:**
- What's not tested: None of the three compaction copies has a test; the empty-`choices` panic risk is unguarded.
- Files: `agent-rs/src/main.rs`, `agent-rs/src/server.rs`
- Risk: Mid-session crashes on long conversations.
- Priority: High

**[Server (`server.rs`) has no tests]:**
- What's not tested: `/chat` SSE flow, compaction, tool dispatch, CORS/auth behavior.
- Files: `agent-rs/src/server.rs`
- Risk: Web mode regressions (the recommended default UI) go unnoticed.
- Priority: Medium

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

**[Eval harness requires a live model server]:**
- What's not tested: `tests/eval.py`, `tests/test_accuracy.py`, and `tests/dataset.json` all require a running model at `127.0.0.1:8080` — they never execute in CI and are effectively manual/integration tools.
- Files: `tests/eval.py`, `tests/test_accuracy.py`
- Risk: Agentic capability regression is only caught by manual runs.
- Priority: Medium

---

*Concerns audit: 2026-08-18*
