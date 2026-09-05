# Architecture

**Analysis Date:** 2026-09-05
<!-- refreshed: 2026-09-05 -->

## System Overview

```text
┌──────────────────────────────────────────────────────────────────────────┐
│                        Helix OS Agent Stack                               │
├──────────────────────┬──────────────────────┬────────────────────────────┤
│   Web UI Layer        │   Rust Agent Core     │   Python Orchestration     │
│   `[web-ui/src/]`    │   `[agent-rs/src/]`   │   `[scripts/]`             │
│   React + Vite + SSE │   axum + tokio        │   setup.py + start.py      │
├──────────────────────┴──────────────────────┴────────────────────────────┤
│                          Communication Layer                             │
│              HTTP REST + SSE Streaming (127.0.0.1:8080/3000)             │
├──────────────────────────────────────────────────────────────────────────┤
│                     LLM Inference Backend                                  │
│     `[llama.cpp/build/]` — llama-server / KoboldCPP / OpenVINO          │
├──────────────────────────────────────────────────────────────────────────┤
│                     Data & State Layer                                     │
│  `[.helix/helix_context.db]`  `[logs/audit.db]`  `[models/*.gguf]`       │
└──────────────────────────────────────────────────────────────────────────┘
```

## Component Responsibilities

| Component | Responsibility | File |
|-----------|----------------|------|
| `start.py` | Bootstrap orchestrator: discovers models, boots LLM server, hands off to Rust agent | `start.py` |
| `setup.py` | Phase 9 unified installer: hardware detection, model download, Rust build, preflight | `setup.py` |
| `scripts/config.py` | Runtime configuration: model catalog, server params, security blocklists | `scripts/config.py` |
| `scripts/start_server.py` | LLM server launcher: starts llama-server or KoboldCPP with backend flags | `scripts/start_server.py` |
| `scripts/system_check.py` | 8-factor hardware scoring: CPU/RAM/GPU detection, tier assignment, backend recommendation | `scripts/system_check.py` |
| `scripts/onboarding_profile.py` | Persists user preferences (model, interface, exec mode) across sessions | `scripts/onboarding_profile.py` |
| `agent-rs/src/main.rs` | Rust entry point: loads config, boots watchdog, runs TUI or terminal REPL | `agent-rs/src/main.rs` |
| `agent-rs/src/lib.rs` | Library root: re-exports all modules, defines `critic_message` and `expose_think_blocks` | `agent-rs/src/lib.rs` |
| `agent-rs/src/server.rs` | Axum web server: HTTP endpoints (`/chat`, `/health`, `/v1/status`), SSE streaming | `agent-rs/src/server.rs` |
| `agent-rs/src/tools.rs` | Tool registry and built-in tools: file ops, terminal, diagnostics, search, repair | `agent-rs/src/tools.rs` |
| `agent-rs/src/security/policy.rs` | Policy engine: permission tiers, command validation, prompt-injection detection | `agent-rs/src/security/policy.rs` |
| `agent-rs/src/security/sandbox.rs` | Docker sandbox: isolated container execution with restricted mounts and network | `agent-rs/src/security/sandbox.rs` |
| `agent-rs/src/audit.rs` | Audit store: hash-chained tamper-evident event log in SQLite | `agent-rs/src/audit.rs` |
| `agent-rs/src/agent_core/tool_runtime.rs` | Tool execution gateway: permission hooks, safety loops, Docker sandboxing | `agent-rs/src/agent_core/tool_runtime.rs` |
| `agent-rs/src/agent_core/routing/classifier.rs` | Routing classifier: deterministic tool dispatch vs. LLM tool-calling | `agent-rs/src/agent_core/routing/classifier.rs` |
| `agent-rs/src/agent_core/diagnostics/` | System diagnostics: OS health, process listing, log retrieval, reasoning engine | `agent-rs/src/agent_core/diagnostics/` |
| `agent-rs/src/agent_core/repair/` | Repair workflow: snapshot management, transactional safety loops, scoring | `agent-rs/src/agent_core/repair/` |
| `agent-rs/src/agent_core/web_research/` | Web research pipeline: planner, workers, evidence store, synthesizer | `agent-rs/src/agent_core/web_research/` |
| `agent-rs/src/context/` | Context engine: Tree-sitter symbol indexer, SQLite cache, JIT retrieval, compaction | `agent-rs/src/context/` |
| `agent-rs/src/tui/` | ratatui TUI: terminal UI, event loop, layout modes, approval prompts | `agent-rs/src/tui/` |
| `agent-rs/src/razorpay/` | Revenue recovery subsystem (library-only): diagnosis, deterministic policy, idempotency, hash-chained financial audit, simulator + evaluation dataset | `agent-rs/src/razorpay/` |
| `web-ui/src/App.tsx` | React chat interface: SSE streaming, tool event rendering, Markdown output | `web-ui/src/App.tsx` |
| `tests/eval.py` | Agentic benchmark: trajectory-based evaluation, judge model scoring | `tests/eval.py` |

## Pattern Overview

**Overall:** Layered hybrid architecture with Python orchestration and Rust core.

**Key Characteristics:**
- **Py-Rust hybrid**: Python handles bootstrapping, configuration, and hardware detection; Rust handles the agent loop, tool execution, and HTTP serving
- **Multi-backend LLM support**: llama.cpp (CUDA/Vulkan/CPU), KoboldCPP, OpenVINO — auto-detected and fallback chains
- **Deterministic routing**: The `RoutingClassifier` can short-circuit LLM calls for known commands, enabling tool-only fallback when the model is offline
- **Security-in-depth**: Permission tiers (ReadOnly/WorkspaceWrite/FullExec), policy engine, Docker sandboxing, prompt-injection detection, audit chain
- **Event-driven streaming**: SSE (Server-Sent Events) for both TUI and Web UI; `ToolLifecycle` events flow through `mpsc` channels

## Layers

### Python Orchestration Layer
- **Purpose**: System setup, hardware profiling, model management, process lifecycle
- **Location**: `scripts/`, `setup.py`, `start.py`
- **Contains**: Configuration, system checks, onboarding, server launching, benchmark evaluation
- **Depends on**: `config.py` for all runtime parameters; `llama.cpp/build/` for inference binaries
- **Used by**: `start.py` (primary entry), `setup.py` (one-time install)

### Rust Agent Core Layer
- **Purpose**: Agent intelligence, tool execution, security enforcement, server serving
- **Location**: `agent-rs/src/`
- **Contains**: Main entry, HTTP server (axum), tool registry, policy engine, audit, context engine, TUI, diagnostics, repair, routing
- **Depends on**: `config.py` (loaded at runtime via Python interop), `tools.rs` (built-in tools), `security/` (policy/sandbox), `audit/` (tamper-evident logging)
- **Used by**: `start.py` (via `cargo run`), `tests/eval.py` (direct binary invocation)

### Razorpay Revenue Recovery Subsystem (Rust library)
- **Purpose**: Self-contained buildathon subsystem that simulates failed-payment recovery for a payments business — diagnostics, policy decisions, bounded recovery workflow, tamper-evident financial audit
- **Location**: `agent-rs/src/razorpay/` (module tree: `events.rs`, `diagnosis.rs`, `policy.rs`, `idempotency.rs`, `audit.rs`, `recovery.rs`, `simulator.rs`, `dashboard.rs`, `adapters/razorpay.rs`)
- **Contains**: `PolicyEngine` (deterministic rules over `FailureCategory`), `DiagnosisEngine` (classification + confidence scoring + LLM-output parsing), `IdempotencyStore` (in-memory, TTL-expiring), `FinancialAuditLedger` (SQLite, SHA-256 hash chain), `RecoveryWorkflow` (bounded 5-step recovery), `Simulator`/`EvaluationDataset` (seeded weighted batch generation), `RazorpayAdapter`/`RecoveryTool` (gated capture calls)
- **Depends on**: `chrono`, `sha2`/`hex`, `rusqlite`, `reqwest`, plus shared `events` types; no coupling to the rest of `agent-rs` runtime
- **Used by**: library consumers and integration tests only — no binary or main-loop wiring; exercised via `agent-rs/tests/razorpay_validation.rs`, `simulator_validation.rs`, `eval_validation.rs`

### Web UI Layer
- **Purpose**: Browser-based chat interface with streaming SSE display
- **Location**: `web-ui/src/`
- **Contains**: React app with TypeScript, lucide-react icons, ReactMarkdown, SSE event parsing
- **Depends on**: Rust axum server at `127.0.0.1:PORT` for `/chat` SSE endpoint
- **Used by**: `start.py` when `interface_choice == "web"` (launches `npm run dev`)

### LLM Inference Layer
- **Purpose**: Local model inference via llama.cpp or KoboldCPP
- **Location**: `llama.cpp/build/bin/`
- **Contains**: `llama-server` binary (built via CMake), KoboldCPP fallback binary
- **Depends on**: GGUF model files in `models/`, GPU drivers (CUDA/Vulkan)
- **Used by**: Python server launcher and Rust agent (both connect to the same HTTP endpoint)

### Data & State Layer
- **Purpose**: Persistent storage for context, audit, sessions, and models
- **Location**: `.helix/`, `logs/`, `models/`
- **Contains**: SQLite context DB (`helix_context.db`), audit DB (`audit.db`), session profiles, GGUF model files
- **Depends on**: None (filesystem-based)
- **Used by**: All layers via filesystem paths

## Data Flow

### Primary Request Path (TUI Mode)

1. User types input in ratatui TUI (`agent-rs/src/tui/api.rs:run_tui`)
2. `TuiAction::Submit` sent to `action_rx` channel (`agent-rs/src/main.rs`)
3. `RoutingClassifier.classify()` checks if command is deterministic (`agent-rs/src/agent_core/routing/classifier.rs`)
4. If deterministic: tool executes directly via `ToolRuntime.execute()` (bypasses LLM)
5. If LLM: `send_with_recovery()` posts to `{base_url}/chat/completions` with tools payload (`agent-rs/src/main.rs`)
6. SSE stream parsed by `SseParser`, content/think blocks extracted and displayed
7. Tool calls from LLM response: `ToolRuntime.execute()` with policy check → Docker sandbox if applicable
8. Critic messages injected after tool failures or file writes
9. Compaction triggered if token budget exceeded (`agent-rs/src/context/compaction.rs`)

### Primary Request Path (Web UI Mode)

1. React app sends POST to `http://127.0.0.1:PORT/chat` with message history (`web-ui/src/App.tsx`)
2. `server.rs` `chat_handler` receives request, spawns async task
3. `RoutingClassifier.classify()` checks for deterministic tool dispatch
4. If LLM: posts to `{base_url}/chat/completions`, streams SSE response
5. Tool calls executed via `ToolRuntime.execute()`, lifecycle events sent through `mpsc::channel`
6. SSE events streamed back to React via `Event::default().json_data()`
7. React parses SSE chunks, updates messages with tool events and final content

### Razorpay Recovery Flow

1. Batch of failed `PaymentEvent`s generated deterministically by `Simulator.generate_batch()` (weighted `FailureCategory` mix via `choose_weighted`) or taken from a seeded `EvaluationDataset` with `KnownOutcome`s
2. `DiagnosisEngine.diagnose(event)` classifies the failure (`events.rs` `FailureCategory`), applies heuristics for `UNKNOWN_FAILURE` (WR-06: EXPIRED status / high attempt count), scores confidence, and builds evidence
3. `PolicyEngine.evaluate_with_diagnosis()` applies the deterministic rules — FRAUD/DUPLICATE/ABANDONMENT escalate, INSUFFICIENT_FUNDS offers an alternate method, otherwise retry band + `risk_threshold` decide `AllowRetry`
4. `RecoveryWorkflow.process_payment()` (bounded by `max_steps = 5`) appends `Diagnosed`/`PolicyEvaluated` audit records, then for `AllowRetry` calls `RazorpayAdapter.execute_recovery()`
5. Adapter gates: policy `AllowRetry` → idempotency duplicate check (`IdempotencyStore`, TTL 3600s) → `mock://` short-circuit or real `POST /payments/{id}/capture` (Bearer `RAZORPAY_API_KEY`); outcome recorded (`Recovered`/`Failed`) and hash-chained into `FinancialAuditLedger`
6. `process_batch()` runs all events and returns `RecoveryResult`s; metrics aggregated into `DatasetMetrics` and rendered by `dashboard.rs` (recovery rate, false-recovery rate, unsafe interventions, duplicate actions, policy violations)
7. Validation tests assert expected decisions, recovery amounts, audit-chain integrity, and diagnosis accuracy against `KnownOutcome` datasets

**State Management:**
- In-memory: `IdempotencyStore` (HashMap + TTL); persistent: SQLite `financial_audit` ledger
- All generation is seeded/deterministic for reproducible eval results

### Server Bootstrapping Path

1. `start.py` discovers models, resolves defaults, saves onboarding profile
2. Spawns `scripts/start_server.py` as subprocess (LLM server)
3. Waits for `http://127.0.0.1:{PORT}/v1/models` readiness
4. Spawns `cargo run --quiet` in `agent-rs/` (Rust agent)
5. If web mode: also spawns `npm run dev` in `web-ui/`
6. On shutdown: terminates all child processes in `finally` block

### Setup Path

1. `setup.py` runs `system_check.py` detection → 8-factor scoring → tier assignment
2. Downloads model(s) from Hugging Face via `download_model.py`
3. Builds Rust agent via `cargo build` in `agent-rs/`
4. Builds llama.cpp with CMake (CUDA/Vulkan/CPU fallback chain)
5. Enforces token speed gate (≥10 tok/s) with GPU layer sweep
6. Generates `scripts/config.py` with tuned parameters
7. Optionally runs agentic benchmark preflight (`tests/eval.py`)

## Key Abstractions

**`Tool` trait** (`agent-rs/src/tools.rs`):
- Purpose: Uniform interface for all agent capabilities
- Examples: `RunTerminalCommandTool`, `ReadFileTool`, `WriteFileTool`, `SearchCodebaseTool`
- Pattern: `name()`, `description()`, `schema()`, `execute()`, `is_transactional()`

**`PolicyDecision` enum** (`agent-rs/src/security/policy.rs`):
- Purpose: Security gate outcome for every tool call
- Variants: `Allow`, `RequireApproval { reason_code, message }`, `Deny { reason_code, message, remediation }`
- Pattern: Evaluated by `evaluate_tool_call()` before any tool execution

**`ServerFlavor` enum** (`agent-rs/src/types.rs`):
- Purpose: Distinguishes between llama-server, KoboldCPP, and unknown backends
- Used to: Strip `strict` tags for KoboldCPP compatibility, adjust temperature, enable/disable GBNF grammar

**`RoutingDecision` enum** (`agent-rs/src/agent_core/routing/classifier.rs`):
- Purpose: Determines whether a query should be handled by a deterministic tool or sent to the LLM
- Variants: `Deterministic { tool_name, args }`, `ToolOnlyFallback { reason }`, default LLM path
- Pattern: Enables offline/tool-only operation when model server is unreachable

**`AuditStore`** (`agent-rs/src/audit.rs`):
- Purpose: Tamper-evident append-only event log with SHA-256 hash chaining
- Pattern: Each event includes `prev_hash` and `event_hash`; `verify_chain()` validates integrity

**Razorpay recovery abstractions** (`agent-rs/src/razorpay/`):
- `PolicyEngine` (`policy.rs`) — deterministic rule set mapping `FailureCategory`/amount/attempts to `PolicyDecision`; composes with diagnosis via `evaluate_with_diagnosis()`
- `DiagnosisEngine` (`diagnosis.rs`) — `classify()` + `score_confidence()` heuristics and a `diagnose_from_llm_output()` adapter path for simulated LLM tool output
- `FinancialAuditLedger` (`audit.rs`) — append-only SQLite ledger where each `AuditRecord` chains `previous_hash`/`current_hash` (SHA-256 over record id + prev hash); `validate_chain()` proves integrity
- `RazorpayAdapter` (`adapters/razorpay.rs`) — typed `AdapterError` (PolicyRejected/DuplicateAction/Network/Serialization/Authentication); enforces policy + idempotency gates before any capture call; test-mode-only by default
- `Simulator` (`simulator.rs`) — SplitMix64 `SimpleRng` with weighted category selection for reproducible batch generation

**`ContextEngine`** (`agent-rs/src/context/mod.rs`):
- Purpose: Replaces legacy RAG — indexes workspace symbols via Tree-sitter, caches in SQLite, supports JIT retrieval
- Pattern: Incremental indexing, budget-tiered retrieval, durable agent memory via SQLite FTS5

## Entry Points

**`start.py`** (Primary):
- Location: `start.py`
- Triggers: User runs `python start.py`
- Responsibilities: Model discovery, server bootstrapping, process management, graceful teardown

**`setup.py`** (One-time):
- Location: `setup.py`
- Triggers: User runs `python setup.py` or `python setup.py --offline-check`
- Responsibilities: Hardware detection, dependency installation, model download, Rust build, preflight validation

**`agent-rs/src/main.rs`** (Rust binary):
- Location: `agent-rs/src/main.rs`
- Triggers: `cargo run` in `agent-rs/` directory
- Responsibilities: Config loading, watchdog, agent loop, TUI/terminal mode dispatch, web server startup

**`scripts/start_server.py`** (LLM server):
- Location: `scripts/start_server.py`
- Triggers: Spawned by `start.py` as subprocess
- Responsibilities: Starts `llama-server` or `KoboldCPP` with configured backend flags

**`web-ui/src/main.tsx`** (Web entry):
- Location: `web-ui/src/main.tsx`
- Triggers: `npm run dev` (Vite dev server)
- Responsibilities: Mounts React `App` component, connects to Rust server for SSE streaming

## Architectural Constraints

- **Threading**: Rust uses async/await with `tokio` runtime; Python uses subprocess for server processes; no shared memory between layers
- **Global state**: `config.py` is the single source of truth for runtime parameters; Rust loads config from Python at startup via `AppConfig::load_from_python()`
- **Circular imports**: Not detected; Python and Rust layers communicate via filesystem (config.py) and HTTP (localhost API)
- **Port conflicts**: `scripts/config.py` defaults to port 8080; `start.py` auto-increments if port is occupied; `HELIX_SERVER_PORT` env var overrides
- **Security boundaries**: All file operations go through `enforce_sandbox()` which restricts paths to workspace root + diagnostic allowlist; Docker sandbox isolates terminal commands

## Anti-Patterns

### Hardcoded Model Paths

**What happens**: `scripts/config.py` has a `_static_model_catalog()` with hardcoded model entries (Qwen-3.6-27B-MoE, Gemma-4-E4B)
**Why it's wrong**: Limits model flexibility; contradicts the "multi-model" vision
**Do this instead**: The `scan_models_directory()` function already discovers any GGUF in `models/`; the static catalog should be removed in favor of dynamic discovery

### Python-Rust Config Loading via File Parsing

**What happens**: `main.rs` reads `scripts/config.py` as text and parses `GPU_LAYERS` with regex (`agent-rs/src/main.rs:read_config_layer_values()`)
**Why it's wrong**: Fragile parsing of Python source; should use structured config
**Do this instead**: Generate a JSON or TOML config file from `setup.py` and load it from Rust; or use a Python-Rust bridge (PyO3) for direct config access

### God Object in `main.rs`

**What happens**: `agent-rs/src/main.rs` is 2100+ lines containing the main loop, TUI handling, HTTP retry logic, model detection, watchdog, and system prompt construction
**Why it's wrong**: Violates single responsibility; difficult to test and maintain
**Do this instead**: Extract into `agent_core` modules: `agent_loop.rs`, `system_prompt.rs`, `http_client.rs`, `mode_handler.rs`

## Error Handling

**Strategy**: Layered approach with Python subprocess errors, Rust Result types, and HTTP error codes.

**Patterns:**
- Rust: `Result<T, Box<dyn std::error::Error>>` in main; `Result` with custom error types in modules
- Python: `sys.exit(1)` on fatal errors; try/except with `RuntimeError` on server failures
- HTTP: `reqwest::Error` with retry logic for transient failures (`is_transient_http_error()`)
- Tool execution: `ToolResult { success: bool, output: String }` as the unified result type
- Security: `SecurityError` enum with `PathTraversal`, `DangerousCommand`, `MetacharacterBlocked`, etc.

## Cross-Cutting Concerns

**Logging**:
- Python: `print()` statements to stdout/stderr; log files in `logs/` directory
- Rust: `println!()` and `eprintln!()`; stderr redirected to log files by parent process
- No structured logging framework in use; both layers write to flat log files

**Validation**:
- Input validation: `PolicyEngine.validate_command()` checks shell metacharacters, path traversal, dangerous patterns
- Model validation: `config.py` validates GGUF file existence and parameter parsing
- Server validation: `wait_for_server()` polls HTTP readiness; `probe_model_chat_ready()` sends ping

**Authentication**:
- Not applicable — all services run on `127.0.0.1` localhost only
- `CorsLayer::permissive()` enabled on axum server (intended for local development only)
- No API keys or OAuth; security relies on localhost binding and policy engine
