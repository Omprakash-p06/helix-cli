<!-- refreshed: 2026-08-18 -->
# Architecture

**Analysis Date:** 2026-08-18

## System Overview

Helix CLI is a local-first AI assistant ("Py + Rust Hybrid Agent Stack") that runs entirely on the user's machine. A Python layer handles setup, model discovery, and inference-server bootstrapping; a Rust binary (`helix-agent`) is the agent orchestrator that talks to a local OpenAI-compatible inference server (llama.cpp `llama-server` or KoboldCPP fallback); an optional React/Vite web UI talks to an axum HTTP API exposed by the Rust binary.

```text
┌──────────────────────────────────────────────────────────────────────┐
│                    Python Bootstrap / Setup Layer                      │
│   start.py            setup.py           scripts/start_server.py      │
│   scripts/config.py   scripts/system_check.py  scripts/model_install.py│
└───────────────┬───────────────────────────────┬──────────────────────┘
                │ subprocess spawn               │ spawn
                ▼                                ▼
┌──────────────────────────────┐   ┌───────────────────────────────────┐
│  Local Model Inference Server │   │  Rust Agent Orchestrator           │
│  llama.cpp `llama-server`     │◄──┤  agent-rs/src/main.rs              │
│  (or koboldcpp fallback)      │SSE│  ├─ security/  policy+sandbox      │
│  OpenAI-compatible /v1 API    │   │  ├─ agent_core/ tools+guardian     │
│  127.0.0.1:8080               │   │  ├─ context/    SQLite symbol index│
└──────────────────────────────┘   │  ├─ tui/        ratatui UI         │
                                   │  └─ server.rs   axum API (web mode) │
                                   └──────────┬─────────────────────────┘
                                              │ HTTP + SSE
                                              ▼
                              ┌─────────────────────────────┐
                              │  web-ui/ (React 19 + Vite)  │
                              │  src/App.tsx                │
                              └─────────────────────────────┘

        Storage:  logs/audit.db (tamper-evident audit), .helix/helix_context.db
                  (symbols/memory/web-research evidence), session JSON files
```

## Component Responsibilities

| Component | Responsibility | File |
|-----------|----------------|------|
| Full-stack launcher | Model discovery, port resolution, boots model server, waits for readiness, hands off to `cargo run` | `start.py` |
| Installer/setup | Hardware detection, model download, llama.cpp build, token-speed benchmark gate, generates config | `setup.py` |
| Config source of truth | Model catalog, VRAM detection, GPU layers, prompts, blocklist, audit settings | `scripts/config.py` |
| Model server launcher | Starts llama-server or KoboldCPP fallback with env-overridable runtime params | `scripts/start_server.py` |
| Model install CLI | Trusted-model registry + `install`/`list-models` commands | `scripts/helix.py`, `scripts/model_install.py` |
| Orchestrator binary | Startup wiring, UI mode dispatch, LLM round-trip loop | `agent-rs/src/main.rs` |
| Config bridge (Rust) | Executes `scripts/config.py` via subprocess and parses JSON into `AppConfig` | `agent-rs/src/config.rs` |
| Tool definitions + registry | Tool JSON schemas (schemars) and implementations (file ops, terminal, diagnostics, repair) | `agent-rs/src/tools.rs` |
| Tool execution pipeline | Policy evaluation → permission request → sandbox → tool fn → audit | `agent-rs/src/agent_core/tool_runtime.rs` |
| Security policy | Permission tiers, command blocklist, `evaluate_tool_call` | `agent-rs/src/security/policy.rs` |
| Sandboxing | Docker-based sandbox for untrusted commands | `agent-rs/src/security/sandbox.rs` |
| Risk guardian | Multi-specialist voting on risky actions before execution | `agent-rs/src/agent_core/guardian.rs` |
| Context engine | Tree-sitter symbol index, retrieval, memory, repo skeleton, token budgets | `agent-rs/src/context/` |
| TUI | ratatui interactive terminal, themes, command palette, approval prompts | `agent-rs/src/tui.rs`, `agent-rs/src/tui/` |
| Web API | axum server: `/chat` SSE, `/health`, `/v1/status`, `/v1/tools`, `/v1/context` | `agent-rs/src/server.rs` |
| Web frontend | React chat UI consuming the axum API | `web-ui/src/App.tsx` |
| Audit log | Tamper-evident SQLite audit store (SHA-256 chain) | `agent-rs/src/audit.rs` |
| Server watchdog | Restart state machine (max 3 restarts, 5-min cooldown) | `agent-rs/src/watchdog.rs` |
| Runtime profiles | CPU-first profile selection (batch/ubatch/threads/context) | `agent-rs/src/runtime_profile.rs` |
| GSD orchestration | Phase state machine + artifacts + context reset + recovery | `agent-rs/src/agent_core/orchestration/` |
| Repair loop | Snapshot manager, safety loop, repair tools (service/package/permission) | `agent-rs/src/agent_core/repair/` |
| Diagnostics | System stats, log collection (incl. Windows evtx), reasoning engine | `agent-rs/src/agent_core/diagnostics/` |
| Web research | Freshness classifier → planner → worker pool → evidence store → synthesizer | `agent-rs/src/agent_core/web_research/` |

## Pattern Overview

**Overall:** Layered hybrid — a thin Python orchestration layer bootstraps a local OpenAI-compatible inference server, and a Rust agent core implements the agent loop (prompt → model → tool calls → execute → repeat) against it. The Rust core is organized as a facade (`ContextEngine`, `ToolRuntime`, `WebResearchPipeline`) over SQLite-backed subsystems.

**Key Characteristics:**
- Python is the *source of truth for configuration and model management*; Rust reads it at runtime by executing `config.py` in a subprocess (`agent-rs/src/config.rs:43`)
- Three UI front-ends (terminal REPL, ratatui TUI, axum+React web) share one orchestrator startup path in `agent-rs/src/main.rs`
- Everything is local-first: no cloud APIs; model inference is `llama-server`/KoboldCPP on `127.0.0.1`
- Server-flavor detection (`detect_server_flavor` in `agent-rs/src/main.rs:19`) switches tool-calling strategy: GBNF grammar sampling for KoboldCPP vs native function calling for llama.cpp
- Fail-safe loops everywhere: HTTP retry + watchdog reboot (`main.rs:338-574`), 20-round tool-call cap (`main.rs:1221`), context compaction at 70% budget (`main.rs:1230-1273`)
- Arc-shared singletons (`ToolRegistry`, `ToolRuntime`, `AuditStore`, `SnapshotManager`, `SafetyLoop`) are built once in `main.rs:608-633` and threaded into every UI path

## Layers

**Python Bootstrap Layer:**
- Purpose: Install, configure, launch, and supervise the local stack
- Location: `start.py`, `setup.py`, `scripts/`
- Contains: Launchers, model discovery/install (`scripts/model_install.py`, `scripts/download_model.py`), hardware detection (`scripts/system_check.py`), server launcher (`scripts/start_server.py`), onboarding profile persistence (`scripts/onboarding_profile.py`), branding (`scripts/helix_branding.py`)
- Depends on: Python stdlib + `requests`, `tqdm`, `openai`, `huggingface_hub` (installed by `setup.py:95-106`), subprocess to `cargo`/`npm`
- Used by: The user (launch entry point)

**Config Layer:**
- Purpose: Single source of truth for models, ports, prompts, permissions, audit settings
- Location: `scripts/config.py`
- Contains: `MODEL_CATALOG` (static per-model variant tables), `MODEL_PROFILE` (runtime-selected variant), `SERVER_PORT`/`BASE_URL`, `GPU_LAYERS`, `CONTEXT_SIZE`, `CHAT_SYSTEM_PROMPT`, `AGENTIC_SYSTEM_PROMPT`, `TOOL_PERMISSION_TIER`, `AUDIT_ENABLED`, `DANGEROUS_COMMANDS`, `BLOCKLIST`
- Depends on: `nvidia-smi` (VRAM detection, `scripts/config.py:40-63`)
- Used by: `start.py`, `setup.py`, `scripts/start_server.py`, and the Rust binary via `agent-rs/src/config.rs`

**Model Inference Server:**
- Purpose: Serve the local LLM over an OpenAI-compatible `/v1` HTTP API
- Location: built from `llama.cpp/` (CMake build), launched by `scripts/start_server.py`; KoboldCPP binary fallback
- Depends on: GGUF model files in `models/`
- Used by: `agent-rs/src/main.rs` and `agent-rs/src/server.rs` (both POST to `{BASE_URL}/chat/completions`)

**Rust Agent Core:**
- Purpose: Orchestrate the agent loop, provide tools, enforce security, manage context
- Location: `agent-rs/src/`
- Contains: orchestrator (`main.rs`), tools (`tools.rs`), security (`security/`), agent subsystems (`agent_core/`), context (`context/`), TUI (`tui.rs` + `tui/`), web API (`server.rs`), audit (`audit.rs`), watchdog (`watchdog.rs`), runtime profiles (`runtime_profile.rs`)
- Depends on: Python config (subprocess bridge), local inference server, SQLite, `.helix/` workspace data
- Used by: user via terminal/TUI/web

**Web Frontend:**
- Purpose: Browser chat UI
- Location: `web-ui/`
- Contains: `src/App.tsx` (single-page chat), `src/main.tsx`, `src/index.css` (Tailwind)
- Depends on: axum API at `http://127.0.0.1:{apiPort}/chat` (`web-ui/src/App.tsx:38`), `HELIX_SERVER_PORT` env or port probe
- Used by: user in a browser

## Data Flow

### Primary Request Path (terminal mode)

1. User runs `python start.py` → model discovery + port selection (`start.py:147-170`), spawns `scripts/start_server.py` (`start.py:272-278`), waits for `/v1/models` readiness (`start.py:288-303`)
2. `cargo run` → `main()` (`agent-rs/src/main.rs:576`) loads config via `AppConfig::load_from_python()` (`config.rs:43` — subprocess runs `config.py`, JSON parsed into `AppConfig`)
3. Backend capabilities probed (`config::probe_backend_capabilities`), runtime profile selected (`runtime_profile::select_runtime_profile`, `main.rs:602`), watchdog created (`main.rs:606`), tool registry built (`main.rs:608`), audit store opened (`main.rs:610-620`), `ToolRuntime` + `SafetyLoop` + `SnapshotManager` wired (`main.rs:627-629`), `ContextEngine` initialized and repo skeleton built (`main.rs:640-649`)
4. Server flavor detected (`main.rs:667`), tools payload built (`main.rs:668-673`), GBNF grammar optionally compiled (`main.rs:680-685`), system prompt + repo skeleton composed (`main.rs:690-691`)
5. UI dispatch (`main.rs:693-707`): `web` → `server::start_web_server`; `tui` → `tui::run_tui` + `run_llm_loop_tui` (`main.rs:760-818`); default → rustyline REPL loop (`main.rs:1169+`)
6. LLM round trip (`main.rs:1220-1437`): token count → optional compaction → build request body (`model`, `messages`, `tools`, `temperature`, `max_tokens`, `stream: true`, optional `grammar`) → `send_with_recovery` (retry 3×, transient detection, watchdog boot of model server on failure, `main.rs:550-574`) → `res.bytes_stream()` parsed by `stream::SseParser` → text deltas printed and tool calls accumulated into `tool_calls_map`
7. If tool calls exist: `ToolRuntime.execute` (`agent-rs/src/agent_core/tool_runtime.rs`) evaluates the call through `PolicyContext`, requests user permission (in terminal mode via `InquirePermissionRequester`, `main.rs:622-626`), optionally runs in the Docker sandbox, invokes the tool from `ToolRegistry`, records the outcome in `audit::AuditStore`, and returns a `ToolResult`
8. Assistant message + tool results appended to `messages`; loop back to step 6 until no tool calls or 20-round safety exit (`main.rs:1221-1224`)

### Web Mode Flow

1. `main.rs` dispatches to `server::start_web_server` (`agent-rs/src/server.rs:63`) which builds an axum `Router` with routes `/chat` (POST, SSE response), `/health`, `/v1/status`, `/v1/tools`, `/v1/context` and permissive CORS (`server.rs:90-97`); binds `127.0.0.1` on `HELIX_SERVER_PORT`/`HELIX_PORT` defaulting to 3000 (`server.rs:99-103`)
2. React UI (`web-ui/src/App.tsx:38`) POSTs messages to `/chat`
3. `chat_handler` (`server.rs:153`) spawns a tokio task that runs the same LLM round-trip loop and streams `AgentEventPayload` JSON events back as SSE (`server.rs:174-300`)

**State Management:**
- SQLite: `logs/audit.db` (audit chain, `agent-rs/src/audit.rs`), `.helix/helix_context.db` (symbol cache, memory, web-research evidence — `agent-rs/src/context/mod.rs:102-125`)
- Session persistence: JSON session envelopes (`SessionEnvelope` in `agent-rs/src/session.rs`)
- Config state: `scripts/config.py` (generated/tuned by `setup.py`), overridable via `HELIX_*` env vars
- Onboarding state: saved user profile via `scripts/onboarding_profile.py`
- Runtime singletons: `Arc<ToolRegistry>`, `Arc<ToolRuntime>`, `Arc<AuditStore>`, `Arc<SnapshotManager>`, `Arc<SafetyLoop>` built in `main.rs:608-633`; `tokio::sync::Mutex<DiagnosticEngine>` (`main.rs:631-633`)
- Context in-memory: `messages: Vec<ChatMessage>` mutated in the round-trip loop (compaction rewrites history at 70% budget, `main.rs:1230-1273`)

## Key Abstractions

**`ChatMessage` / `ChatResponse` / `Choice`:**
- Purpose: Wire format for the OpenAI-compatible chat API (role/content/tool_calls)
- Examples: `agent-rs/src/types.rs:6-29`
- Pattern: Plain serde structs, `Option` fields skipped when absent; used by `main.rs`, `server.rs`, `session.rs`

**`ToolRegistry` + tool specs:**
- Purpose: Central registry of tool JSON schemas and dispatch functions; produces the `tools` payload sent to the model and the GBNF grammar
- Examples: `agent-rs/src/tools.rs:937` (file read/write/append, terminal command, system stats, diagnostics, repair tools)
- Pattern: `create_default_registry()` + `build_tools_payload(&persona, strict_tools)`; schemas via `schemars::JsonSchema` derive; const caps like `READ_FILE_MAX_CHARS = 12_000` (`tools.rs:21-22`)

**`ToolRuntime` / `ToolRequest` / `ToolLifecycle`:**
- Purpose: The execution pipeline facade — policy → permission → sandbox → tool → audit — plus streaming lifecycle events
- Examples: `agent-rs/src/agent_core/tool_runtime.rs:529`
- Pattern: `Arc<ToolRuntime>` shared across UI paths; `ToolResult { success, output }` is the deterministic completion signal; `ToolLifecycle` is a tagged serde enum emitted during execution

**`PermissionRequester` trait:**
- Purpose: Abstract user-approval for tool calls; terminal mode uses `InquirePermissionRequester` (`agent-rs/src/tui/approval.rs`), server mode passes `None`
- Examples: `agent-rs/src/types.rs:58-64`, wired in `main.rs:622-626`
- Pattern: `async_trait` with `PermissionRequest → PermissionResponse`; `async_trait::async_trait` in `agent-rs/src/types.rs`

**`PolicyContext` + permission tiers:**
- Purpose: Decide allow/approval-required/deny per tool call against the configured tier and command blocklist
- Examples: `agent-rs/src/security/policy.rs:752`, consumed by `tool_runtime.rs`
- Pattern: `evaluate_tool_call(tool_name, args, context)` returns a `PolicyDecision`; `DANGEROUS_COMMANDS`/`BLOCKLIST` from `scripts/config.py` and `agent-rs/src/security/policy.rs`

**`ContextEngine` facade:**
- Purpose: Symbol-aware, budget-bounded context retrieval replacing naive RAG; composed of `Indexer` (tree-sitter → SQLite), `Retrieval` (exact + FTS5 + graph), `Memory`, `Skeleton`, `Budget` (tiktoken-rs)
- Examples: `agent-rs/src/context/mod.rs:76-171`, `agent-rs/src/context/indexer.rs:537`
- Pattern: Lazy init (`ContextEngine::new` then `initialize()`); `build_context(query)` and `build_repo_skeleton(token_budget)` return budget-bounded strings; per-subsystem `rusqlite::Connection` opened on the same DB file (`context/mod.rs:108-121`)

**`AuditStore`:**
- Purpose: Tamper-evident audit log; every policy/execution event chained via SHA-256 hashes; `--audit-query` CLI flag dumps and verifies the chain
- Examples: `agent-rs/src/audit.rs:276`, queried in `main.rs:718-740`
- Pattern: SQLite + `Mutex`; `verify_chain()` detects tampering

**`Watchdog`:**
- Purpose: State machine (`Healthy/Degraded/Recovering/Cooldown/Unhealthy`) tracking model-server restarts with backoff; invoked from `send_with_recovery` to boot the server mid-session
- Examples: `agent-rs/src/watchdog.rs:239`, `main.rs:439-519`
- Pattern: `Watchdog::new(3, 300)` = 3 restarts max, 5-min cooldown; `maybe_boot_model_server` spawns `python scripts/start_server.py` with profile env vars (`main.rs:467-480`)

**`RuntimeProfile`:**
- Purpose: CPU-first profile selection; computes batch/ubatch/threads/context from core count and GPU availability (PERF-04)
- Examples: `agent-rs/src/runtime_profile.rs`, selected at `main.rs:602`, applied to server env at `main.rs:471-480`
- Pattern: `select_runtime_profile(is_cpu_only, cpu_cores)` → `profile.settings(num_cpus, context_size)`

**`Guardian`:**
- Purpose: Multi-specialist voting on risky actions (`GuardianVote` with verdict/confidence/reasoning) before execution
- Examples: `agent-rs/src/agent_core/guardian.rs:305`
- Pattern: Specialist IDs produce votes aggregated into a decision; schemas via `schemars`

**`WebResearchPipeline`:**
- Purpose: FreshnessClassifier → ResearchPlanner → WorkerPool (rate-limited) → EvidenceStore → EvidenceSynthesizer producing `ResearchBrief` with citations; integrated through `ContextEngine::enrich_with_research`
- Examples: `agent-rs/src/agent_core/web_research/mod.rs`, `worker.rs:173` (governor rate limiting)
- Pattern: Facade over classifier/planner/worker/store/synthesizer; store in SQLite table namespace in `helix_context.db`

**`advance_phase` / `Phase` state machine:**
- Purpose: GSD workflow integration — `Discover/Discuss/Plan/Execute/Verify/Close` phases with artifacts, context reset, and recovery
- Examples: `agent-rs/src/agent_core/orchestration/mod.rs`, `phase_state.rs`; driven by `/gsd` slash commands in the TUI (`main.rs:969-1134`)
- Pattern: `advance_phase(phase, phase_number, slug, system_state, input, tool_runtime, event_tx)` → `PhaseOutcome { next, summary, artifact_path }`; invokes external `gsd-sdk` binary for status/progress/next commands (`main.rs:982-986`)

## Entry Points

**`python start.py`:**
- Location: `start.py`
- Triggers: user launch
- Responsibilities: model discovery, port selection, boot + readiness-wait for model server, then `cargo run` (and `npm run dev -- --open` in web mode); guaranteed teardown of all child processes (`start.py:386-396`)

**`python setup.py`:**
- Location: `setup.py`
- Triggers: first-time install
- Responsibilities: hardware detection (`scripts/system_check.py`), model download (trusted registry + HuggingFace search), Rust toolchain/C++ build tools install, llama.cpp build with backend fallback chain (`cuda → vulkan → cpu`, `setup.py:454-461`), token-speed benchmark gate (`enforce_token_speed`, `setup.py:813-879`), agentic preflight eval, generation of `scripts/config.py` (`setup.py:1025-1108`)

**`python scripts/start_server.py`:**
- Location: `scripts/start_server.py`
- Triggers: `start.py`, watchdog recovery in `main.rs:467`
- Responsibilities: launch `llama-server` or KoboldCPP with `config.py` values overridable via `HELIX_RUNTIME_PROFILE`, `HELIX_BACKEND_HINT`, `HELIX_GPU_LAYERS`, `HELIX_BATCH_SIZE`, `HELIX_UBATCH_SIZE`, `HELIX_CPU_THREADS`, `HELIX_CONTEXT_SIZE` (`start_server.py:22-60`)

**`helix-agent` binary (`cargo run`):**
- Location: `agent-rs/src/main.rs` (bin `helix-agent`, lib `agent_rs`)
- Triggers: `start.py` handoff, or direct `cd agent-rs && cargo run`
- Responsibilities: full agent orchestration (see Data Flow); flags: `--audit-query`, `--prompt <text>` (eval mode), `--layout wide|compact`

**`helix` model CLI:**
- Location: `scripts/helix.py`
- Triggers: `python scripts/helix.py install <alias|repo>` / `list-models`
- Responsibilities: install trusted models from `TRUSTED_MODELS` registry with verification

**axum web API:**
- Location: `agent-rs/src/server.rs`
- Triggers: `HELIX_UI_MODE=web`
- Endpoints: `POST /chat` (SSE), `GET /health`, `GET /v1/status`, `GET /v1/tools`, `GET /v1/context`

## Architectural Constraints

- **Threading:** Tokio single-threaded async runtime (`#[tokio::main]`, `main.rs:576`); blocking tool work dispatched via `tokio::task::spawn_blocking` (`tool_runtime.rs`); web handler loop runs in `tokio::spawn` (`server.rs:160`)
- **Python dependency at runtime:** the Rust binary requires a working `python` on PATH — `AppConfig::load_from_python` shells out to execute `config.py` (`config.rs:105-109`), and the watchdog boots the model server via `python` (`main.rs:467`). If Python is missing, the agent cannot start.
- **Global state:** module-level `static TUI_HTTP_CONNECT_FAILS: AtomicUsize` (`main.rs:15`); config module constants evaluated at import time in `scripts/config.py` (`DETECTED_VRAM_GB`, `MODEL_PROFILE` at `config.py:387-390`)
- **Message-loop cap:** 20 action rounds hard limit in both `main.rs:1221` and `server.rs:174`
- **Context budget:** compaction triggered above 70% of `context_size` when `messages.len() > 5` (`main.rs:1230`, `server.rs:190`)
- **Provenance:** `Provenance` enum (`types.rs:72-88`) marks content trust; `provenance_filter` removes `Untrusted` content from system-prompt/tool-schema positions (re-exported as `agent_core::provenance_filter`)
- **Tool grammar strategy:** KoboldCPP requires GBNF grammar (compiled from JSON schemas via `tools::generate_tool_grammar`); llama.cpp uses native function calling; `HELIX_FORCE_TOOL_GRAMMAR` overrides (`main.rs:167-181`)
- **Local-only networking:** all servers bind `127.0.0.1`; web API uses permissive CORS (`server.rs:96`)
- **Cross-UI parity:** the same shared singletons and loop logic are expected in all three UIs, but see Anti-Patterns (triplicated loop)

## Anti-Patterns

### Triplicated LLM round-trip loop

**What happens:** The agent loop (token check → compaction → request → SSE parse → tool calls → execute → repeat) is implemented three times: in `main.rs` (terminal, `run_llm_loop` inline), in `tui.rs` (`run_llm_loop_tui`), and in `server.rs` (`chat_handler`).
**Why it's wrong:** The copies drift. `server.rs:240` hardcodes `max_tokens: 8192` while `main.rs:1280` uses `min(context_size, 8192)`; `server.rs` does not implement the streaming SSE fallback path that `main.rs:1385-1433` has. Fixing a bug in one mode silently leaves the others broken.
**Do this instead:** Extract a single shared `agent_loop` module (e.g., `agent-rs/src/agent_core/loop.rs`) that takes a sink trait (print vs TUI event vs SSE channel) and is called by all three UIs.

### String-parsing Python config from Rust

**What happens:** `read_config_layer_values` (`main.rs:231-267`) reads `scripts/config.py` as raw text and regex/line-parses `GPU_LAYERS`/`FALLBACK_GPU_LAYERS`, while the real config load already happens through the JSON subprocess bridge (`config.rs:43`).
**Why it's wrong:** Duplicates parsing logic, breaks on formatting changes (comments, quoting), and the values read can diverge from `AppConfig`.
**Do this instead:** Extend the JSON emitted by the bridge in `config.rs` to include `gpu_layers`/`fallback_gpu_layers` and read them from `app_config`.

### Monolithic orchestrator files

**What happens:** `main.rs` is 2210 lines and `tui.rs` is 2077 lines; both mix startup wiring, LLM loop, UI event handling, and GSD slash-command dispatch.
**Why it's wrong:** Hard to test in isolation, high merge-conflict surface, and the TUI event loop's `/gsd` dispatch (`main.rs:969-1134`) has deeply nested match arms duplicating `gsd-sdk` invocations.
**Do this instead:** Split `main.rs` into `startup.rs` (wiring) + `agent_loop.rs` (round trip) + `cli.rs` (flag parsing); split `tui.rs` into focused render/event modules under `src/tui/`.

### Declared-but-unused dependencies

**What happens:** `async-openai = "0.33.1"` is in `agent-rs/Cargo.toml:15` but never imported anywhere in `agent-rs/src`; the codebase talks to the OpenAI-compatible endpoint with raw `reqwest` instead.
**Why it's wrong:** Adds compile time and dependency surface with no benefit.
**Do this instead:** Remove `async-openai` from `Cargo.toml` unless a migration to it is planned.

### Inconsistent default ports

**What happens:** The axum web server defaults to port 3000 (`server.rs:103`), while `scripts/config.py:400` sets `SERVER_PORT = 8080` and `start.py` probes from 8080.
**Why it's wrong:** `HELIX_UI_MODE=web` launched outside `start.py` binds a different port than the model server config implies; the React UI must probe/discover the API port (`web-ui/src/App.tsx:38`).
**Do this instead:** Read the axum port from `scripts/config.py` via the same env (`HELIX_SERVER_PORT`) consistently, and have `start.py` export it before `cargo run`.

## Error Handling

**Strategy:** Layered retries + process-level recovery + graceful degradation of optional subsystems.

**Patterns:**
- HTTP retry with transient-error detection: `send_with_retry` (3 attempts, `main.rs:338-367`), `send_with_forced_retry` (recovery burst, `main.rs:521-548`), `send_with_recovery` (watchdog-triggered server reboot, `main.rs:550-574`)
- Watchdog reboot: on repeated transient failures, `maybe_boot_model_server` respawns `scripts/start_server.py` with the runtime profile's env settings and polls readiness up to `HELIX_SERVER_STARTUP_TIMEOUT_S` (default 180s, `main.rs:439-519`)
- Stream-failure fallback: if the SSE stream errors before any content/tool calls, the request is retried non-streamed (`main.rs:1385-1433`)
- OOM diagnosis: `latest_oom_excerpt` scans `logs/start_server.stderr.log` for OOM/CUDA patterns to print actionable GPU-layer hints (`main.rs:200-229`)
- Optional subsystems degrade: audit store init failure prints a warning and continues with `None` (`main.rs:610-620`); context engine init failure continues without index (`main.rs:641-644`)
- Tool errors: `ToolResult { success: false, output }` is returned to the model rather than panicking (`tool_runtime.rs`)

## Cross-Cutting Concerns

**Logging:** `println!`/`eprintln!` to stdout/stderr in the Rust binary; server logs go to `logs/start_server.stdout.log` / `logs/start_server.stderr.log`; audit events (policy + execution) recorded in `logs/audit.db` via `AuditStore`; `LOG_COMMANDS` config flag gates command logging (`scripts/config.py:432`)
**Validation:** Tool schemas via `schemars::JsonSchema` derive → JSON schema payloads; GBNF grammar compilation for KoboldCPP (`tools::generate_tool_grammar`); command blocklist checks in `security/policy.rs` (`blocked_command_reason`, `command_matches_block_pattern`)
**Authentication:** None — local-only binds to `127.0.0.1`, permissive CORS; security is enforced through permission tiers, sandboxing, and provenance filtering rather than network auth
**Provenance/trust:** `Provenance`-tagged `ContentSource` filtering keeps `Untrusted` web content out of privileged prompt positions (`types.rs:72-99`, `agent_core/mod.rs:8`)
**Config bridging:** one JSON bridge (`config.rs:44-103`) serializes `config.py` state into `AppConfig`; env vars (`HELIX_*`) override at multiple layers (launcher, server launcher, Rust binary)

---

*Architecture analysis: 2026-08-18*