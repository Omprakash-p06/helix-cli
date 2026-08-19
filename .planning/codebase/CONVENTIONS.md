# Coding Conventions

**Analysis Date:** 2026-08-19

## Overview

The repo is a three-language monorepo ("Helix" local AI agent):
- **Python** — installer, launcher, and server bootstrap: `setup.py`, `start.py`, `scripts/*.py`
- **Rust** — agent orchestrator/TUI/API in `agent-rs/` (edition 2024)
- **TypeScript/React** — web UI in `web-ui/` (Vite 8 + React 19)

Each sub-project follows its language's native conventions; there is no cross-language shared style guide. `git log` shows conventional-commit messages (`feat(scope):`, `fix(scope):`, `docs(scope):`, `test(scope):`, `chore(scope):`) — follow that style for commits.

## Python Conventions

Source: `setup.py`, `start.py`, `scripts/*.py`, `tests/*.py`

### Naming Patterns

**Files:** `snake_case.py` — e.g. `start_server.py`, `model_install.py`, `helix_branding.py`

**Functions:** `snake_case` with descriptive action verbs — `run_cmd`, `find_llama_server_binary`, `resolve_backend_hint`, `apply_runtime_overrides`. Private helpers prefixed `_` — `_measure_token_speed_once`, `_cuda_candidate_gpu_layers`, `_parse_int_env` (`tests/eval.py`).

**Variables:** `snake_case`. Local values lowercase (`selected_model`, `llama_bin`), module constants `UPPER_SNAKE` (`DEFAULT_MODELS`, `KOBOLD_URLS`, `MIN_USER_CONTEXT_SIZE` in `setup.py`; `TRUSTED_MODELS`, `MODELS_DIR`, `STAGING_DIR` in `scripts/model_install.py`).

**Types:** Python 3 type hints with `typing` — `Dict[str, Any]`, `Optional[Dict[str, Any]]` (`scripts/model_install.py:8`). Modern usage prefers lowercase builtins (`Path`, `str`).

### Code Style

- **Strings:** Double quotes for all string literals and f-strings — `f"  $ {quote_cmd(cmd)}"` (`setup.py:55`), `f'MODEL_NAME = "{selected_model["name"]}"'` (`setup.py:1038`).
- **Indentation:** 4 spaces.
- **Blank lines:** Two blank lines between top-level defs; one inside classes.
- **No formatter config** (no `black`, `ruff`, `isort`, `pyproject.toml`, or `setup.cfg` detected). Keep the existing look: double quotes, 4-space indent, blank lines between defs.
- **No line-length enforcement** — files contain long lines (e.g. `setup.py:1195`).

### Import Organization

1. stdlib first (`os`, `sys`, `subprocess`, `json`, `time`, `from pathlib import Path`)
2. third-party (`requests`, `tqdm`)
3. project modules (`from model_install import ...`, `from scripts import config`)

Separate groups with blank lines. Project modules are imported **after a `sys.path.insert` bootstrap** at the top of each entry script/test — see `setup.py:1114-1116`, `start.py:13-14`, and every test in `tests/`.

### Environment-Configurable Values

Runtime behavior is parameterized via `HELIX_*` environment variables with safe defaults — this is a core convention:

```python
MIN_USER_CONTEXT_SIZE = int(os.environ.get("HELIX_MIN_CONTEXT_SIZE", "4096"))  # setup.py:26
JUDGE_URL = os.environ.get("HELIX_JUDGE_URL", "http://127.0.0.1:8080/v1/chat/completions")  # tests/eval.py:9
```

Pattern: `os.environ.get("HELIX_X", "<safe default>")`, validated with `try/except ValueError` falling back to the default (`tests/eval.py:10-13`, `setup.py:819-824`). Use this pattern when adding configurable knobs.

### Error Handling

- **User-facing warnings:** `print("[!] ...")` prefix for warnings/errors, `print("  ...")` for progress/indented detail, `print("  [i] ...")` for info (`start.py`, `setup.py`). Keep this bracket-prefix vocabulary: `[!]` error, `[i]` info, `[✓]`/`[x]` success/failure.
- **Fatal conditions:** `sys.exit(1)` after printing the reason — never `raise` for expected setup failures (`setup.py:490`, `setup.py:543`, `start.py:52`).
- **Transient/external failures:** `try/except Exception` with graceful fallback — `hf_repo_search` returns `[]` on error (`setup.py:295-308`), `wait_for_server` returns `False` (`setup.py:573-582`).
- **Cleanup on exit:** `try/finally` with `stop_process(proc)` and file-handle close (`setup.py:764-771`, `setup.py:941-948`).
- **Bare `except Exception`** is used deliberately to avoid crashing on non-critical paths; include a comment explaining why when it isn't obvious (`setup.py:1120-1122`).

### Logging

- **No logging framework** — plain `print()` to stdout, subprocess output redirected to timestamped files under `logs/` (`start_llama_server` writes `logs/{tag}_{timestamp}.{stdout,stderr}.log`, `setup.py:607-619`).
- `errors="replace"` + `encoding="utf-8"` on all log file handles (`setup.py:613-614`, `start.py:263-264`).

### Comments

- Explain **why**, not what — e.g. `# Keep setup preflight lightweight by default. Override via env for full suite runs.` (`setup.py:932`), `# Do not hard-block setup on non-admin shells...` (`setup.py:89-90`).
- Module/function docstrings used for the top-level purpose (`setup.py:2-12`), and occasionally for test intents. `# noqa: F401` used for intentional unused imports (`setup.py:99-100`).

### Function Design

- Small focused helpers; the installer logic in `setup.py` is decomposed into ~30 single-purpose functions.
- Keyword arguments used for calls with many params — `enforce_token_speed(llama_bin=..., model_path=..., cpu_threads=...)` (`setup.py:1303-1313`).
- Functions return booleans/values rather than raising for expected failure modes.

### Module Design

- Entry scripts guard with `if __name__ == "__main__": main()` (`setup.py:1354`, `start.py` is top-level-script style, `tests/eval.py:191`).
- `scripts/config.py` is a **generated module** — `setup.py` rewrites it via regex replacement or regenerates it whole (`generate_config`, `setup.py:1025-1108`). Treat it as generated; edit the generator, not the file.
- Importable helpers live in `scripts/`; tests reach them by inserting the dir into `sys.path`.

## Rust Conventions

Source: `agent-rs/src/**/*.rs`, `agent-rs/tests/*.rs`. Edition 2024 (`agent-rs/Cargo.toml:4`). Quality gates: `cargo clippy -- -D warnings` and `cargo test` must exit 0 (recorded in `.planning/STATE.md`).

### Naming Patterns

**Files:** `snake_case.rs` matching the module name — `audit.rs`, `watchdog.rs`, `tools.rs`; directory modules `agent_core/mod.rs`, `agent_core/web_research/{classifier,planner,store,synthesizer,worker,sanitize}.rs`.

**Functions:** `snake_case` — `expose_think_blocks`, `blocked_command_reason`, `verify_chain`. Test fns use `test_*` prefix or requirement-scenario prefixes (`sc5_*`, `TOOL-01`-style inside doc comments).

**Types/Structs:** `UpperCamelCase` — `AuditStore`, `AuditEvent`, `ToolRequest`, `PermissionTier`, `EvalResult` (`agent-rs/src/audit.rs:8-29`, `agent-rs/src/eval.rs:6-12`).

**Enum variants:** `UpperCamelCase` — `PermissionTier::ReadOnly`, `PolicyDecision::Allow`.

**Trait impls:** `impl Trait for Type` with `#[async_trait::async_trait]` for async traits (`agent-rs/src/tui/approval.rs:8-9`).

### Code Style

- **Formatting:** `rustfmt` defaults (no `rustfmt.toml` present). 4-space indent, single-line guards on short `if let` chains using let-chains (`agent-rs/src/tui/approval.rs:11-14`).
- **Linting:** `clippy` with `-D warnings` treated as a hard gate. Use targeted `#[allow(clippy::too_many_arguments)]` for deliberately long signatures (`agent-rs/src/audit.rs:81`) rather than broad allows.
- **Trailing commas** in multiline calls/struct literals; `collect::<Vec<_>>()` and `format!` used per std idiom.

### Import Organization

1. `use crate::...` (internal) first
2. external crates alphabetized — `use rusqlite::{params, Connection, Result}; use serde::{Deserialize, Serialize}; use sha2::{Digest, Sha256}; use std::...` (`agent-rs/src/audit.rs:1-6`).

### Error Handling

- **No anyhow/thiserror** in dependencies — use std `Result<T, E>` with the underlying error type (`rusqlite::Result`, `reqwest::Error`), `?` propagation, and `map_err`/`expect_err` where needed.
- **Library code returns `Result`**, callers decide: `AuditStore::new(path) -> Result<Self>` (`agent-rs/src/audit.rs:32`).
- **Internal errors stringified** at the boundary: `ToolResult { success: false, output: format!("Error retrieving logs: {}", e) }` (`agent-rs/src/tools.rs:962-965`).
- **`expect` with a message** is the norm in tests and for invariant violations — `AuditStore::new(db_path).expect("Failed to create AuditStore")` (`agent-rs/tests/audit_log_mvp.rs:12`).
- **Panic-free library paths preferred** — regexes initialized once via `OnceLock::get_or_init(...).expect("valid regex")` since the pattern is a constant (`agent-rs/src/agent_core/web_research/sanitize.rs:7-20`).
- Security checks return structured decisions rather than panicking — `PolicyDecision::{Allow, Deny, RequireApproval}`.

### Logging

- **No tracing/log crate** — `eprintln!` for stderr diagnostics (`agent-rs/src/tui/approval.rs:15`), plain returns for structured output. TUI progress goes through `tui.rs` / `tui/*` state.

### Comments

- `///` doc comments on public items and test functions (`agent-rs/src/lib.rs:21-33`, `agent-rs/tests/tool_execution.rs:9`).
- `//!` module-level docs on integration-test files describing what requirement set they validate (`agent-rs/tests/eval_suite_security.rs:1-2`).
- Inline `//` comments explain security rationale and edge cases (`agent-rs/src/audit.rs:104`, `agent-rs/src/agent_core/web_research/sanitize.rs:24-39`).
- Requirement IDs are cited in comments — `/// TOOL-01: Async tool execution via spawn_blocking` (`agent-rs/tests/tool_execution.rs:5-7`).

### Function Design

- Signatures stay explicit; structs are passed by value/ref rather than global state.
- Async via `tokio` — `#[tokio::test]` for async tests, `spawn_blocking` for blocking work (`agent-rs/src/tui/approval.rs:26-31`).
- Configuration via typed structs with sensible `Default` impls (`BackendCapabilities::default()` in `agent-rs/src/config.rs:271-277`).

### Module Design

- `src/lib.rs` is the public surface — flat `pub mod` list + selective `pub use` re-exports (`agent-rs/src/lib.rs:1-19`).
- Domain modules grouped in folders with `mod.rs`: `agent_core/`, `agent_core/{diagnostics,routing,web_research,repair}/`, `security/`, `context/`, `tui/`.
- Inline unit tests live at the bottom of each file under `#[cfg(test)] mod tests { use super::*; }` — 34 occurrences across `agent-rs/src/`.
- Integration tests in `agent-rs/tests/*.rs` exercise public API via `use agent_rs::...`.
- Internal-module testing trick when needed: `#[path = "../src/audit.rs"] mod audit;` (`agent-rs/tests/audit_log_mvp.rs:1-2`).

## TypeScript/React Conventions (web-ui/)

Source: `web-ui/src/App.tsx`, `web-ui/src/main.tsx`, `web-ui/src/index.css`. Vite 8 + React 19, TypeScript `strict: true` (`web-ui/tsconfig.app.json:20`).

### Naming Patterns

**Files:** `PascalCase.tsx` for components (`App.tsx`), `camelCase.tsx` for entry points (`main.tsx`).

**Functions/Components:** `camelCase` functions, `PascalCase` components (`function App()`), `handleSubmit` for event handlers (`web-ui/src/App.tsx:26`).

**Variables:** `camelCase` — `setMessages`, `isProcessing`, `assistantContent`, `bottomRef`.

**Types:** `PascalCase` type aliases — `SSEEvent`, `AppMessage` (`web-ui/src/App.tsx:5-14`).

### Code Style

- **Semicolons and quotes are inconsistent:** `App.tsx` uses semicolons + single quotes; `main.tsx` and `eslint.config.js` omit semicolons and use single quotes. Match the file you are editing; prefer no-semicolon style in new files (matches `main.tsx`/config files).
- **Tailwind CSS** utility classes for all styling — no CSS modules; `index.css` holds tailwind directives.
- Indentation: 2 spaces.

### Linting

- ESLint flat config `web-ui/eslint.config.js` — `@eslint/js` recommended + `typescript-eslint` recommended + `react-hooks` flat recommended + `react-refresh` vite config; ignores `dist`.
- `npm run lint` = `eslint .`; `npm run build` = `tsc -b && vite build` (`web-ui/package.json:8-9`).
- Strict compiler flags: `noUnusedLocals`, `noUnusedParameters`, `noFallthroughCasesInSwitch`, `erasableSyntaxOnly`, `noUncheckedSideEffectImports` (`web-ui/tsconfig.app.json:20-25`).

### Error Handling

- `try/catch/finally` around async work; `console.error` for failures, graceful degradation — SSE parse errors caught per-line so one bad event doesn't kill the stream (`web-ui/src/App.tsx:82-93`).
- Early return guards: `if (!input.trim() || isProcessing) return;` (`web-ui/src/App.tsx:28`).

### Import Organization

1. React hooks: `import { useState, useRef, useEffect } from 'react';`
2. Third-party: `react-markdown`, `lucide-react` icons (one grouped import: `import { Send, TerminalSquare, ... } from 'lucide-react'`)
3. Local styles/modules: `import './index.css'`, `import App from './App.tsx'` (with explicit `.tsx` extension per `allowImportingTsExtensions`).

## Cross-Cutting Conventions

- **Config via env vars:** `HELIX_*` env vars across all three layers (`HELIX_JUDGE_URL`, `HELIX_SERVER_PORT`, `HELIX_MIN_TOK_S`, `HELIX_RUNTIME_PROFILE`, ...). New knobs follow `HELIX_` prefix + validated default.
- **Local-first:** Everything binds `127.0.0.1`; ports default 8080/8082 (see `scripts/config.py` SERVER_PORT, `setup.py` benchmark ports). Pick a free port with `pick_open_port` / `find_free_port` before binding.
- **Generated artifacts committed alongside source:** `scripts/config.py` is generated by `setup.py`; `agent-rs/eval-results.json` and `tests/benchmark_results.md` are generated by eval runs. Edit generators, not artifacts.

---

*Convention analysis: 2026-08-19*
