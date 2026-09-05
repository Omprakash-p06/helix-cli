# Codebase Structure

**Analysis Date:** 2026-09-05

## Directory Layout

```text
helix-cli/
├── agent-rs/                  # Rust agent core (binary + library)
├── llama.cpp/                 # LLM inference backend (cloned during setup)
├── web-ui/                    # React + Vite browser interface
├── scripts/                   # Python orchestration and configuration
├── tests/                     # Evaluation suite and unit tests
├── .helix/                    # SQLite context DB, session data
├── .planning/                 # GSD planning, roadmaps, research
├── logs/                      # Runtime logs (server, audit, benchmarks)
├── models/                    # Downloaded GGUF model files
├── misc/                      # Architecture diagrams, build artifacts
├── setup.py                   # Phase 9 unified installer
├── start.py                   # Primary runtime bootstrap
├── README.md                  # Project documentation
└── .gitignore                 # Git exclusions
```

## Directory Purposes

### `agent-rs/`
- **Purpose**: Rust core engine — agent loop, tool execution, HTTP server, security, context engine, plus the Razorpay revenue-recovery subsystem
- **Contains**: ~75 source files across 18 top-level modules (incl. subdirectories with `mod.rs`); `Cargo.toml` with 40+ dependencies; 31 integration-test files in `tests/`
- **Key files**:
  - `src/main.rs` — Binary entry point (~2,100 lines; `helix-agent`)
  - `src/lib.rs` — Library root, module re-exports (incl. `pub mod razorpay`)
  - `src/server.rs` — Axum HTTP server with SSE streaming (453 lines)
  - `src/tools.rs` — Tool registry and built-in tool implementations (998 lines)
  - `src/security/` — policy, sandbox, capabilities modules
  - `src/audit.rs` — Hash-chained audit store (280 lines)
  - `src/agent_core/` — tool_runtime, routing, diagnostics, repair, web_research
  - `src/context/` — Tree-sitter symbol index, SQLite cache, memory, compaction
  - `src/razorpay/` — events, diagnosis, policy, idempotency, audit, recovery, simulator, dashboard, adapters
- **Build output**: `target/` (gitignored)

### `agent-rs/src/razorpay/`
- **Purpose**: Buildathon revenue-recovery subsystem (library-only; no binary)
- **Contains**: 11 source files (plus `adapters/`)
- **Key files**:
  - `events.rs` — domain types: `PaymentEvent`, `PaymentBatch`, `FailureCategory`, `PolicyConfig`, `PolicyDecision`
  - `policy.rs` — deterministic `PolicyEngine` (114 lines)
  - `diagnosis.rs` — `DiagnosisEngine`: classification + confidence + LLM-output parsing (216 lines)
  - `idempotency.rs` — in-memory TTL `IdempotencyStore` (82 lines)
  - `audit.rs` — SQLite hash-chained `FinancialAuditLedger` (152 lines)
  - `recovery.rs` — bounded `RecoveryWorkflow` (197 lines)
  - `simulator.rs` — `Simulator` + `EvaluationDataset`/`KnownOutcome` (357 lines)
  - `adapters/razorpay.rs` — `RazorpayAdapter` + `RecoveryTool` + typed `AdapterError` (194 lines)
  - `dashboard.rs` — text dashboard formatter (25 lines)

### `llama.cpp/`
- **Purpose**: Local LLM inference backend — provides `llama-server` binary
- **Contains**: Clone of https://github.com/ggerganov/llama.cpp; built via CMake
- **Key files**: `CMakeLists.txt` (build config), `build/bin/llama-server` (output binary)
- **Generated**: Yes — cloned by `setup.py` if not present; built via CMake
- **Committed**: No — `.gitignore` excludes this

### `web-ui/`
- **Purpose**: Browser-based chat interface with real-time SSE streaming
- **Contains**: React 19 + TypeScript + Vite + Tailwind CSS + lucide-react
- **Key files**:
  - `src/App.tsx` — Main chat UI component (211 lines)
  - `src/main.tsx` — React entry point (10 lines)
  - `vite.config.ts` — Vite configuration
  - `package.json` — 36 dependencies including React, Vite, Tailwind
- **Build output**: `dist/` (via `npm run build`)

### `scripts/`
- **Purpose**: Python orchestration layer — configuration, system checks, model management
- **Contains**: 12 Python modules
- **Key files**:
  - `config.py` — Runtime config: model catalog, server params, security blocklists (439 lines)
  - `start_server.py` — LLM server launcher (304 lines)
  - `system_check.py` — 8-factor hardware scoring (853 lines)
  - `onboarding_profile.py` — User preference persistence (87 lines)
  - `download_model.py` — Hugging Face model downloader (282 lines)
  - `helix.py` — CLI subcommand interface (45 lines)
  - `build_zip.py` — Release packaging (101 lines)
  - `helix_branding.py` — ASCII logo renderer

### `tests/`
- **Purpose**: Agentic benchmark evaluation and unit tests
- **Contains**: 10 test files + benchmark dataset
- **Key files**:
  - `eval.py` — Trajectory-based benchmark with judge model (193 lines)
  - `dataset.json` — Benchmark task dataset
  - `test_*.py` — Unit tests for config, model discovery, onboarding, server runtime
  - `benchmark_results.md` — Generated benchmark report

### `.helix/`
- **Purpose**: Runtime data directory — SQLite databases and session state
- **Contains**: `helix_context.db` (context index), `helix_context.db-shm`, `helix_context.db-wal`
- **Generated**: Yes — by `ContextEngine::new()` at runtime

### `.planning/`
- **Purpose**: GSD project management — roadmaps, phases, research, state tracking
- **Contains**: `ROADMAP.md`, `PROJECT.md`, `REQUIREMENTS.md`, `STATE.md`, `config.json`, phase directories
- **Key files**:
  - `ROADMAP.md` — Phase roadmap from v01 through Phase 12
  - `PROJECT.md` — Project vision, milestones, decisions
  - `phases/` — Individual phase specifications

### `logs/`
- **Purpose**: Runtime log output — server stdout/stderr, audit DB, process PIDs
- **Contains**: `start_server.stdout.log`, `start_server.stderr.log`, `server.pid`, `audit.db`
- **Generated**: Yes — by `start.py` and `setup.py`

### `models/`
- **Purpose**: Downloaded GGUF model files for local inference
- **Contains**: `.gguf` files (e.g., `Qwen3.6-27B-Instruct-Q4_K_M.gguf`, `gemma-4-E4B-it-Q4_K_M.gguf`)
- **Generated**: Yes — by `setup.py` and `download_model.py`
- **Committed**: No — `.gitignore` excludes large model files

## Key File Locations

**Entry Points:**
- `start.py`: Primary runtime bootstrap — discovers models, boots LLM server, launches agent
- `setup.py`: One-time installer — hardware detection, model download, Rust build, preflight
- `agent-rs/src/main.rs`: Rust binary entry point — config loading, agent loop, TUI/Web dispatch
- `web-ui/src/main.tsx`: Web UI React entry point
- `scripts/start_server.py`: LLM server launcher subprocess

**Configuration:**
- `scripts/config.py`: Single source of truth for runtime parameters (model catalog, server port, security blocklists, GPU settings)
- `scripts/onboarding_profile.py`: User preferences persisted to `~/.helix/onboarding_profile.json`
- `.planning/config.json`: GSD planning configuration

**Core Logic:**
- `agent-rs/src/tools.rs`: All built-in tool implementations and tool registry
- `agent-rs/src/security/policy.rs`: Security policy engine, permission tiers, command validation
- `agent-rs/src/agent_core/tool_runtime.rs`: Tool execution gateway with sandboxing
- `agent-rs/src/agent_core/routing/classifier.rs`: Deterministic vs. LLM routing decision
- `agent-rs/src/context/`: Context engine (Tree-sitter indexer, SQLite cache, retrieval)
- `agent-rs/src/audit.rs`: Tamper-evident audit logging with SHA-256 hash chaining
- `scripts/system_check.py`: Hardware detection and 8-factor system scoring

**Testing:**
- `tests/eval.py`: Agentic benchmark with judge model evaluation
- `tests/test_*.py`: Unit tests for configuration, model discovery, onboarding
- `agent-rs/tests/*.rs`: 31 Rust integration-test files — validation suites per subsystem (`razorpay_validation.rs`, `simulator_validation.rs`, `eval_validation.rs`, `security_guardrails.rs`, `diagnostic_validation.rs`, context/eval suites, etc.)
- `agent-rs/src/**/*.rs`: Unit tests in `#[cfg(test)]` modules (e.g., policy engine tests in `security/policy.rs`)

## Naming Conventions

**Files:**
- Rust source files: `snake_case.rs` (e.g., `agent_core.rs`, `tools.rs`, `server.rs`)
- Rust modules: `mod.rs` for module roots, `snake_case.rs` for individual modules
- Python files: `snake_case.py` (e.g., `config.py`, `start_server.py`, `system_check.py`)
- TypeScript files: `PascalCase.tsx` for components, `camelCase.ts` for utilities
- Shell scripts: `snake_case.sh` (e.g., `start_agent.sh`)
- Config files: `snake_case.py` (e.g., `config.py`, `onboarding_profile.py`)

**Directories:**
- Rust module directories: `snake_case` (e.g., `agent_core/`, `security/`, `tui/`, `context/`)
- Rust sub-submodule directories: `snake_case` (e.g., `diagnostics/`, `repair/`, `routing/`, `web_research/`)
- Python package: `scripts/` (flat structure)
- Test files: `test_*.py` prefix pattern

**Variables:**
- Python config: `UPPER_SNAKE_CASE` (e.g., `SERVER_PORT`, `GPU_LAYERS`, `MODEL_NAME`)
- Rust structs: `PascalCase` (e.g., `AppConfig`, `ToolRequest`, `PolicyContext`)
- Rust enums: `PascalCase` (e.g., `PermissionTier`, `ServerFlavor`, `PolicyDecision`)
- Rust functions: `snake_case` (e.g., `execute_tool_call`, `validate_command`)
- Environment variables: `UPPER_SNAKE_CASE` (e.g., `HELIX_MODEL_NAME`, `HELIX_SERVER_PORT`)

**Rust Module Organization:**
- `agent-rs/src/lib.rs` re-exports all modules as `pub mod`
- `agent-rs/src/main.rs` imports from `agent_rs::*` and submodules
- Each subdirectory has a `mod.rs` that re-exports its children

## Where to Add New Code

**New Feature (Python):**
- Implementation: `scripts/<feature>.py`
- Tests: `tests/test_<feature>.py`
- Configuration: Add to `scripts/config.py` if runtime parameters needed

**New Feature (Rust — Tool):**
- Implementation: `agent-rs/src/tools.rs` (add struct implementing `Tool` trait)
- Registration: Add to `create_default_registry()` in same file
- Schema: Define input struct with `serde_json::JsonSchema` derive

**New Feature (Rust — Module):**
- Implementation: Create `agent-rs/src/<module>/mod.rs`
- Re-export: Add `pub mod <module>` to `agent-rs/src/lib.rs`
- Import: Use `crate::<module>::` in consuming files

**New Web UI Component:**
- Implementation: `web-ui/src/components/<Component>.tsx`
- State management: `web-ui/src/App.tsx` or new context hook
- Styling: Tailwind CSS classes in component file

**New Test:**
- Python: `tests/test_<feature>.py` with `assert` patterns
- Rust: `#[cfg(test)] mod tests` at bottom of relevant `.rs` file

**New Configuration:**
- Runtime params: Add to `scripts/config.py` with `UPPER_SNAKE_CASE` naming
- Env var overrides: Use `os.environ.get()` with fallback in `config.py`

## Special Directories

**`.helix/`**:
- Purpose: Runtime data directory
- Generated: Yes
- Committed: No (in `.gitignore`)
- Contents: SQLite databases, session files

**`llama.cpp/`**:
- Purpose: LLM inference backend (cloned at setup time)
- Generated: Yes
- Committed: No (in `.gitignore`)
- Contents: CMake build, `build/bin/llama-server`

**`.planning/`**:
- Purpose: GSD project management artifacts
- Generated: Yes (by GSD commands)
- Committed: Yes (planning documents)
- Contents: Roadmaps, phase specs, research notes

**`models/`**:
- Purpose: Downloaded GGUF model files
- Generated: Yes
- Committed: No (in `.gitignore`, large binary files)
- Contents: `.gguf` files, `.staging/` subdirectory

**`logs/`**:
- Purpose: Runtime log output
- Generated: Yes
- Committed: No (in `.gitignore`)
- Contents: Server logs, audit DB, PID files, benchmark reports

**`target/`**:
- Purpose: Rust build artifacts
- Generated: Yes
- Committed: No (in `.gitignore`)
- Contents: Compiled binaries, dependency artifacts

**`__pycache__/`**:
- Purpose: Python bytecode cache
- Generated: Yes
- Committed: No (in `.gitignore`)
- Contents: `.pyc` files

**`web-ui/dist/`**:
- Purpose: Built web assets
- Generated: Yes
- Committed: No
- Contents: Minified JS/CSS bundles

---

*Structure analysis: 2026-09-05*
