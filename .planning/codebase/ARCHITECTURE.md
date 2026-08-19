<!-- refreshed: 2026-08-19 -->
# Architecture

**Analysis Date:** 2026-08-19

## System Overview

Helix CLI is a local-first AI assistant built as a **Py + Rust hybrid agent stack** (this phrase is printed by both `start.py` and `agent-rs/src/main.rs`). A thin Python bootstrap layer launches a local LLM inference server (vendored `llama.cpp` `llama-server`, KoboldCPP fallback) exposing an OpenAI-compatible HTTP API; a Rust orchestrator (`agent-rs`, binary `helix-agent`) drives the agent loop — streaming LLM completions, executing tools under a security policy, and managing context — surfaced through three interchangeable UIs (terminal REPL, ratatui TUI, or React web UI). The web UI is served by an embedded axum API in the Rust binary; the React app is a separate Vite dev server.

```text
┌─────────────────────────────────────────────────────────────────────┐
│                      UI LAYER (3 interchangeable frontends)          │
│  Terminal REPL      │  Ratatui TUI           │  React Web (Vite)     │
│  `agent-rs/src/     │  `agent-rs/src/tui/`   │  `web-ui/src/App.tsx` │
│   main.rs` (rustyline)│  (`HELIX_UI_MODE=tui`)│  (`HELIX_UI_MODE=web`)│
└──────────┬──────────────────────┬──────────────────────┬─────────────┘
           │                      │                      │ SSE /chat (axum)
           ▼                      ▼                      ▼
┌─────────────────────────────────────────────────────────────────────┐
│              ORCHESTRATION LAYER — Rust agent (agent-rs)             │
│  `src/main.rs` LLM loop  · `src/config.rs` AppConfig (Python bridge) │
│  `src/agent_core/routing/` classifier · `src/watchdog.rs`            │
│  `src/context/` ContextEngine (SQLite) · `src/tokens.rs`             │
│  `src/server.rs` axum API · `src/tui.rs` event loop                  │
└──────────┬──────────────────────────────────────────────────────────┘
           │ POST /v1/chat/completions (streaming, OpenAI-compatible)
           ▼
┌─────────────────────────────────────────────────────────────────────┐
│              MODEL SERVER LAYER (local inference)                    │
│  `scripts/start_server.py` → llama.cpp `llama-server` (primary)      │
│  KoboldCPP binary (fallback) — endpoint http://127.0.0.1:8080/v1     │
└─────────────────────────────────────────────────────────────────────┘
           ▲
           │ spawn + readiness probe (start.py / Watchdog)
┌─────────────────────────────────────────────────────────────────────┐
│              BOOTSTRAP LAYER — Python                               │
│  `start.py` launcher · `setup.py` installer · `scripts/config.py`   │
│  hardware detection · model discovery · onboarding profile          │
└─────────────────────────────────────────────────────────────────────┘
```

Tools are executed by the Rust orchestrator directly (not by the model server): the orchestrator sends a tool-call request to the LLM, parses streaming tool calls, then invokes them locally via `ToolRuntime` under a permission/audit policy.

## Component Responsibilities

| Component | Responsibility | File |
|-----------|----------------|------|
| Launcher | One-command boot: model discovery, server spawn, readiness wait, handoff to agent | `start.py` |
| Setup installer | Hardware detection, dependency install, llama.cpp build, config generation | `setup.py` |
| Python config | Runtime constants: model catalog, VRAM detection, GPU layers, ports, prompts, dangerous-command blocklist | `scripts/config.py` |
| Server launcher | Starts `llama-server`/KoboldCPP with model profile flags; OOM fallback logic | `scripts/start_server.py` |
| Orchestrator | Agent main loop: config bridge, capabilities probe, mode dispatch, LLM loop, tool dispatch, critic injections | `agent-rs/src/main.rs` |
| Config bridge | `AppConfig` — shells out to Python `config.py`, parses JSON, sets `PermissionTier` | `agent-rs/src/config.rs` |
| Tool registry | `Tool` trait + `ToolRegistry` (13 built-in tools), persona-filtered payload builder | `agent-rs/src/tools.rs` |
| Tool runtime | Async tool execution: 30s timeout, `spawn_blocking`, permission requester, audit hook, lifecycle events | `agent-rs/src/agent_core/tool_runtime.rs` |
| Security policy | `evaluate_tool_call`, command blocklist, path validation, permission tiers, trust levels | `agent-rs/src/security/policy.rs` |
| Docker sandbox | Optional containerized interpreter sandbox | `agent-rs/src/security/sandbox.rs` |
| Audit store | SQLite, hash-chained tamper-evident event log | `agent-rs/src/audit.rs` |
| Context engine | Facade over indexer (tree-sitter → SQLite), retrieval, durable memory, repo skeleton, budget | `agent-rs/src/context/mod.rs` |
| Routing | Deterministic-first request classifier (regex) + hardware/model capability decisions | `agent-rs/src/agent_core/routing/` |
| Web API | axum server: `/chat` (SSE), `/health`, `/v1/status`, `/v1/tools`, `/v1/context` | `agent-rs/src/server.rs` |
| Web UI | React 19 chat frontend consuming Rust SSE stream | `web-ui/src/App.tsx` |
| Diagnostics | System stats, OS log collection (incl. Windows EVTX), hypothesis-based diagnostic engine | `agent-rs/src/agent_core/diagnostics/` |
| Repair | SafetyLoop + SnapshotManager (backups to `.helix/backups`), repair tools, confidence scoring | `agent-rs/src/agent_core/repair/` |
| Web research | SSRF-guarded fetch pipeline: freshness classifier, planner, worker pool, evidence store (SQLite), synthesizer | `agent-rs/src/agent_core/web_research/` |
| Watchdog | Server restart policy: 3 restarts max, 5 min cooldown, backoff, PID ownership | `agent-rs/src/watchdog.rs` |
| Token counter | tiktoken-rs counting + HTTP fallback tokenizer | `agent-rs/src/tokens.rs` |
| SSE parser | Incremental SSE `data:` event parser | `agent-rs/src/stream.rs` |

## Pattern Overview

**Overall:** Layered hexagonal-ish orchestration around a **central agent loop** (single loop driving LLM round-trips → tool execution → history mutation). The Rust orchestrator is the sole owner of agent state; the Python layer only bootstraps and configures; the model server is a stateless inference endpoint.

**Key Characteristics:**
- **One big binary, three UI frontends** — mode selected via `HELIX_UI_MODE` env var in `agent-rs/src/main.rs` (web → `server.rs`, tui → `tui.rs` + `run_llm_loop_tui`, terminal → inline REPL loop). All three share the same underlying LLM loop logic, duplicated per mode (`run_llm_loop_tui` in `main.rs` vs. inline loop in `main.rs` vs. `chat_handler` in `server.rs`).
- **Python↔Rust configuration bridge** — Rust never reads config directly; `AppConfig::load_from_python()` in `agent-rs/src/config.rs` executes `scripts/config.py` via `python -c` and parses the JSON dump. This makes `scripts/config.py` the single source of truth for runtime settings.
- **Deterministic-first routing** — before every LLM round-trip, `RoutingClassifier` (`agent-rs/src/agent_core/routing/classifier.rs`) regex-matches user input against known tool invocations; if matched, the tool executes directly without an LLM call. If the model is offline, `ToolOnlyFallback` keeps the CLI usable in tool-only mode.
- **Concurrent tool execution with ordered results** — tool calls from one LLM turn are executed via `futures_util::future::join_all` then sorted back by original index (TOOL-01, D-04 in `agent-rs/src/main.rs:1494-1552`).
- **Critic injection** — after tool execution, the loop injects synthetic "critic" user messages directing the model to retry failed commands or verify written files (`agent-rs/src/main.rs:1562-1590`).
- **Watchdog-driven server recovery** — on transient HTTP errors, `send_with_recovery` probes the model server and reboots it via `maybe_boot_model_server` with backoff (`agent-rs/src/main.rs:550-574`).
- **Context window management** — token counting + `compact_conversation_if_needed` before each request; session-start repo skeleton (5k token budget) injected into the system prompt (`agent-rs/src/main.rs:658-700`).

## Layers

**Python Bootstrap Layer:**
- Purpose: Hardware detection, model selection, server process spawn, config generation, onboarding
- Location: `start.py`, `setup.py`, `scripts/`
- Contains: `config.py` (constants/model catalog), `start_server.py` (inference server), `model_install.py`, `download_model.py`, `system_check.py`, `onboarding_profile.py`, `helix_branding.py`
- Depends on: `llama.cpp/build/bin/llama-server` binary, optional KoboldCPP binary, `models/*.gguf`
- Used by: Rust agent (via `AppConfig::load_from_python()` bridge and env vars `HELIX_*`)

**Model Server Layer:**
- Purpose: Serve OpenAI-compatible `/v1/chat/completions` and `/v1/models` endpoints with the local GGUF model
- Location: vendored `llama.cpp/` (gitignored), launched by `scripts/start_server.py`
- Contains: `llama-server` binary; KoboldCPP fallback binary (root, gitignored)
- Depends on: model files in `models/`
- Used by: Rust orchestrator (`reqwest` client), which probes flavor via `/models` body ("kobold" vs "llama" → `ServerFlavor`)

**Orchestration Layer (Rust):**
- Purpose: Agent state machine — LLM round-trips, tool dispatch, context, security, audit, UIs
- Location: `agent-rs/src/`
- Contains: `main.rs` (loop), `config.rs`, `tools.rs`, `agent_core/`, `context/`, `security/`, `tui/`, `server.rs`, `tokens.rs`, `stream.rs`, `audit.rs`, `watchdog.rs`, `runtime_profile.rs`, `session.rs`, `eval.rs`
- Depends on: model server HTTP API, Python `scripts/config.py`, filesystem (workspace), Docker (optional sandbox)
- Used by: users via terminal/TUI/Web; `web-ui` consumes its axum SSE endpoint

**Web UI Layer:**
- Purpose: Browser chat interface
- Location: `web-ui/` (React 19 + Vite + Tailwind)
- Contains: `src/App.tsx` (single-component chat), `src/main.tsx`
- Depends on: Rust axum API at `http://127.0.0.1:<HELIX_SERVER_PORT|3000>/chat` (SSE stream)
- Used by: browser users when `HELIX_UI_MODE=web`

## Data Flow

### Primary Request Path (terminal/TUI)

1. User submits input — REPL `readline` (`agent-rs/src/input.rs`) or TUI action channel (`agent-rs/src/tui.rs` `TuiAction::Submit`), handled in `agent-rs/src/main.rs`
2. **Routing check** — `RoutingClassifier::classify(input, hardware_caps, model_caps)`; if `Deterministic`, the tool executes synchronously via `registry.get(tool).execute(...)` and the loop continues (`agent-rs/src/main.rs:1158-1175`)
3. Message appended to `messages: Vec<ChatMessage>`; token count computed via `TokenCounter`; `compact_conversation_if_needed` may condense history (`agent-rs/src/main.rs:1203-1214`)
4. Request body built (model, messages, tools payload, optional GBNF grammar for KoboldCPP) and sent via `send_with_recovery` → `send_with_retry` to `POST {base_url}/chat/completions` with `stream: true` (`agent-rs/src/main.rs:1239`)
5. SSE stream parsed with `stream::SseParser`; visible content and incremental tool calls extracted from `choices[*].delta` (`agent-rs/src/main.rs:1264-1427`)
6. On stream error, non-stream fallback retry (`stream: false`) (`agent-rs/src/main.rs:1326-1376`)
7. Assistant message appended; tool calls executed concurrently via `ToolRuntime::execute` under `PolicyContext`, each wrapped in `spawn_blocking` with a 30s timeout (`agent-rs/src/agent_core/tool_runtime.rs:85-119`)
8. Critic messages injected for failed commands / successful writes; `role: "tool"` results appended (`agent-rs/src/main.rs:1556-1590`)
9. Loop repeats up to 20 rounds (safety exit), then returns control to the UI (`agent-rs/src/main.rs:1194`)

### Web Request Path

1. `App.tsx` POSTs `{ messages }` to `http://127.0.0.1:{port}/chat` (`web-ui/src/App.tsx:38`)
2. `chat_handler` in `agent-rs/src/server.rs:162` spawns a tokio task; routing classifier checked first, then the same LLM round-trip loop
3. Events (`text`, `tool_start`, `tool_result`, `system`, `error`) are pushed as SSE `Event::json_data(AgentEventPayload)` through an `mpsc` channel wrapped in `ReceiverStream` (`agent-rs/src/server.rs:165-166`)
4. React reads the SSE body, accumulates assistant content and tool event list, re-renders (`web-ui/src/App.tsx:46-87`)

### Model Server Boot Path

1. `start.py` scans `models/` for `.gguf`, resolves env overrides (`HELIX_MODEL_NAME`/`HELIX_MODEL_PATH`), asks for interface/mode, persists choices via `onboarding_profile` (`start.py:168-232`)
2. Kills orphaned server (PID from `logs/server.pid`), spawns `scripts/start_server.py` as a background subprocess with `HELIX_*` env vars (`start.py:236-284`)
3. `start_server.py` resolves the model profile from `config.py`, builds the `llama-server` command line (backend flags per cuda/vulkan/openvino/cpu), launches it (`scripts/start_server.py:97-186`); on OOM detected in stderr log, retries with fallback settings; then falls back to KoboldCPP (`scripts/start_server.py:278-301`)
4. `start.py` polls `GET /v1/models` until 200 or timeout (`start.py:288-303`), then hands off to `cargo run` in `agent-rs/` (plus `npm run dev` for web mode) (`start.py:364-383`)
5. Rust side re-probes `/models` to detect `ServerFlavor` and probes `/chat/completions` for readiness; if the server dies mid-session, `Watchdog` reboots it with backoff (`agent-rs/src/main.rs:439-519`)

### Secondary Flow: Context Engine Initialization

1. `ContextEngine::new(db_path, workspace_root)` opens SQLite at `.helix/helix_context.db` (`agent-rs/src/main.rs:645-649`)
2. `initialize()` runs incremental tree-sitter symbol indexing (`context/indexer.rs`), creates durable memory engine (`context/memory.rs`), returns `IndexStats`
3. `build_repo_skeleton(5_000)` extracts signatures into a budget-bounded skeleton appended to the system prompt (`agent-rs/src/main.rs:658-700`)
4. At startup, the indexer exports an architecture graph to `misc/architecture_YYYY-MM-DD.dot` (`agent-rs/src/main.rs:661-667`)
5. `/context skeleton` and `/research` slash commands query the engine at runtime (`agent-rs/src/main.rs:1034-1079`)

**State Management:**
- Conversation state: in-memory `Vec<ChatMessage>` per process; persisted via `session.rs` (save/latest JSON) and `context/memory.rs` (SQLite sessions + `resume_session`)
- Persistent index/memory/audit: SQLite databases — `.helix/helix_context.db` (context), `logs/audit.db` (audit), `.helix/backups/` (snapshots)
- Process state: `logs/server.pid` written by `start.py`, read/validated by `watchdog.rs`
- Config state: `scripts/config.py` regenerated by `setup.py`; user onboarding choices in profile (persisted by `onboarding_profile.py`)
- No global mutable state in Rust beyond `std::sync::atomic::AtomicUsize` counters (e.g., `TUI_HTTP_CONNECT_FAILS` in `main.rs:15`) and `OnceLock`-based lazy singletons in `tokens.rs`/`security/policy.rs`

## Key Abstractions

**`Tool` trait + `ToolRegistry`:**
- Purpose: Uniform contract for every capability the agent can invoke
- Examples: `agent-rs/src/tools.rs` (trait at line 94, registry at 109, 13 built-ins in `create_default_registry`), repair tools in `agent-rs/src/agent_core/repair/tools.rs`
- Pattern: Trait object registry (`HashMap<String, Box<dyn Tool>>`); JSON Schema per tool via `schemars`; `execute()` is synchronous (blocking) — async wrapping happens in `ToolRuntime`

**`ToolRuntime`:**
- Purpose: Async execution envelope adding timeout, permissions, audit, lifecycle events, and optional safety loop
- Examples: `agent-rs/src/agent_core/tool_runtime.rs`
- Pattern: `Arc<ToolRuntime>` shared across UI modes; `execute()` returns `(call_id, ToolResult, tool_name)`; permission requests go through `PermissionRequester` trait (`agent-rs/src/types.rs:48`), implemented by `InquirePermissionRequester` (`agent-rs/src/tui/approval.rs`)

**`PolicyContext` / `evaluate_tool_call`:**
- Purpose: Security decision boundary — permission tier + trust level + exec mode + workspace root + sandbox flag
- Examples: `agent-rs/src/security/policy.rs`
- Pattern: Pure function `evaluate_tool_call(command, context)` returns `PolicyDecision` (Allow/Block/Confirm/InterpreterSandbox); path security via `path-security` + `soft-canonicalize` crates

**`ContextEngine` (facade):**
- Purpose: All context ops behind one API — indexing, retrieval, memory, skeleton, budget
- Examples: `agent-rs/src/context/mod.rs` (facade at line 115)
- Pattern: Composition over sub-engines (`Indexer`, `RetrievalEngine`, `MemoryEngine`, `SkeletonBuilder`, `TokenCounter`); SQLite-backed; budget tiers `LocalLite` (8k) / `LocalStandard` (32k)

**`AppConfig` (config bridge):**
- Purpose: Typed runtime config loaded from Python
- Examples: `agent-rs/src/config.rs`
- Pattern: Shell-out + JSON parse; `PermissionTier::from_config_value` maps string tiers; `BackendCapabilities` populated by async probe against the model server

**`RoutingClassifier` / `RoutingDecision`:**
- Purpose: Deterministic-first dispatch to avoid needless LLM round-trips; offline fallback mode
- Examples: `agent-rs/src/agent_core/routing/classifier.rs`, `agent-rs/src/agent_core/routing/mod.rs:84`
- Pattern: Regex-based classification over prompt text + hardware/model capability structs; `HardwareCapabilities::from_runtime_profile` ties routing to the selected `RuntimeProfile`

**`AuditStore`:**
- Purpose: Tamper-evident audit trail of every tool call decision
- Examples: `agent-rs/src/audit.rs`
- Pattern: SQLite + SHA-256 hash chain (`verify_chain()`); queried via `--audit-query` CLI flag (`agent-rs/src/main.rs:730-752`)

**`Watchdog`:**
- Purpose: Model server lifecycle management (restart policy, backoff, PID ownership)
- Examples: `agent-rs/src/watchdog.rs`, used in `main.rs:606` and `maybe_boot_model_server` (`main.rs:439`)
- Pattern: State machine (`WatchdogState`), 3 restarts max / 5 min cooldown

**`SseParser`:**
- Purpose: Incremental parse of SSE `data:` events from the model server stream
- Examples: `agent-rs/src/stream.rs`
- Pattern: Push-bytes → `Vec<SseEvent>`; handles chunk boundaries

## Entry Points

**`python start.py` (root):**
- Location: `start.py`
- Triggers: User command
- Responsibilities: Model discovery/selection, port resolution, orphan cleanup, server spawn, readiness wait, agent handoff (`cargo run`), teardown

**`python setup.py` (root):**
- Location: `setup.py`
- Triggers: First-time setup
- Responsibilities: Hardware detection, dependency install, llama.cpp build, config generation, preflight checks

**`python scripts/start_server.py`:**
- Location: `scripts/start_server.py`
- Triggers: `start.py` (subprocess) or direct invocation
- Responsibilities: Model server bootstrap (llama-server primary, KoboldCPP fallback, OOM retry)

**`helix-agent` binary:**
- Location: `agent-rs/src/main.rs` (binary target in `agent-rs/Cargo.toml`)
- Triggers: `cargo run` from `agent-rs/` or `start.py`
- Responsibilities: Full agent runtime; `--audit-query` and `--prompt` (eval mode) CLI args

**`helix-agent` library API:**
- Location: `agent-rs/src/lib.rs`
- Triggers: `cargo test` (integration tests in `agent-rs/tests/`), external embedding
- Responsibilities: Re-exports all modules (`config`, `tools`, `security`, `context`, `agent_core`, `tui`, `server`, etc.)

**`npm run dev` (web-ui):**
- Location: `web-ui/src/main.tsx` (entry), `web-ui/vite.config.ts`
- Triggers: `start.py` in web mode; `--open` flag passed
- Responsibilities: Serve React app; talks to Rust axum API

**CI pipeline:**
- Location: `.github/workflows/ci.yml`
- Triggers: push/PR to `main`
- Responsibilities: `pytest tests/` + `cargo test --manifest-path agent-rs/Cargo.toml`

## Architectural Constraints

- **Single-threaded async runtime per process:** Rust agent runs on `#[tokio::main]`; blocking tool work is pushed to `tokio::task::spawn_blocking` (never block the async loop directly — enforced by `ToolRuntime`, `agent-rs/src/agent_core/tool_runtime.rs:87`)
- **Python is the config authority:** Rust must not invent its own config file — always route through `AppConfig::load_from_python()` (`agent-rs/src/config.rs:64`) and `HELIX_*` env vars
- **Local-only networking:** model server binds `127.0.0.1` (`scripts/config.py:399`); axum binds `127.0.0.1` (`agent-rs/src/server.rs:119`); web fetch pipeline enforces SSRF safety (`is_ssrf_safe` in `agent-rs/src/agent_core/web_research/sanitize.rs:63`)
- **20-round safety cap:** every LLM loop (terminal, TUI, web) hard-stops after 20 action rounds (`agent-rs/src/main.rs:1194`, `main.rs:1636`, `server.rs:206`)
- **Tool schemas are JSON Schema:** every tool declares `schema()` via `schemars`; KoboldCPP gets a compiled GBNF grammar (`tools::generate_tool_grammar`) instead of native function calling
- **Global state is minimal:** module-level `static AtomicUsize`/`OnceLock` only (`agent-rs/src/main.rs:15`, `tokens.rs`, `security/policy.rs`); everything else is `Arc<T>` shared explicitly
- **Cargo edition 2024:** `agent-rs/Cargo.toml` uses `edition = "2024"` — `let`-chains (`if let ... && let ...`) are used idiomatically throughout `main.rs`

## Anti-Patterns

### Triple-duplicated LLM loop

**What happens:** The full LLM round-trip loop (token count → compaction → request build → SSE parse → tool dispatch → critic injection) is implemented three times: inline in terminal mode (`agent-rs/src/main.rs:1193-1594`), as `run_llm_loop_tui` (`agent-rs/src/main.rs:1610-2123`), and inside `chat_handler` in web mode (`agent-rs/src/server.rs:205-453`). The web variant additionally cannot stream tool lifecycle events back through the SSE channel in the same way.

**Why it's wrong:** Any behavioral fix (retry logic, compaction thresholds, tool ordering) must be applied three times; the three loops have already drifted (e.g., web uses `res.text()` non-streaming while terminal streams; TUI batches flushes at 30ms).
**Do this instead:** Extract one shared async `AgentLoop`/`TurnRunner` in `agent-rs/src/agent_core/` that emits a stream of events (text deltas, lifecycle, tool results); have terminal/TUI/web each render that stream. Reference: the `ToolLifecycle` enum pattern in `agent-rs/src/agent_core/tool_runtime.rs:30` is the right shape for such an event stream.

### Shelling out to Python at runtime

**What happens:** `AppConfig::load_from_python()` (`agent-rs/src/config.rs:64`) launches `python -c "<inline script>"` on every agent start; `main.rs` also text-parses `scripts/config.py` for `GPU_LAYERS`/`FALLBACK_GPU_LAYERS` (`read_config_layer_values`, `main.rs:231-267`).

**Why it's wrong:** Runtime depends on Python interpreter presence + `scripts/config.py` being importable; the inline script is a string literal (no syntax checking); two different parsing mechanisms for the same file can disagree.
**Do this instead:** Emit a JSON config snapshot once from Python (e.g., `scripts/config.py --dump-json`), read it from Rust, and use a documented env-var protocol (`HELIX_*`) for overrides — keep the text-scraping of `config.py` out of Rust.

### Monolithic `main.rs` + `tui.rs`

**What happens:** `agent-rs/src/main.rs` (2123 lines) and `agent-rs/src/tui.rs` (2075 lines) hold most of the agent loop and the entire TUI renderer. Deeply nested match arms handle slash commands inline (`main.rs:902-1089`).

**Why it's wrong:** Merge conflicts concentrate here; new commands require editing the megafile; unit testing the loop is impractical (only integration tests exist).
**Do this instead:** Move the LLM loop into `agent_core/` (see above) and per-command handlers into `tui/commands.rs`-style modules; keep `main.rs` as a thin dispatch shell.

### Blocking sync tool API under an async façade

**What happens:** `Tool::execute` is synchronous (`agent-rs/src/tools.rs:98`); `ToolRuntime::execute` wraps it in `spawn_blocking`. Repair tools (`agent_core/repair/tools.rs`) and diagnostics run long subprocesses (e.g., Windows EVTX parsing) in this blocking context.

**Why it's wrong:** A slow tool consumes a blocking-pool thread; the 30s `timeout()` can kill mid-operation without cleanup (no cancellation propagation into the spawned task).
**Do this instead:** Keep the timeout, but make `Tool::execute` cancellable (or at least ensure spawned subprocesses are killed on timeout) — see `snapshots.rs`/`workflow.rs` for the subprocess pattern that needs this guard.

## Error Handling

**Strategy:** Layered, with user-facing diagnostics:
- **HTTP layer:** `send_with_retry` (transient-error detection via `is_transient_http_error`, `main.rs:369`) → `send_with_recovery` (watchdog reboot + forced retry up to `HELIX_RECOVERY_RETRY_ATTEMPTS`) → graceful error message with `read_gpu_layer_hint()` for OOM guidance (`main.rs:1242-1247`)
- **Stream layer:** on SSE failure with no content/tool calls, retry non-stream; else emit "I hit a stream decoding error..." fallback message (`main.rs:1326-1444`)
- **Tool layer:** `ToolResult { success, output }` — never panics; schema errors returned as failed `ToolResult` (`tools.rs:186-189`); 30s timeout wrapped in `ToolRuntime` (`tool_runtime.rs:85`)
- **Config layer:** Python bridge returns `{"error": ...}` JSON; `AppConfig` maps to `Err(String)` with the raw stdout for diagnosis (`config.rs:140-145`)
- **Startup:** `start.py` tails `logs/start_server.stderr.log` and prints targeted fixes (port-in-use, corrupted PyInstaller archive) (`start.py:306-348`)
- **User guidance:** failed commands trigger critic injection instructing the model to analyze and retry (`main.rs:1562-1572`)

**Patterns:**
- Results over exceptions (`ToolResult`, `Result<_, String>` in repair/context modules)
- Graceful degradation: context engine failure → "continuing without index" (`main.rs:650-653`); audit init failure → warning + disabled audit (`main.rs:610-620`)
- PID-based orphan cleanup on every launch (`start.py:236-255`)

## Cross-Cutting Concerns

**Logging:** Python logs to `logs/start_server.{stdout,stderr}.log` (redirected by `start.py`); Rust prints directly to stdout (terminal/TUI) — no logging framework; audit events go to `logs/audit.db` via `AuditStore`. `LOG_COMMANDS` toggle in `scripts/config.py:432`.
**Validation:** Tool inputs validated via `serde_json::from_value` against JSON Schema-annotated input structs (`tools.rs`); commands validated by `security/policy.rs` (blocklist, path checks, shell-sanitize); web content sanitized by `agent_core/web_research/sanitize.rs`; secrets redacted in diagnostics (`redact_secrets`, `agent_core/diagnostics/system.rs:42`).
**Authentication:** None — local-only bind (`127.0.0.1`), CORS permissive (`server.rs:105`). Security model is OS-user trust + permission tiers, not network auth.
**Concurrency:** All shared state behind `Arc<T>`; `ToolRuntime`, `AuditStore`, `TokenCounter`, `ToolRegistry`, `RoutingClassifier` constructed once in `main.rs:608-642` and cloned into handlers; TUI communicates via `mpsc` channels (`TuiAction`/`TuiEvent`).
**Auditing:** Every tool call decision recorded (actor, path, tool, decision, outcome) with hash chain (`audit.rs`); `--audit-query` CLI surface for review.

---

*Architecture analysis: 2026-08-19*
