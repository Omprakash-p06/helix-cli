# Codebase Structure

**Analysis Date:** 2026-08-18

## Directory Layout

```
helix-cli/
├── start.py               # One-command launcher (boots model server → cargo run)
├── setup.py               # Installer: hardware detect, model download, llama.cpp build, config gen
├── 03-VALIDATION.md       # Validation documentation
├── README.md              # Project overview + quick start
├── scripts/               # Python bootstrap layer
│   ├── config.py          #   Config source of truth (models, ports, prompts, audit, blocklist)
│   ├── start_server.py    #   Model server launcher (llama-server / KoboldCPP fallback)
│   ├── system_check.py    #   Hardware detection + tier classification
│   ├── model_install.py   #   Trusted model registry + verified install
│   ├── download_model.py  #   GGUF download helpers
│   ├── helix.py           #   `helix install|list-models` CLI
│   ├── onboarding_profile.py # User preference persistence
│   └── helix_branding.py  #   ASCII logo/branding
├── agent-rs/              # Rust agent core (binary `helix-agent`, lib `agent_rs`)
│   ├── Cargo.toml         #   Deps: tokio, axum, reqwest, ratatui, rusqlite, tree-sitter...
│   ├── src/
│   │   ├── main.rs        #   Orchestrator: startup wiring + LLM loop + UI dispatch (2210 lines)
│   │   ├── lib.rs         #   Module root, re-exports, critic_message/expose_think_blocks
│   │   ├── config.rs      #   AppConfig + Python subprocess JSON bridge
│   │   ├── types.rs       #   ChatMessage, PermissionRequester, Provenance
│   │   ├── tools.rs       #   ToolRegistry + tool schemas + implementations (937 lines)
│   │   ├── server.rs      #   axum web API (SSE /chat, /v1/status, /v1/tools, /v1/context)
│   │   ├── tui.rs         #   ratatui TUI module root (run_tui, TuiAction/TuiEvent) (2077 lines)
│   │   ├── stream.rs      #   SSE parser
│   │   ├── tokens.rs      #   tiktoken-rs token counting
│   │   ├── session.rs     #   Session JSON envelopes
│   │   ├── audit.rs       #   Tamper-evident SQLite audit store
│   │   ├── watchdog.rs    #   Model-server restart state machine
│   │   ├── runtime_profile.rs # CPU-first runtime profiles
│   │   ├── eval.rs        #   Shared EvalResult type
│   │   ├── input.rs       #   rustyline editor setup
│   │   ├── utils.rs       #   Shared helpers
│   │   ├── agent_core/    #   Agent subsystems (see below)
│   │   ├── context/       #   ContextEngine: indexer/retrieval/memory/skeleton/budget
│   │   ├── security/      #   capabilities.rs, policy.rs, sandbox.rs
│   │   └── tui/           #   TUI submodules: api, approval, commands, events, state, themes
│   ├── tests/             #   Rust integration tests (one file per eval suite)
│   └── target/            #   Cargo build output (git-ignored)
├── web-ui/                # React 19 + Vite + Tailwind frontend (optional)
│   ├── package.json
│   ├── vite.config.ts
│   ├── tailwind.config.js
│   ├── src/
│   │   ├── App.tsx        #   Single-page chat UI (211 lines)
│   │   ├── main.tsx       #   React entry
│   │   └── index.css      #   Tailwind styles
├── llama.cpp/             # Vendored/cloned llama.cpp source (CMake build)
│   └── build/             #   llama-server binary output
├── models/                # Downloaded GGUF models (created by setup)
├── logs/                  # Runtime logs: start_server.{stdout,stderr}.log, server.pid, audit.db
├── misc/                  # Architecture diagram exports (SVG/DOT)
├── tests/                 # Python tests + eval harness
│   ├── eval.py            #   Agentic benchmark runner
│   ├── dataset.json       #   Eval scenarios
│   └── test_*.py          #   Pytest suites
├── .github/workflows/ci.yml  # CI: pytest (Python) + cargo test (Rust)
└── .planning/             # GSD planning artifacts (codebase/, phases/, research/, debug/)
```

## Directory Purposes

**`scripts/` — Python bootstrap layer:**
- Purpose: Installation, configuration, model management, and inference-server launching
- Contains: config, launchers, model install/download, hardware detection, onboarding profile
- Key files: `scripts/config.py` (config source of truth), `scripts/start_server.py` (model server launch), `scripts/system_check.py` (hardware tiers)

**`agent-rs/src/` — Rust agent core:**
- Purpose: The agent orchestrator — LLM loop, tools, security, context, TUI, web API
- Contains: root modules (one concern per file) + three subsystem directories
- Key files: `main.rs` (orchestrator), `tools.rs` (tools), `server.rs` (web API), `tui.rs` (TUI)

**`agent-rs/src/agent_core/` — agent subsystems:**
- Purpose: Higher-level agent capabilities layered over `tools`/`security`
- Contains:
  - `tool_runtime.rs` — execution pipeline (policy → permission → sandbox → tool → audit)
  - `guardian.rs` — multi-specialist risk voting
  - `diagnostics/` — `system.rs` (system stats), `logs.rs` (log collection incl. Windows evtx), `reasoning.rs` (DiagnosticEngine)
  - `repair/` — `snapshots.rs`, `scoring.rs`, `tools.rs` (Service/Package/Permission repair), `workflow.rs` (SafetyLoop)
  - `orchestration/` — `phase_state.rs`, `artifacts.rs`, `context_reset.rs`, `recovery.rs` (GSD phase machine)
  - `web_research/` — `classifier.rs`, `planner.rs`, `worker.rs`, `sanitize.rs`, `store.rs`, `synthesizer.rs`

**`agent-rs/src/context/` — context engineering:**
- Purpose: Symbol-aware, budget-bounded workspace context (replaces legacy RAG)
- Contains: `indexer.rs` (tree-sitter → SQLite symbol cache), `retrieval.rs` (exact + FTS5 + graph), `memory.rs` (SQLite memory/sessions), `skeleton.rs` (repo skeleton), `budget.rs` (token budgets)

**`agent-rs/src/security/` — security policy & enforcement:**
- Purpose: Permission tiers, command blocklist, Docker sandbox
- Contains: `policy.rs` (PolicyContext, evaluate_tool_call, blocklist — 752 lines), `sandbox.rs` (DockerSandbox via bollard), `capabilities.rs` (risk levels/capability registry)

**`agent-rs/src/tui/` — TUI submodules:**
- Purpose: ratatui UI components under the `tui.rs` module root
- Contains: `api.rs` (layout modes), `approval.rs` (InquirePermissionRequester), `commands.rs` (command palette), `events.rs` (input events), `state.rs` (TuiState — 551 lines), `themes.rs` (themes — 377 lines)

**`web-ui/` — optional web frontend:**
- Purpose: Browser chat UI for the axum API
- Contains: single-page React app (`src/App.tsx`) with Tailwind CSS; Vite dev server for development

**`llama.cpp/` — inference backend source:**
- Purpose: Vendor/clone of ggerganov/llama.cpp; `llama-server` built into `llama.cpp/build/` with the detected backend (CUDA/Vulkan/CPU/OpenVINO)
- Contains: upstream source (not project-authored code)

**`tests/` — Python tests and eval harness:**
- Purpose: Pytest suites for scripts/ + `eval.py` agentic benchmark runner used by `setup.py` preflight
- Contains: `eval.py`, `dataset.json`, `test_*.py`

**`agent-rs/tests/` — Rust integration tests:**
- Purpose: One integration test file per eval suite/feature area
- Contains: `eval_suite_*.rs`, `test_*.rs`, `*_validation.rs` (23 files, see Key File Locations)

**`misc/` — architecture artifacts:**
- Purpose: Generated architecture diagrams
- Contains: `architecture_*.svg` (dated), `architecture_*.dot` (exported by `main.rs:652-658` from the context indexer graph)

**`logs/` — runtime logs:**
- Purpose: Model server stdout/stderr, PID file, and the SQLite audit DB
- Contains: `start_server.stdout.log`, `start_server.stderr.log`, `server.pid`, `audit.db`

## Key File Locations

**Entry Points:**
- `start.py`: full-stack launcher (model server → Rust agent → optional web UI)
- `setup.py`: installer / offline-check (`python setup.py --offline-check`)
- `scripts/start_server.py`: model server only
- `scripts/helix.py`: model CLI (`install`, `list-models`)
- `agent-rs/src/main.rs`: `helix-agent` binary (`cargo run`); flags `--audit-query`, `--prompt`, `--layout`
- `agent-rs/src/server.rs:63`: axum web API entry (`HELIX_UI_MODE=web`)
- `web-ui/src/main.tsx`: React entry

**Configuration:**
- `scripts/config.py`: all runtime config (models, ports, GPU layers, prompts, permissions, audit)
- `agent-rs/src/config.rs`: Rust `AppConfig` + Python bridge
- `agent-rs/Cargo.toml`: Rust dependencies
- `web-ui/vite.config.ts`, `web-ui/tailwind.config.js`, `web-ui/package.json`: frontend tooling
- `.github/workflows/ci.yml`: CI pipeline

**Core Logic:**
- `agent-rs/src/main.rs`: startup wiring + LLM round-trip loop
- `agent-rs/src/tools.rs`: tool registry and implementations
- `agent-rs/src/agent_core/tool_runtime.rs`: tool execution pipeline
- `agent-rs/src/security/policy.rs`: permission evaluation
- `agent-rs/src/context/mod.rs`: ContextEngine facade
- `agent-rs/src/server.rs`: web-mode LLM loop (SSE)
- `agent-rs/src/tui.rs`: TUI event loop + `run_llm_loop_tui`

**Testing:**
- `tests/` (Python pytest): `tests/test_system_check.py`, `tests/test_model_install.py`, `tests/test_download_model.py`, `tests/test_onboarding_profile.py`, `tests/test_start_server_runtime_profile.py`, `tests/test_start_server_runtime_profile_validation.py`, `tests/test_qwen_config.py`, `tests/test_model_discovery.py`, `tests/test_accuracy.py`
- `tests/eval.py` + `tests/dataset.json`: agentic benchmark (driven by `setup.py:882-948`)
- `agent-rs/tests/` (Rust integration): `eval_suite_e2e.rs`, `eval_suite_tool_call.rs`, `eval_suite_security.rs`, `eval_suite_research.rs`, `eval_suite_comprehension.rs`, `eval_suite_reporting.rs`, `eval_suite_retention.rs`, `eval_suite_rollback.rs`, `test_secure_execution.rs`, `test_session_persistence.rs`, `tool_execution.rs`, `tool_runtime_contracts.rs`, `security_guardrails.rs`, `web_research_adversarial.rs`, `runtime_profile_watchdog.rs`, `runtime_profile_watchdog_validation.rs`, `os_diagnostics_integration.rs`, `diagnostic_validation.rs`, `gsd_orchestration_validation.rs`, `plugin_sdk_ide_bridge_validation.rs`, `context_integration.rs`, `audit_log_mvp.rs`, `streaming_tui_refinement.rs`

**Runtime data (generated, not committed):**
- `models/` — GGUF model files (downloaded by `setup.py`)
- `logs/` — runtime logs + `audit.db`
- `.helix/` — `helix_context.db` (symbol index/memory), `backups/` (snapshots) — created at runtime under the workspace root (`main.rs:636-640`, `main.rs:627`)
- `misc/architecture_*.dot` — regenerated each session (`main.rs:652-658`)

## Naming Conventions

**Files:**
- Rust: `snake_case.rs`; module files mirror module tree (`agent-rs/src/agent_core/tool_runtime.rs` = `agent_core::tool_runtime`)
- Python: `snake_case.py` (`scripts/start_server.py`, `scripts/model_install.py`)
- Tests: Rust `snake_case.rs` with feature-area names (`eval_suite_security.rs`, `test_secure_execution.rs`); Python `test_<module>.py` (`tests/test_model_install.py`)
- Web: `PascalCase.tsx` for components (`App.tsx`, `main.tsx`); Vite/TS configs `kebab-case` (`vite.config.ts`, `tailwind.config.js`)

**Directories:**
- `snake_case` for source dirs (`agent_core/`, `web_research/`, `web-ui/`); `scripts/` and `tests/` are the only top-level generic dirs
- Rust crate name uses hyphens (`agent-rs`), binary `helix-agent`, lib `agent_rs`

**Rust types/functions:**
- Types: `PascalCase` (`ChatMessage`, `ToolRuntime`, `PermissionRequester`, `AuditStore`, `ContextEngine`)
- Functions/vars: `snake_case` (`build_tools_payload`, `detect_server_flavor`, `send_with_recovery`)
- Enums: `PascalCase` with explicit discriminants where needed (`ServerFlavor`, `WatchdogState`, `Provenance`, `Phase`)
- Serde wire naming: `#[serde(rename_all = "camelCase")]` for tool schemas (`tools.rs:15`), `#[serde(tag = "type", content = "payload")]` for `ToolLifecycle` events

**Python:**
- Modules/constants: `UPPER_SNAKE` for config constants (`MODEL_NAME`, `GPU_LAYERS`, `SERVER_PORT`); `snake_case` functions
- Dataclasses: `PascalCase` (`ModelEntry`)

## Where to Add New Code

**New Feature (agent capability):**
- Primary code: `agent-rs/src/agent_core/` (new submodule `foo/` with `mod.rs` facade) or `agent-rs/src/tools.rs` if it's a tool
- Register the module in `agent-rs/src/agent_core/mod.rs` and `agent-rs/src/lib.rs`
- Wire shared singletons in `agent-rs/src/main.rs` startup block (`main.rs:608-649`) and pass them into `run_llm_loop_tui`/`chat_handler` signatures
- Tests: `agent-rs/tests/<feature>_validation.rs` following the `*_validation.rs` naming pattern

**New Tool:**
- Implementation + schema: `agent-rs/src/tools.rs` (derive `JsonSchema`, add to `create_default_registry()`)
- If it needs execution policy: extend `agent-rs/src/security/policy.rs` tier handling
- Test: `agent-rs/tests/tool_runtime_contracts.rs` or `eval_suite_tool_call.rs`

**New UI mode:**
- Frontend (TUI): `agent-rs/src/tui.rs` + new file under `agent-rs/src/tui/`
- Web endpoint: `agent-rs/src/server.rs` router (`server.rs:90-97`) + handler
- Web frontend: `web-ui/src/App.tsx` (single-page) or new component file in `web-ui/src/`

**New Python helper:**
- `scripts/<name>.py` with `snake_case` name; import via `sys.path` insertion pattern used by `start.py:9-10`/`setup.py:1164`
- Config additions: `scripts/config.py` (constants + optional `HELIX_*` env override)
- Tests: `tests/test_<name>.py`

**Utilities:**
- Rust shared helpers: `agent-rs/src/utils.rs`
- Rust wire types: `agent-rs/src/types.rs`
- Python shared helpers: `scripts/config.py` or a new `scripts/` module

## Special Directories

**`agent-rs/target/`:**
- Purpose: Cargo build artifacts (debug/release, fingerprints, incremental)
- Generated: Yes
- Committed: No (git-ignored)

**`llama.cpp/`:**
- Purpose: Upstream llama.cpp source, cloned by `setup.py` if missing (`setup.py:497-503`)
- Generated: No (vendored upstream; `llama.cpp/build/` is generated)
- Committed: Yes (source), build output not committed

**`models/`:**
- Purpose: Downloaded GGUF model weights
- Generated: Yes (by `setup.py`/`scripts/model_install.py`)
- Committed: No

**`logs/`:**
- Purpose: Server stdout/stderr logs, PID file, SQLite audit DB
- Generated: Yes (at runtime; `os.makedirs(LOG_DIR)` in `scripts/config.py:434`)
- Committed: No

**`.helix/`:**
- Purpose: Runtime workspace state — `helix_context.db` (symbols/memory/web-research evidence) and `backups/` (repair snapshots)
- Generated: Yes (`main.rs:636-640`, `main.rs:627`)
- Committed: No

**`misc/`:**
- Purpose: Generated architecture diagram exports (SVG + DOT)
- Generated: DOT files regenerated per session (`main.rs:652-658`); SVGs are committed artifacts
- Committed: Yes (SVGs)

**`.planning/`:**
- Purpose: GSD workflow artifacts (`codebase/`, `phases/`, `research/`, `debug/`)
- Generated: Yes (by GSD commands)
- Committed: Yes (planning documents)

**`.github/workflows/`:**
- Purpose: CI — `test-python` (pytest on Python 3.11) and `test-rust` (`cargo test --manifest-path agent-rs/Cargo.toml`)
- Generated: No
- Committed: Yes

---

*Structure analysis: 2026-08-18*