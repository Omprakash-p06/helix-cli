# Coding Conventions

**Analysis Date:** 2026-08-18

## Overview

The repo is a polyglot project with **three independent convention sets** that must not be mixed:

| Area | Language | Location | Enforced By |
|------|----------|----------|-------------|
| Setup / launcher / helpers | Python 3.10+ | `setup.py`, `start.py`, `scripts/*.py` | None (no linter/formatter configured) |
| Agent core | Rust (edition 2024) | `agent-rs/src/**`, `agent-rs/tests/**` | rustfmt (default), clippy (ad-hoc `#[allow]`) |
| Web UI | TypeScript + React 19 | `web-ui/src/**` | `eslint.config.js` + `tsc -b` (strict) |

## Naming Patterns

### Python (`scripts/*.py`, `setup.py`, `start.py`)

- **Modules:** `snake_case.py` — e.g. `scripts/start_server.py`, `scripts/system_check.py`
- **Functions:** `snake_case`, imperative verbs — `find_free_port()`, `scan_models_directory()`, `apply_runtime_overrides()`
- **Private helpers:** `_snake_case` leading underscore — `_safe_int()`, `_parse_int_env()`, `_estimate_vram_gb()` in `scripts/config.py`
- **Constants:** `UPPER_SNAKE_CASE` at module top — `PROJECT_DIR`, `MODELS_DIR`, `SERVER_PORT`, `TIER_CONFIGS`, `BLOCKLIST` (see `scripts/config.py`, `scripts/system_check.py`)
- **Classes:** `PascalCase` — `ModelEntry` dataclass in `scripts/config.py`
- **Type hints:** Required on public signatures — `Optional[float]`, `List[Dict[str, str]]` from `typing` (see `scripts/download_model.py:6`, `scripts/config.py:6`)

### Rust (`agent-rs/src/**`)

- **Modules:** `snake_case.rs`, one concept per file — `security/policy.rs`, `context/budget.rs`
- **Functions:** `snake_case` — `validate_command()`, `evaluate_command_risk()`, `escape_breakout_delimiter()`
- **Types:** `PascalCase` — `AuditEvent`, `PolicyContext`, `ServerFlavor`
- **Enums:** `PascalCase` with `PascalCase` variants — `PermissionResponse::{Allow, Deny}`, `Provenance::{Workspace, System, Research, Untrusted}`
- **Constants:** `SCREAMING_SNAKE` — `TUI_HTTP_CONNECT_FAILS` in `agent-rs/src/main.rs:15`
- **Structs:** `#[derive(Debug, Clone, Serialize, Deserialize)]` everywhere (see `agent-rs/src/types.rs:4`, `agent-rs/src/audit.rs:8`)
- **Traits:** `PascalCase` — `PermissionRequester` in `agent-rs/src/types.rs:48`

### TypeScript/React (`web-ui/src/**`)

- **Files:** lowercase kebab-case — `App.tsx` (component), `main.tsx`, `index.css`
- **Components:** `PascalCase` functions — `export default function App()` in `web-ui/src/App.tsx:16`
- **Types:** `PascalCase` `type` aliases — `SSEEvent`, `AppMessage` in `web-ui/src/App.tsx:5-14` (uses `type`, not `interface`)
- **State/handlers:** `camelCase` — `handleSubmit`, `setMessages`, `isProcessing`

## Code Style

### Python

- **Formatting:** No formatter config (no `pyproject.toml`, `setup.cfg`, `.flake8`, `ruff`, `black`). Formatting is manual: 4-space indent, two blank lines between top-level defs.
- **Imports:** stdlib first, then third-party, then local modules — no enforced blank-line groups, but a consistent single block:
  ```python
  import os
  import sys
  from pathlib import Path
  import requests
  from scripts.helix_branding import print_helix_logo
  ```
  (`start.py:1-10`)
- **Docstrings:** Module-level triple-quoted docstrings for purpose (`setup.py:2-12`); function docstrings in double-backtick style (`find_model_preset` in `scripts/download_model.py:59`).
- **Line length:** ~100 columns observed (no enforced limit).

### Rust

- **Formatting:** Default rustfmt (no `rustfmt.toml`). 4-space indent, max width 100.
- **Imports:** grouped `use` statements, `crate::` paths explicit — `use crate::security::policy::PolicyContext;` (`agent-rs/src/main.rs:7`)
- **Doc comments:** `///` on all public items — `types.rs`, `lib.rs`, `audit.rs` use them consistently for behavior contracts.
- **Let-chains:** Edition 2024 let-chains used freely — `if let Some(...) = ... && let Some(reason) = blocked_command_reason(command)` (`agent-rs/src/tui/approval.rs:11-13`)
- **Clippy:** Suppressed selectively with `#[allow(clippy::too_many_arguments)]` rather than restructured (`agent-rs/src/audit.rs:77`).
- **Serde:** `skip_serializing_if = "Option::is_none"` on optional fields (`agent-rs/src/types.rs:7-14`).

### TypeScript/React

- **Formatting:** Single quotes, semicolons, no trailing commas in function args; 2-space indent (`web-ui/src/App.tsx`)
- **Linting:** `eslint.config.js` (flat config) — `js.configs.recommended` + `tseslint.configs.recommended` + `react-hooks` + `react-refresh`, browsers globals, ignores `dist`
- **TypeScript strictness:** `tsconfig.app.json` sets `"strict": true`, `noUnusedLocals`, `noUnusedParameters`, `verbatimModuleSyntax`, `noFallthroughCasesInSwitch` — the build (`tsc -b && vite build`) enforces these
- **Styling:** Tailwind utility classes inline in JSX (`className="flex flex-col h-screen bg-zinc-950..."`); no CSS modules or styled-components
- **React 19:** function components + hooks (`useState`, `useRef`, `useEffect`); no class components

## Import Organization

### Python (`scripts/*.py`, `start.py`)

1. stdlib (`os`, `sys`, `subprocess`, `pathlib`)
2. third-party (`requests`, `tqdm`, `huggingface_hub`)
3. local sibling modules (`config`, `system_check`, `onboarding_profile`)

Local imports are made importable via `sys.path.insert(0, ...)` at module top — both in source (`scripts/system_check.py:15-18`) and in every test file (`tests/test_system_check.py:5-8`). This is the established pattern for cross-script imports; keep it.

### Rust

1. External crates alphabetically (`axum::`, `reqwest::`, `serde::`, `tokio::`)
2. `crate::` self-paths, alphabetically grouped (`agent-rs/src/server.rs:16-23`)

### TypeScript

1. React hooks first, then libraries (`react-markdown`, `lucide-react`) — see `web-ui/src/App.tsx:1-3`
2. No path aliases configured (relative imports only); `@vitejs/plugin-react` used for JSX transform

## Error Handling

### Python

- **Pattern:** `try/except` with either `sys.exit(1)` on fatal setup errors or a graceful fallback value:
  ```python
  try:
      return int(float(value))
  except (TypeError, ValueError):
      return None
  ```
  (`scripts/config.py:31-37`)
- **Broad catches are the norm:** `except Exception:` used for non-fatal fallbacks (`start.py:69`, `start.py:300`), and even `except Exception: pass` for best-effort cleanup (`start.py:251`).
- **Missing-dependency guard:** import inside `try/except ImportError` with a printed install hint and `sys.exit(1)` (`scripts/download_model.py:8-12`).
- **Return conventions:** functions return `None`/`False`/sentinel on failure rather than raising, unless the caller needs the exception (`verify_model_integrity` returns bool, `install_model_spec` returns bool — `scripts/model_install.py`).
- **CLI pattern:** `def main() -> int:` + `argparse.ArgumentParser` + `if __name__ == "__main__": main()` (`scripts/download_model.py:208`, `scripts/system_check.py:841`).

### Rust

- **Pattern:** idiomatic `Result<T, E>` + `?` propagation; `main` returns `Result<(), Box<dyn std::error::Error>>` (`agent-rs/src/main.rs:577`).
- **No anyhow/thiserror:** the crate does NOT depend on `anyhow` or `thiserror` directly (they appear only as transitive deps). Errors use concrete types like `rusqlite::Result` (`agent-rs/src/audit.rs:1`) or stringified `Box<dyn Error>`.
- **Fallbacks:** `unwrap_or_default()` for non-critical time math (`agent-rs/src/audit.rs:92-95`).
- **Never-panicking library code:** all `.unwrap()`/`.expect()` calls are confined to tests; production code uses `match`/`if let` (`agent-rs/src/main.rs:22-30`).

### TypeScript

- `try/catch/finally` around async flows; errors surfaced via `console.error` (`web-ui/src/App.tsx:89-93`).
- Guard-clause early returns: `if (!input.trim() || isProcessing) return;` (`web-ui/src/App.tsx:28`).
- `throw new Error("No response body")` for stream-API contract violations (`web-ui/src/App.tsx:44`).

## Logging

### Python

- **Framework:** `print()`-based status reporting with markers — no `logging` module anywhere in `scripts/`:
  - `[!]` for warnings/errors
  - `[i]` for info
  - `[✓]` for success
  - e.g. `print("  [!] No .gguf models found in models directory.")` (`start.py:51`)
- Subprocess commands echoed as `$ <cmd>` (`setup.py:55`).

### Rust

- **Framework:** `println!`/`eprintln!` directly; no tracing/log crate in `Cargo.toml`. `eprintln!` for blocking messages (`agent-rs/src/tui/approval.rs:15`), `println!` for streaming output (`agent-rs/src/main.rs:52-59`).

### TypeScript

- `console.error` for caught errors only (`web-ui/src/App.tsx:83,90`).

## Comments

- **Python:** Module docstrings explain the WHAT/WHY (e.g. `setup.py:2-12`); `#` comments annotate intent ("Use tmp_path for MODELS_DIR and STAGING_DIR" — `tests/test_model_install.py:50`). TODO/FIXME: none found in Python.
- **Rust:** `///` doc comments on public items are the norm; `//` comments explain security intent (`agent-rs/src/security/policy.rs`). Only one TODO in the whole Rust tree: `agent-rs/src/context/indexer.rs:330` (`// TODO: extract doc comments in a follow-up`).
- **TypeScript:** Minimal `{/* ... */}` JSX comments for section labels ("Header", "Chat Area", "Input Area" — `web-ui/src/App.tsx:98,115,183`).

## Function Design

- **Python:** Functions are small and single-purpose (`start.py` helpers average < 25 lines); one big CLI script `scripts/system_check.py` is 853 lines but decomposed into helpers. Multi-return tuples used (`return True, "ready"` — `start.py:299`).
- **Rust:** Functions small; `append_event` is the notable exception (12 args, allowed via `#[allow(clippy::too_many_arguments)]` — `agent-rs/src/audit.rs:77`). Heavy use of `impl` blocks over free functions; a few free utility functions in `lib.rs` (`critic_message`, `expose_think_blocks`).
- **TypeScript:** One 200-line component (`App.tsx`) with inline async handler; no component decomposition beyond the single `App`.

## Module Design

### Rust (dominant architecture)

- **`lib.rs` is the module manifest** — every feature area is `pub mod` there (`agent-rs/src/lib.rs:1-17`); binary `main.rs` consumes the library crate.
- **Sub-module pattern:** each `agent_core/*` area has `mod.rs` re-exporting children (`agent-rs/src/agent_core/orchestration/mod.rs`, `agent-rs/src/security/mod.rs`).
- **Re-exports:** `pub use` for the commonly consumed items (`lib.rs:19`).
- **Barrel files:** yes — `mod.rs` files act as barrels; no `index.rs`.

### Python

- Scripts are flat modules under `scripts/`; `config.py` is the shared constants module imported by everything.
- No packages with `__init__.py` (verified — `scripts/` is a plain directory).

### TypeScript

- Single-entry app: `main.tsx` → `App.tsx`; no barrel/index re-exports.

## Anti-Conventions to Avoid

- **Do not add Python linting dependencies that require config files** — the repo has none; if a linter is introduced, place it in CI (`ci.yml`) not in the source tree.
- **Do not use `anyhow`/`thiserror` in Rust without discussion** — existing code uses concrete `Result` types.
- **Do not add a test framework to `web-ui` without a config precedent** — none exists today; `npm run lint` and `npm run build` are the only quality gates there.
- **Do not break the `sys.path.insert` test-import pattern** in Python tests — every test relies on it because `scripts/` is not a package.

---

*Convention analysis: 2026-08-18*
