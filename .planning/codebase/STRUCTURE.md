# Codebase Structure

**Analysis Date:** 2026-08-19

## Directory Layout

```
helix-cli/
├── start.py                # One-command launcher (Python bootstrap)
├── setup.py                # First-time setup installer (hardware detect, llama.cpp build, config gen)
├── 03-VALIDATION.md        # Validation checklist doc
├── README.md               # Project overview, quick start, modes
├── .gitignore
├── .github/
│   └── workflows/ci.yml    # CI: pytest tests/ + cargo test agent-rs
├── .helix/                 # Runtime SQLite context DB (gitignored)
│   ├── helix_context.db
│   ├── helix_context.db-shm
│   └── helix_context.db-wal
├── .planning/              # GSD planning state (codebase docs, phases, milestones, research)
├── scripts/                # Python helpers (config, server launcher, model install, branding)
├── agent-rs/               # Rust agent (orchestrator, tools, TUI, context engine)
│   ├── Cargo.toml          # Crate manifest (edition 2024, bin helix-agent + lib agent_rs)
│   ├── src/                # Rust source (see below)
│   └── tests/              # 27 Rust integration test files (eval_suite_* etc.)
├── web-ui/                 # React 19 + Vite + Tailwind web interface
│   ├── package.json
│   ├── vite.config.ts
│   ├── index.html
│   └── src/                # App.tsx (chat UI), main.tsx (entry), CSS
├── llama.cpp/              # Vendored llama.cpp build tree (gitignored, built by setup.py)
├── models/                 # GGUF model files (gitignored)
├── logs/                   # Runtime logs + server.pid + audit.db (gitignored)
├── misc/                   # Exported architecture graphs (architecture_YYYY-MM-DD.dot) (gitignored)
├── tests/                  # Python pytest suite + eval dataset
└── .pytest_cache/          # pytest cache (gitignored)
```

## Directory Purposes

**Root (`/`):**
- Purpose: Python bootstrap + top-level docs + cross-language glue
- Contains: `start.py`, `setup.py`, `README.md`, `03-VALIDATION.md`
- Key files: `start.py` (full-stack launcher), `setup.py` (installer)

**`scripts/`:**
- Purpose: Python runtime helpers imported by `start.py`/`setup.py` and executed by the Rust agent via config bridge
- Contains: Configuration, server launcher, model management, onboarding, branding
- Key files:
  - `scripts/config.py` — single source of truth for runtime constants (ports, GPU layers, model catalog, prompts, blocklist). Also the target of the Rust `AppConfig` bridge
  - `scripts/start_server.py` — launches `llama-server` (primary) or KoboldCPP (fallback)
  - `scripts/download_model.py`, `scripts/model_install.py` — GGUF acquisition
  - `scripts/system_check.py` — preflight hardware/software checks
  - `scripts/onboarding_profile.py` — persisted user preference profile
  - `scripts/helix_branding.py` — ASCII logo
  - `scripts/helix.py` — small CLI entry (`python scripts/helix.py`)
  - `scripts/build_zip.py` — packaging
  - `scripts/start_server.sh`, `scripts/start_agent.sh` — shell launchers

**`agent-rs/`:**
- Purpose: The Rust agent — all orchestration, tools, security, context, UIs
- Contains: `src/` (library + binary), `tests/` (integration tests), `Cargo.toml`, `eval-results.json` (gitignored)
- Key files: `Cargo.toml` (bin `helix-agent` + lib `agent_rs`), `src/main.rs`

**`agent-rs/src/` (core flat modules):**
- Purpose: Top-level orchestration modules
- Contains:
  - `main.rs` — binary entry; config bridge usage, mode dispatch, LLM loops (terminal + TUI), tool dispatch, slash commands (2123 lines)
  - `lib.rs` — library root; re-exports all modules + shared helpers `critic_message`, `expose_think_blocks`
  - `config.rs` — `AppConfig`, `BackendCapabilities`, Python bridge
  - `tools.rs` — `Tool` trait, `ToolRegistry`, 13 built-in tools
  - `types.rs` — `ChatMessage`, `ChatResponse`, `Choice`, `ServerFlavor`, `PermissionRequester`, `Provenance`
  - `server.rs` — axum web API (`/chat` SSE, `/health`, `/v1/*`)
  - `tui.rs` — ratatui renderer + `TuiAction`/`TuiEvent` + `run_tui` (2075 lines)
  - `input.rs` — rustyline REPL editor
  - `stream.rs` — SSE parser
  - `tokens.rs` — `TokenCounter`
  - `audit.rs` — hash-chained SQLite `AuditStore`
  - `watchdog.rs` — server restart policy + PID ownership
  - `runtime_profile.rs` — CPU-first runtime profiles
  - `session.rs` — conversation save/load (JSON)
  - `utils.rs` — output cleanup helpers
  - `eval.rs` — `EvalResult` type for eval scenarios

**`agent-rs/src/agent_core/`:**
- Purpose: Sub-agent subsystems (the "brain" modules)
- Contains:
  - `mod.rs` — declares submodules
  - `tool_runtime.rs` — `ToolRuntime` (async execution envelope), `ToolResult`, `ToolRequest`, `ToolLifecycle`
  - `guardian.rs` — multi-agent voting (`Guardian`, `GuardianVote`, quorum)
  - `routing/` — `classifier.rs` (regex `RoutingClassifier`), `mod.rs` (capability structs + `RoutingDecision`)
  - `diagnostics/` — `system.rs` (OS stats), `logs.rs` (log collection incl. EVTX), `reasoning.rs` (hypothesis-based `DiagnosticEngine`)
  - `repair/` — `workflow.rs` (`SafetyLoop`), `snapshots.rs` (`SnapshotManager`), `tools.rs` (repair tools), `scoring.rs`
  - `web_research/` — `classifier.rs`, `planner.rs`, `worker.rs`, `store.rs` (SQLite evidence), `sanitize.rs` (SSRF guard), `synthesizer.rs`, `mod.rs` (`WebResearchPipeline`)

**`agent-rs/src/context/`:**
- Purpose: Context engineering layer (indexer → SQLite, retrieval, durable memory, skeleton, budget)
- Contains:
  - `mod.rs` — `ContextEngine` facade, `ContextQuery`, `ContextResult`, `MatchReason`, `ContextBudgetTier`
  - `indexer.rs` — tree-sitter symbol extraction into SQLite `symbol_cache`
  - `retrieval.rs` — `RetrievalEngine` with exact/substring/doc/graph matching
  - `memory.rs` — `MemoryEngine` (sessions, durable memory, edit ledger)
  - `skeleton.rs` — repo skeleton builder (signatures, budget-bounded)
  - `budget.rs` — token budget enforcement
  - `compaction.rs` — `compact_conversation_if_needed`

**`agent-rs/src/security/`:**
- Purpose: Security boundary
- Contains:
  - `mod.rs` — declares submodules
  - `policy.rs` — `PolicyContext`, `evaluate_tool_call`, permission tiers, command blocklist
  - `sandbox.rs` — `DockerSandbox` (containerized interpreters via bollard)
  - `capabilities.rs` — `Capability`, `CapabilitySet`

**`agent-rs/src/tui/`:**
- Purpose: TUI sub-modules
- Contains: `api.rs` (layout modes/state types), `approval.rs` (`InquirePermissionRequester`), `commands.rs` (palette commands), `events.rs` (key handling), `state.rs` (`TuiState`), `themes.rs`

**`agent-rs/tests/`:**
- Purpose: Rust integration tests (all named `<topic>.rs`, run with `cargo test`)
- Contains: `eval_suite_*.rs` (deterministic_first, e2e, research, retention, rollback, security, tool_call, reporting, comprehension), `security_guardrails.rs`, `tool_execution.rs`, `tool_runtime_contracts.rs`, `test_secure_execution.rs`, `test_session_persistence.rs`, `context_*.rs`, `diagnostic_validation.rs`, `os_diagnostics_integration.rs`, `routing_capability_validation.rs`, `runtime_profile_watchdog*.rs`, `streaming_tui_refinement.rs`, `token_counter_validation.rs`, `audit_log_mvp.rs`, `correctness_fixes_validation.rs`, `plugin_sdk_ide_bridge_validation.rs`, `web_research_adversarial.rs`, `gsd_removal_validation.rs`

**`web-ui/`:**
- Purpose: Optional browser frontend
- Contains: `src/App.tsx` (entire chat UI), `src/main.tsx` (entry), `src/App.css`, `src/index.css`, `src/assets/`, `public/`
- Config: `package.json`, `vite.config.ts`, `tailwind.config.js`, `postcss.config.js`, `eslint.config.js`, `tsconfig*.json`, `index.html`

**`tests/`:**
- Purpose: Python pytest suite + eval data
- Contains: `test_*.py` mirroring `scripts/` modules, `eval.py`, `dataset.json`

**`misc/`:**
- Purpose: Exported artifacts (gitignored)
- Contains: `architecture_*.dot` graphs exported by the context indexer at startup, older `*.svg` diagrams

## Key File Locations

**Entry Points:**
- `start.py`: Full-stack launcher (Python)
- `setup.py`: First-time setup (Python)
- `scripts/start_server.py`: Model server only (Python)
- `agent-rs/src/main.rs`: Agent binary entry (Rust, `cargo run` / `cargo run -- --audit-query` / `--prompt`)
- `agent-rs/src/lib.rs`: Library entry (Rust)
- `web-ui/src/main.tsx`: React entry (via Vite)

**Configuration:**
- `scripts/config.py`: All runtime constants (ports, model catalog, VRAM detection, GPU layers, prompts, danger list)
- `agent-rs/src/config.rs`: Rust-side typed config + Python bridge
- `web-ui/package.json`, `web-ui/vite.config.ts`, `web-ui/tailwind.config.js`: Frontend build config
- `.github/workflows/ci.yml`: CI pipeline

**Core Logic:**
- `agent-rs/src/main.rs`: LLM loops (terminal + TUI), tool dispatch, slash commands, watchdog recovery
- `agent-rs/src/server.rs`: Web-mode LLM loop + axum routes
- `agent-rs/src/tools.rs`: Tool registry and built-in tool implementations
- `agent-rs/src/agent_core/tool_runtime.rs`: Async tool execution pipeline
- `agent-rs/src/security/policy.rs`: Permission/command policy engine
- `agent-rs/src/context/mod.rs`: ContextEngine facade
- `agent-rs/src/audit.rs`: Audit trail

**Testing:**
- `agent-rs/tests/`: Rust integration tests
- `tests/`: Python pytest tests

## Naming Conventions

**Files:**
- Rust source: `snake_case.rs` — top-level modules single words (`config.rs`, `tools.rs`, `tui.rs`); submodules folder + `mod.rs` facade (e.g., `src/agent_core/tool_runtime.rs`, `src/context/mod.rs`)
- Rust tests: descriptive `snake_case.rs` in `agent-rs/tests/` — `tool_runtime_contracts.rs`, `security_guardrails.rs`, `eval_suite_e2e.rs`; older ones prefixed `test_` (`test_secure_execution.rs`)
- Python: `snake_case.py` — `start_server.py`, `download_model.py`, `onboarding_profile.py`; tests `test_<module>.py`
- Web: `PascalCase.tsx` for components (`App.tsx`), `camelCase.ts` for config (`vite.config.ts`, `tailwind.config.js`), `main.tsx` entry

**Directories:**
- `snake_case` throughout (`agent_core`, `web_research`, `runtime_profile`)
- Crate/module directory mirrors module tree: `src/<module>/` for nested modules (`src/context/`, `src/security/`, `src/tui/`, `src/agent_core/`)

**Rust items:**
- Types/structs/enums: `PascalCase` (`ToolRuntime`, `ContextEngine`, `AuditStore`, `ServerFlavor`, `RoutingDecision`)
- Traits: `PascalCase` (`Tool`, `PermissionRequester`, `LogProvider`)
- Functions/methods: `snake_case` (`build_tools_payload`, `compact_conversation_if_needed`, `maybe_boot_model_server`)
- Constants: `SCREAMING_SNAKE_CASE` (`INTERPRETER_COMMANDS`, `READ_FILE_MAX_CHARS`, `SLASH_COMMANDS`)
- Env vars: `HELIX_*` prefix (`HELIX_UI_MODE`, `HELIX_SERVER_PORT`, `HELIX_MODEL_NAME`, `HELIX_CONTEXT_SIZE`, `HELIX_EXEC_MODE`, `HELIX_RUNTIME_PROFILE`)

**Python items:**
- Module-level constants: `UPPER_SNAKE_CASE` (`SERVER_PORT`, `GPU_LAYERS`, `MODEL_CATALOG`, `DANGEROUS_COMMANDS`)
- Functions: `snake_case` (`build_model_entry`, `scan_models_directory`, `detect_gpu_vram_gb`)

## Where to Add New Code

**New Feature (agent capability):**
- Tool implementation: `agent-rs/src/tools.rs` (struct + `impl Tool`) or a new file under `agent-rs/src/agent_core/` if it's a subsystem; register in `create_default_registry()` (`agent-rs/src/tools.rs:157`)
- Tool execution/security wiring: `agent-rs/src/agent_core/tool_runtime.rs` (if lifecycle/audit hooks needed)
- Tests: `agent-rs/tests/<feature>_validation.rs` or `agent-rs/tests/eval_suite_<feature>.rs`

**New Subsystem (e.g., new agent_core module):**
- Create `agent-rs/src/agent_core/<name>/` with `mod.rs` facade + submodules
- Add `pub mod <name>;` to `agent-rs/src/agent_core/mod.rs`
- Re-export key types in the facade `mod.rs` (follow `web_research/mod.rs` pattern)

**New Config Setting:**
- Add constant to `scripts/config.py` (Python side is authoritative)
- Optionally surface in `AppConfig` in `agent-rs/src/config.rs` (extend the inline bridge script's `data` dict)
- Overridable via a `HELIX_*` env var read in `scripts/config.py` or `scripts/start_server.py` `apply_runtime_overrides()`

**New Slash Command (TUI):**
- Add to `SLASH_COMMANDS` list in `agent-rs/src/tui.rs:34`
- Handle in the `SystemCommand` match arm in `agent-rs/src/main.rs:902-1089` (terminal) and mirrored in the TUI loop

**New HTTP Endpoint (web mode):**
- Add route in `agent-rs/src/server.rs` `Router::new()` chain (`server.rs:99-106`); handler pattern follows `status_handler`/`tools_handler`

**New UI Mode:**
- Add mode branch in `agent-rs/src/main.rs` mode dispatch (currently web at `main.rs:704`, tui at `main.rs:772`, terminal default); wire `HELIX_UI_MODE` value in `start.py`

**New Python Helper Script:**
- `scripts/<snake_case>.py`, importable as `from scripts import <name>` from `start.py`/`setup.py`; add pytest file `tests/test_<name>.py`

**New Model Profile:**
- Add entry to `_static_model_catalog()` in `scripts/config.py` (`variants` with min_vram_gb ladder)

**New Architecture Doc / Graph:**
- Architecture graphs are auto-exported to `misc/architecture_YYYY-MM-DD.dot` by the context indexer (`agent-rs/src/main.rs:661-667`); no manual edits

## Special Directories

**`.helix/`:**
- Purpose: Runtime SQLite databases (context index, durable memory) + backups
- Generated: Yes (by `ContextEngine` at startup)
- Committed: No (gitignored)

**`llama.cpp/`:**
- Purpose: Vendored C++ inference engine build tree
- Generated: Yes (cloned/built by `setup.py`)
- Committed: No (gitignored)

**`models/`:**
- Purpose: Downloaded GGUF model files
- Generated: Yes (via `setup.py`/`scripts/download_model.py` or manual)
- Committed: No (gitignored)

**`logs/`:**
- Purpose: Runtime logs (`start_server.stdout.log`, `start_server.stderr.log`), `server.pid`, `audit.db`
- Generated: Yes
- Committed: No (gitignored)

**`misc/`:**
- Purpose: Auto-exported architecture graphs + historical diagrams
- Generated: Yes (exported by context indexer at startup)
- Committed: No (gitignored)

**`.planning/`:**
- Purpose: GSD planning state (codebase maps, phases, milestones, research, requirements)
- Generated: Yes (by GSD workflow)
- Committed: Yes (except `.planning/debug/*.md`)

**`.pytest_cache/`:**
- Purpose: Python test cache
- Generated: Yes
- Committed: No (gitignored)

---

*Structure analysis: 2026-08-19*
