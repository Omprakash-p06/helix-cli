# Codebase Structure

**Analysis Date:** 2026-09-05

## Directory Layout

```text
helix-cli/
├── agent-rs/                  # Rust agent core (binary + library)
│   ├── src/                   # Source code (tools, server, security, razorpay, context)
│   ├── tests/                 # Integration test suites (31 test files)
│   └── Cargo.toml             # Rust package definition and dependencies
├── llama.cpp/                 # Local LLM inference engine (cloned at setup, gitignored)
├── web-ui/                    # React 19 + TypeScript + Vite browser interface
│   ├── src/                   # React components, styles, and SSE client
│   └── package.json           # Frontend dependencies and scripts
├── scripts/                   # Python orchestration and runtime management
├── tests/                     # Python pytest test suites and eval benchmark
├── .helix/                    # Runtime SQLite context databases and user state
├── .planning/                 # GSD planning documentation, roadmaps, and codebase maps
├── logs/                      # Server output logs, PID files, and SQLite audit records
├── models/                    # Downloaded GGUF model files (gitignored)
├── misc/                      # Diagrams and supplemental resources
├── setup.py                   # Phase 9 installer and hardware benchmarking tool
├── start.py                   # Primary application bootstrapper and CLI dispatcher
├── README.md                  # Project documentation and quickstart guide
└── .gitignore                 # Version control exclusions
```

## Directory Purposes

### `agent-rs/`
- **Purpose:** Primary orchestrator implementing the agent loop, tool execution, security verification, API serving, and the Razorpay revenue recovery engine.
- **Contains:** ~76 Rust source files across 18 modules, with 31 integration test files.
- **Key files:**
  - `src/main.rs` — binary entry point (`helix-agent`), handles CLI flags (`recover`), boots the watchdog, and runs TUI or REPL.
  - `src/lib.rs` — library root re-exporting modules (including `pub mod razorpay;`).
  - `src/server.rs` — Axum HTTP server hosting `/chat`, `/health`, and `/v1/status` with SSE streaming.
  - `src/tools.rs` — unified tool registry and built-in tool implementations.
  - `src/audit.rs` — hash-chained audit ledger (`AuditStore`) backed by SQLite.
  - `src/security/` — permission tiers (`ReadOnly`, `WorkspaceWrite`, `FullExec`), command policy, and Docker sandboxing.
  - `src/context/` — Tree-sitter AST symbol indexer, FTS5 database, and token budget compaction.
  - `src/tui/` — Ratatui-based terminal user interface with interactive command palette.
- **Build Output:** `agent-rs/target/` (gitignored).

### `agent-rs/src/razorpay/`
- **Purpose:** Autonomous revenue recovery subsystem for detecting, diagnosing, and idempotently recovering failed payment transactions.
- **Contains:**
  - `events.rs` — core domain types: `PaymentEvent`, `PaymentBatch`, `FailureCategory`, `PolicyConfig`, `PolicyDecision`, `Diagnosis`.
  - `diagnosis.rs` — `DiagnosisEngine` providing heuristic categorization, confidence metrics, and simulated LLM output parsing.
  - `policy.rs` — `PolicyEngine` applying deterministic financial constraints (amounts, failure categories, retry counts).
  - `idempotency.rs` — in-memory `IdempotencyStore` tracking keys with insertion timestamps and TTL eviction.
  - `audit.rs` — `FinancialAuditLedger` providing append-only SQLite persistence with SHA-256 hash chains.
  - `recovery.rs` — `RecoveryWorkflow` state machine with bounded multi-step execution.
  - `simulator.rs` — `Simulator` and `EvaluationDataset` producing deterministic, reproducible batches via SplitMix64.
  - `adapters/razorpay.rs` — `RazorpayAdapter` and `RecoveryTool` managing HTTP capture calls.
  - `dashboard.rs` — ASCII terminal dashboard formatter for recovery statistics.
  - `demo.rs` — `RazorpayRecoveryDemo` interactive CLI runner providing an 8-step walkthrough.

### `llama.cpp/`
- **Purpose:** Cloned upstream repository of `llama.cpp` providing the local `llama-server` binary.
- **Generated:** Yes, cloned and compiled via CMake during `setup.py`.
- **Committed:** No (excluded by `.gitignore`).

### `web-ui/`
- **Purpose:** Browser-based chat interface connecting to the Rust server.
- **Contains:** React 19, TypeScript, Tailwind CSS, Lucide React icons, and Vite.
- **Key files:**
  - `src/App.tsx` — primary chat interface handling SSE stream consumption and markdown rendering.
  - `src/main.tsx` — application entry point.
  - `vite.config.ts` — Vite build and development configuration.

### `scripts/`
- **Purpose:** Python orchestration layer managing hardware profiling, configuration, server processes, and model downloads.
- **Key files:**
  - `config.py` — centralized configuration: model catalog, server parameters, security blocklists.
  - `start_server.py` — subprocess manager for `llama-server` and `KoboldCPP`.
  - `system_check.py` — 8-factor hardware detection and scoring algorithm.
  - `onboarding_profile.py` — user preferences persistence in `~/.helix/onboarding_profile.json`.
  - `download_model.py` — Hugging Face model downloader.
  - `helix.py` — CLI subcommand dispatcher (`install`, `list-models`, `recover`).
  - `build_zip.py` — standalone release packaging tool.
  - `helix_branding.py` — ASCII art logo and banner renderer.

### `tests/`
- **Purpose:** Python unit tests and trajectory-based evaluation benchmarks.
- **Key files:**
  - `eval.py` — agentic benchmark runner using judge model scoring.
  - `dataset.json` — evaluation task definitions.
  - `test_*.py` — unit tests for configuration, model discovery, and server runtime profiles.

### `.helix/`
- **Purpose:** Runtime application data directory.
- **Contains:** `helix_context.db` (symbol index and memory), `backups/` (file snapshot rollbacks).
- **Generated:** Yes, created automatically at runtime.

### `.planning/`
- **Purpose:** Project management artifacts generated via Get-Shit-Done (GSD) workflows.
- **Contains:** `ROADMAP.md`, `STATE.md`, `PROJECT.md`, `codebase/` maps, and phase directories (`phases/`).

### `logs/`
- **Purpose:** Process output logs and audit databases.
- **Contains:** `start_server.stdout.log`, `start_server.stderr.log`, `server.pid`, `audit.db`.

### `models/`
- **Purpose:** Local repository for GGUF model files.
- **Committed:** No (large binary weights are excluded by `.gitignore`).

## Key File Locations

**Entry Points:**
- `start.py`: Primary application launcher; also accepts `--recover` or `recover` to dispatch to the Razorpay recovery runner.
- `setup.py`: One-time hardware detection, dependency setup, and model downloader.
- `scripts/helix.py`: Command line dispatcher (`recover`, `install`, `list-models`).
- `agent-rs/src/main.rs`: Rust binary entry point supporting interactive agent execution and `recover` CLI subcommands.
- `web-ui/src/main.tsx`: Web application root.

**Configuration:**
- `scripts/config.py`: Primary source of truth for runtime constants, model definitions, and security rules.
- `agent-rs/src/config.rs`: Rust representation of runtime configuration.
- `~/.helix/onboarding_profile.json`: Persisted user setup profile.

**Core Logic:**
- `agent-rs/src/agent_core/tool_runtime.rs`: Central tool execution and security gateway.
- `agent-rs/src/security/policy.rs`: Security policy evaluation engine.
- `agent-rs/src/razorpay/recovery.rs`: Orchestrated payment recovery pipeline.
- `agent-rs/src/context/indexer.rs`: Tree-sitter code symbol indexer.

## Naming Conventions

**Files:**
- Rust source files: `snake_case.rs` (e.g. `tool_runtime.rs`, `events.rs`)
- Python scripts: `snake_case.py` (e.g. `start_server.py`, `system_check.py`)
- React components: `PascalCase.tsx` (e.g. `App.tsx`)
- TypeScript utilities: `camelCase.ts`

**Code Symbols:**
- Rust structs and enums: `PascalCase` (e.g. `PaymentEvent`, `PolicyDecision`, `ToolResult`)
- Rust functions and methods: `snake_case` (e.g. `process_batch`, `validate_chain`)
- Rust constants: `UPPER_SNAKE_CASE` (e.g. `DEFAULT_TIMEOUT`)
- Python constants: `UPPER_SNAKE_CASE` (e.g. `SERVER_PORT`, `GPU_LAYERS`)
- Python functions: `snake_case` (e.g. `scan_models_directory`)

## Where to Add New Code

**New Tool in Rust:**
- Implement the `Tool` trait in `agent-rs/src/tools.rs` (or a submodule under `agent-rs/src/agent_core/`).
- Register the tool in `create_default_registry()` in `agent-rs/src/tools.rs`.

**New Payment Recovery Policy or Feature:**
- Update domain events or enums in `agent-rs/src/razorpay/events.rs`.
- Add evaluation rules to `agent-rs/src/razorpay/policy.rs`.
- Wire workflow actions into `agent-rs/src/razorpay/recovery.rs`.
- Add corresponding unit and integration tests in `agent-rs/tests/razorpay_validation.rs`.

**New Python Utility or Script:**
- Add module under `scripts/<module_name>.py`.
- Expose CLI options via `scripts/helix.py`.
- Add tests in `tests/test_<module_name>.py`.

**New Web Component:**
- Add component in `web-ui/src/components/<ComponentName>.tsx`.
- Integrate into `web-ui/src/App.tsx`.

---

*Structure analysis: 2026-09-05*
