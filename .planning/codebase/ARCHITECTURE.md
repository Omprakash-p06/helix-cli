# Architecture

**Analysis Date:** 2026-09-05

## System Overview

```text
┌──────────────────────────────────────────────────────────────────────────┐
│                        Helix OS Agent Stack                               │
├──────────────────────┬──────────────────────┬────────────────────────────┤
│   Web UI Layer        │   Rust Agent Core     │   Python Orchestration     │
│   `web-ui/src/`      │   `agent-rs/src/`    │   `scripts/`, `start.py`   │
│   React 19 + Vite    │   axum + tokio       │   setup.py + launcher      │
├──────────────────────┴──────────────────────┴────────────────────────────┤
│                          Communication Layer                             │
│              HTTP REST + SSE Streaming (127.0.0.1:8080/3000)             │
├──────────────────────────────────────────────────────────────────────────┤
│                     LLM Inference Backend                                │
│     `llama.cpp/build/bin/` — llama-server / KoboldCPP / OpenVINO         │
├──────────────────────────────────────────────────────────────────────────┤
│                     Data & State Layer                                   │
│  `.helix/helix_context.db`   `logs/audit.db`   `models/*.gguf`           │
└──────────────────────────────────────────────────────────────────────────┘
```

## Component Responsibilities

| Component | Responsibility | Primary File |
|---|---|---|
| `start.py` | System bootstrap orchestrator: model discovery, LLM server boot, agent startup, `--recover` CLI dispatch | `start.py` |
| `setup.py` | Phase 9 installer: hardware detection, model download, Rust compilation, token rate benchmarking | `setup.py` |
| `scripts/config.py` | Runtime configuration: model catalog, server parameters, security blocklists | `scripts/config.py` |
| `scripts/start_server.py` | Inference server launcher: boots `llama-server` or `KoboldCPP` with tuned backend flags | `scripts/start_server.py` |
| `scripts/system_check.py` | 8-factor hardware scoring: CPU/RAM/GPU detection, tier assignment, backend recommendations | `scripts/system_check.py` |
| `scripts/onboarding_profile.py` | Persists user preferences (model choice, interface mode, security profile) across sessions | `scripts/onboarding_profile.py` |
| `scripts/helix.py` | CLI entry point for model installation, model listing, and launching `recover` commands | `scripts/helix.py` |
| `agent-rs/src/main.rs` | Rust entry point: boots watchdog, initializes config, handles `recover` CLI, runs TUI or REPL | `agent-rs/src/main.rs` |
| `agent-rs/src/lib.rs` | Library root: re-exports submodules, defines critic prompts, token helpers, and module roots | `agent-rs/src/lib.rs` |
| `agent-rs/src/server.rs` | Axum HTTP server: `/chat`, `/health`, `/v1/status` endpoints with SSE streaming | `agent-rs/src/server.rs` |
| `agent-rs/src/tools.rs` | Tool registry and built-in implementations: file I/O, terminal commands, diagnostics, repair | `agent-rs/src/tools.rs` |
| `agent-rs/src/security/policy.rs` | Security policy engine: permission tiers (`ReadOnly`, `WorkspaceWrite`, `FullExec`), command rules | `agent-rs/src/security/policy.rs` |
| `agent-rs/src/security/sandbox.rs` | Docker sandbox manager: container isolation for high-risk shell commands | `agent-rs/src/security/sandbox.rs` |
| `agent-rs/src/audit.rs` | Tamper-evident operational audit store with SHA-256 hash chaining in SQLite | `agent-rs/src/audit.rs` |
| `agent-rs/src/agent_core/tool_runtime.rs` | Tool execution pipeline: permission checks, safety loops, sandboxing, critic triggers | `agent-rs/src/agent_core/tool_runtime.rs` |
| `agent-rs/src/agent_core/routing/classifier.rs` | Deterministic routing classifier: short-circuits LLM calls for known commands | `agent-rs/src/agent_core/routing/classifier.rs` |
| `agent-rs/src/agent_core/diagnostics/` | OS diagnostics: process inspection, system health, reasoning trees, log parsing | `agent-rs/src/agent_core/diagnostics/` |
| `agent-rs/src/agent_core/repair/` | Transactional repair engine: filesystem snapshots, rollback workflows, scoring | `agent-rs/src/agent_core/repair/` |
| `agent-rs/src/agent_core/web_research/` | Autonomous web research pipeline: Planner, Workers, Evidence Store, Synthesizer | `agent-rs/src/agent_core/web_research/` |
| `agent-rs/src/context/` | Context engine: Tree-sitter symbol indexing, SQLite FTS5 cache, JIT retrieval, compaction | `agent-rs/src/context/` |
| `agent-rs/src/tui/` | Ratatui TUI: terminal interface, rendering loop, command palette, approval prompts | `agent-rs/src/tui/` |
| `agent-rs/src/razorpay/` | Autonomous revenue recovery engine: diagnosis, deterministic policy, idempotency, audit | `agent-rs/src/razorpay/mod.rs` |
| `agent-rs/src/razorpay/demo.rs` | Razorpay demonstration CLI runner (`RazorpayRecoveryDemo`) with 8 interactive steps | `agent-rs/src/razorpay/demo.rs` |
| `web-ui/src/App.tsx` | React web interface: real-time SSE parsing, message rendering, tool event visualization | `web-ui/src/App.tsx` |
| `tests/eval.py` | Agentic benchmark: trajectory-based validation and LLM judge scoring | `tests/eval.py` |

## Pattern Overview

**Overall:** Layered polyglot architecture combining Python orchestration with a high-performance Rust core.

**Key Characteristics:**
- **Python-Rust Hybrid**: Python handles installation, system diagnostics, and process management; Rust manages the core agent loop, tool execution, security sandbox, and API serving.
- **Probabilistic AI Reasoner + Deterministic Policy Boundary**: In sensitive domains (such as financial revenue recovery), the LLM is restricted to semantic reasoning and diagnosis; execution is strictly governed by deterministic rule engines (`PolicyEngine`).
- **Deterministic Routing**: The `RoutingClassifier` identifies deterministic tasks (e.g. system diagnostics, file operations) and routes them directly to tools without requiring an LLM inference round-trip.
- **Cryptographic Audit Integrity**: State mutations and critical actions are recorded in append-only SQLite ledgers where each entry contains a SHA-256 hash chaining to the preceding entry.
- **Event-Driven Streaming**: Real-time communication via Server-Sent Events (SSE) and Tokio `mpsc` channels supports both TUI and browser frontends.

## Layers

### Python Orchestration Layer
- **Purpose:** System initialization, hardware diagnostics, dependency verification, model installation, and process bootstrapping.
- **Location:** `scripts/`, `setup.py`, `start.py`
- **Contains:** Configuration management (`config.py`), system profiling (`system_check.py`), process launch (`start_server.py`), and CLI routing (`helix.py`).
- **Used by:** End-user command line (`python start.py`, `python setup.py`).

### Rust Agent Core Layer
- **Purpose:** Asynchronous agent lifecycle, tool execution, security policy enforcement, and API serving.
- **Location:** `agent-rs/src/`
- **Contains:** Entry dispatcher (`main.rs`), Axum server (`server.rs`), tool registry (`tools.rs`), security sandbox (`security/`), context engine (`context/`), and diagnostics (`agent_core/diagnostics/`).
- **Used by:** `start.py` via `cargo run --manifest-path agent-rs/Cargo.toml`.

### Razorpay Revenue Recovery Subsystem
- **Purpose:** Autonomous payment recovery engine that simulates failure diagnosis, policy evaluation, idempotent retry execution, and tamper-evident auditing.
- **Location:** `agent-rs/src/razorpay/`
- **Contains:**
  - `events.rs` — domain models (`PaymentEvent`, `FailureCategory`, `PolicyDecision`, `Diagnosis`)
  - `diagnosis.rs` — `DiagnosisEngine` (heuristic classification, confidence scoring, simulated LLM output parser)
  - `policy.rs` — `PolicyEngine` (deterministic rules enforcing amount thresholds, retry limits, and failure categories)
  - `idempotency.rs` — `IdempotencyStore` (in-memory lock and deduplication store with TTL eviction)
  - `audit.rs` — `FinancialAuditLedger` (append-only SHA-256 cryptographic audit ledger in SQLite)
  - `recovery.rs` — `RecoveryWorkflow` (bounded multi-step orchestration pipeline)
  - `simulator.rs` — `Simulator` and `EvaluationDataset` (seeded SplitMix64 deterministic generation)
  - `adapters/razorpay.rs` — `RazorpayAdapter` and `RecoveryTool` (safety-gated payment capture client)
  - `dashboard.rs` — ASCII dashboard formatter for recovery statistics
  - `demo.rs` — `RazorpayRecoveryDemo` interactive CLI showcase
- **Used by:** CLI runners (`start.py --recover`, `scripts/helix.py recover`, `cargo run -- recover`) and integration test suites (`eval_validation.rs`, `razorpay_validation.rs`, `simulator_validation.rs`).

### Web UI Layer
- **Purpose:** Browser-based interactive chat interface with real-time SSE event visualization.
- **Location:** `web-ui/src/`
- **Contains:** React 19 application built with Vite, Tailwind CSS, Lucide icons, and ReactMarkdown.
- **Used by:** `start.py` when web UI mode is selected.

### LLM Inference Layer
- **Purpose:** Local inference engine serving OpenAI-compatible HTTP endpoints.
- **Location:** `llama.cpp/build/bin/` (or downloaded KoboldCPP binary)
- **Contains:** `llama-server` binary executing quantized GGUF models.
- **Used by:** Rust agent client (`reqwest`/`async-openai`) and Python benchmark scripts.

### Data & State Layer
- **Purpose:** Durable persistence for context indexes, audit logs, models, and session states.
- **Location:** `.helix/`, `logs/`, `models/`
- **Contains:** `helix_context.db`, `audit.db`, `onboarding_profile.json`, and `.gguf` weights.

## Data Flow

### 1. Primary Chat Request Path (TUI Mode)
1. User submits input through the Ratatui terminal interface (`agent-rs/src/tui/`).
2. Input is submitted as `TuiAction::Submit` over a Tokio `mpsc` channel to `main.rs`.
3. `RoutingClassifier` inspects the prompt. If deterministic, the command executes immediately via `ToolRuntime`.
4. If an LLM response is required, `send_with_recovery` streams requests to `http://127.0.0.1:8080/v1/chat/completions`.
5. Tokens and tool-call deltas stream back via `SseParser` to update the TUI display in real time.
6. When tool calls are emitted, `PolicyEngine` validates permissions (`Allow`, `RequireApproval`, `Deny`).
7. Permitted tools execute (optionally sandboxed in Docker); results append to context and trigger critic review.
8. Every operation is recorded in `logs/audit.db` with a SHA-256 hash chain.

### 2. Primary Chat Request Path (Web UI Mode)
1. React client sends `POST /chat` with message history to `agent-rs/src/server.rs`.
2. Axum handler invokes `RoutingClassifier` and proxies calls to the local LLM.
3. As the model responds, tool invocations and tokens stream back to the browser via SSE (`Event::default().json_data()`).
4. React frontend updates UI components and renders markdown output.

### 3. Razorpay Autonomous Revenue Recovery Flow
1. **Event Ingestion:** Payment failures are generated via `Simulator` or loaded from `EvaluationDataset`.
2. **AI Diagnosis:** `DiagnosisEngine` analyzes the event and extracts root cause heuristics (e.g. `NETWORK_TIMEOUT`, `TRANSIENT_BANK_FAILURE`, `INSUFFICIENT_FUNDS`), calculating confidence and evidence.
3. **Deterministic Policy Boundary:** `PolicyEngine` evaluates the diagnosis against business rules:
   - Amounts outside ₹1–₹1,000 are escalated
   - Repeated failures (attempts >= 3) are escalated
   - High-risk categories (`FRAUD_SUSPECTED`, `DUPLICATE_PAYMENT`, `CUSTOMER_ABANDONMENT`) escalate immediately
   - `INSUFFICIENT_FUNDS` prompts an alternate payment method offer
   - Recoverable transient failures under retry caps yield `PolicyDecision::AllowRetry`
4. **Idempotency Gate:** `IdempotencyStore` verifies that the idempotency key has not been processed within the 3600-second TTL window.
5. **Execution & Audit:** If approved, `RazorpayAdapter` executes capture (short-circuiting in `mock://` test mode), appends `AuditRecord`s to `FinancialAuditLedger`, and updates metrics.
6. **Dashboard Output:** `DatasetMetrics` computes recovery and safety rates; `dashboard.rs` renders the CLI report.

## Key Abstractions

- **`Tool` trait** (`agent-rs/src/tools.rs`): Standard interface for agent capabilities (`name`, `description`, `schema`, `execute`, `is_transactional`).
- **`PolicyDecision` enum** (`agent-rs/src/security/policy.rs`): Tri-state authorization outcome: `Allow`, `RequireApproval`, or `Deny`.
- **`RoutingClassifier`** (`agent-rs/src/agent_core/routing/classifier.rs`): Decouples deterministic tool calls from LLM inference.
- **`AuditStore` & `FinancialAuditLedger`** (`agent-rs/src/audit.rs`, `agent-rs/src/razorpay/audit.rs`): Tamper-evident ledgers where each row commits `SHA-256(record_id + previous_hash)`.
- **`PolicyEngine`** (`agent-rs/src/razorpay/policy.rs`): Deterministic security gate preventing hallucinated AI financial decisions.
- **`RecoveryWorkflow`** (`agent-rs/src/razorpay/recovery.rs`): Bounded state machine enforcing maximum step limits (capped at 5) on payment recovery cycles.
- **`RazorpayRecoveryDemo`** (`agent-rs/src/razorpay/demo.rs`): 8-step interactive showcase demonstrating live dashboarding, AI diagnosis, security gates, idempotency rejection, policy override, and audit trail verification.
- **`ContextEngine`** (`agent-rs/src/context/mod.rs`): Symbol graph indexing and budget-aware memory retrieval replacing static RAG.

## Entry Points

1. **`start.py`**:
   - `python start.py`: Standard launcher — detects models, launches inference server, runs Rust agent.
   - `python start.py --recover [args]`: Direct launcher for the Razorpay revenue recovery showcase.
2. **`setup.py`**:
   - `python setup.py`: One-time installer and hardware profiler.
   - `python setup.py --offline-check`: Validates existing dependencies without network calls.
3. **`scripts/helix.py`**:
   - `python scripts/helix.py recover [--batch N] [--eval] [--audit]`: CLI subcommand interface for recovery tasks.
   - `python scripts/helix.py install <model>`: Downloads and verifies model weights.
   - `python scripts/helix.py list-models`: Displays curated model catalog.
4. **`agent-rs/src/main.rs`**:
   - `cargo run --manifest-path agent-rs/Cargo.toml`: Boots the interactive TUI / REPL / Web agent.
   - `cargo run --manifest-path agent-rs/Cargo.toml -- recover [args]`: Directly executes `RazorpayRecoveryDemo`.
5. **`scripts/start_server.py`**: Subprocess launcher managing inference server lifecycle and health checks.
6. **`web-ui/src/main.tsx`**: React frontend entry point launched via Vite.

## Error Handling & Reliability

- **Rust Result Propagation:** Standard use of `Result<T, E>` with custom error enums (`SecurityError`, `AdapterError`, `ToolError`).
- **HTTP Transient Retries:** Exponential backoff with jitter on network requests to local and external APIs.
- **Server Watchdog:** `agent-rs/src/watchdog.rs` monitors server health, catches OOM errors in server logs, and coordinates restart ladders.
- **Bounded Workflows:** `RecoveryWorkflow` enforces strict step limits (maximum 5 steps per payment) to prevent infinite execution loops.

---

*Architecture analysis: 2026-09-05*
