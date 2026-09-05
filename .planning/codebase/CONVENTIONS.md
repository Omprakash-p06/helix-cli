# Coding Conventions

**Analysis Date:** 2026-09-05

## Project Overview

Helix CLI is a polyglot project combining Python (scripts/tests), Rust (agent-rs), and TypeScript/React (web-ui). Conventions vary by language. There is no unified linting/formatting configuration across the repo — each subproject follows its own conventions.

---

## Python Conventions

### Naming Patterns

**Files:**
- `snake_case.py` for all scripts and test files (e.g., `start_server.py`, `test_qwen_config.py`)
- Test files prefixed with `test_` (e.g., `test_accuracy.py`, `test_model_discovery.py`)
- Module scripts use descriptive names matching their function (e.g., `model_install.py`, `onboarding_profile.py`)

**Functions:**
- `snake_case` with descriptive names (e.g., `detect_specs`, `resolve_model_ref`, `build_model_entry`)
- Private helpers prefixed with `_` (e.g., `_safe_int`, `_parse_parameter_count`, `_normalise_command`)
- `main()` function as entry point for executable scripts

**Variables:**
- `snake_case` for locals and parameters (e.g., `models_dir`, `current_tokens`)
- `UPPER_SNAKE_CASE` for module-level constants (e.g., `PROJECT_DIR`, `MODELS_DIR`, `BLOCKLIST`, `SERVER_HOST`, `SERVER_PORT`)
- `frozenset` for immutable collections (e.g., `BLOCKLIST`)

**Types:**
- `PascalCase` for classes and dataclasses (e.g., `ModelEntry`)
- Type hints used throughout with `from typing import Any, Dict, List, Optional, Tuple`
- `Path` from `pathlib` for file paths, preferred over string paths

### Code Style

**Formatting:**
- No formatting tool configuration detected (no `.prettierrc`, `ruff.toml`, `pyproject.toml` with `[tool.black]` or `[tool.ruff]`)
- Manual formatting; consistent 4-space indentation
- Line length is not enforced but typically kept under 120 characters
- Double-quoted strings used predominantly

**Shebangs:**
- All executable scripts start with `#!/usr/bin/env python3`

**Imports:**
- Standard library first (`os`, `sys`, `subprocess`, `platform`, `shutil`, `time`, `json`)
- Third-party imports next (`requests`, `tqdm`, `openai`, `huggingface_hub`, `pytest`)
- Local imports last, using `sys.path.insert(0, str(SCRIPTS_DIR))` pattern to enable imports
- Pattern:
  ```python
  PROJECT_ROOT = Path(__file__).parent.parent.absolute()
  SCRIPTS_DIR = PROJECT_ROOT / "scripts"
  if str(SCRIPTS_DIR) not in sys.path:
      sys.path.insert(0, str(SCRIPTS_DIR))
  import config
  ```

**Docstrings:**
- Mixed usage — some functions have docstrings, many do not
- Module-level docstrings present in some files (e.g., `eval.py`, `model_install.py`)
- When present, docstrings are triple-quoted and describe purpose/parameters

**Type Hints:**
- Function signatures include type annotations (e.g., `def detect_gpu_vram_gb() -> Optional[int]:`)
- Dataclasses used for structured data: `@dataclass(frozen=True)` for immutable models (e.g., `ModelEntry`)
- `Optional[T]` for nullable values, `Dict[str, Any]` for dynamic dictionaries

### Error Handling

**Patterns:**
- `try/except` with `pass` for silent failures on non-critical operations (e.g., `except Exception: pass`)
- `sys.exit(1)` for fatal errors at the end of processing functions
- `sys.exit(0)` for clean exits and help display
- `RuntimeError` raised for setup failures with descriptive messages prefixed by `[!]`
- Print-based logging throughout: `[!]` for errors, `[✓]` for success, `[i]` for info
- `result.raise_for_status()` for HTTP errors in `requests` calls
- `except (FileNotFoundError, OSError, subprocess.SubprocessError)` for specific OS errors

**Anti-patterns:**
- Broad `except Exception` clauses are common, masking specific errors
- `sys.exit()` calls inside functions rather than returning error codes
- Silent exception swallowing with bare `pass` in some except blocks

### Logging

**Approach:**
- `print()` statements throughout all modules — no logging framework configured
- Log prefixes used for severity: `[!]` (error), `[✓]` (success), `[i]` (info), `[⚠️]` (warning)
- No `logging` module usage detected in Python scripts
- Format strings use f-strings: `f"  {variable}"`

### Module Design

**Exports:**
- No `__all__` declarations found
- Module-level constants and functions serve as the public API
- `if __name__ == "__main__":` guard on all executable scripts

**Barrel Files:**
- Not used. Each module is imported directly via `sys.path` manipulation
- `config.py` serves as a central configuration module imported by many others

---

## Rust Conventions

### Naming Patterns

**Files:**
- `snake_case.rs` for source files (e.g., `audit.rs`, `config.rs`, `utils.rs`)
- `mod.rs` for module declarations within directories
- Test files in `agent-rs/tests/` use `snake_case.rs` (e.g., `audit_log_mvp.rs`, `tool_execution.rs`)

**Functions:**
- `snake_case` for functions and methods (e.g., `append_event`, `detect_server_flavor`)
- `snake_case` for closures and local variables
- `snake_case` for async functions (e.g., `async fn send_with_retry(...)`)

**Types:**
- `PascalCase` for structs and enums (e.g., `AuditStore`, `ServerFlavor`, `ChatMessage`)
- `snake_case` for enum variants (e.g., `LlamaCpp`, `KoboldCpp`, `Unknown` — actually PascalCase here too, consistent with Rust convention)
- Generic type parameters use single uppercase letters (`T`, `E`)

**Constants:**
- `UPPER_SNAKE_CASE` for static constants (e.g., `static TUI_HTTP_CONNECT_FAILS`)

### Code Style

**Formatting:**
- No `rustfmt.toml` or `clippy.toml` configuration detected
- Rust Edition 2024 (`edition = "2024"` in `Cargo.toml`)
- Uses `let` bindings with type annotations on complex types
- Method chaining with `.method()` style

**Imports:**
- `use` statements at top of each file, grouped by crate
- `use std::sync::Arc` for shared ownership
- `use async_trait::async_trait` for async trait methods
- Nested imports with `crate::module::item` paths
- Wildcard imports avoided in most cases, used sparingly in test modules

**Attributes:**
- `#[derive(Debug, Clone, Serialize, Deserialize)]` on structs
- `#[derive(Serialize, Deserialize, Debug, Clone)]` with serde derives
- `#[derive(..., PartialEq, Eq, Hash)]` + `#[allow(non_camel_case_types)]` on domain enums (e.g., razorpay `FailureCategory` in `src/razorpay/events.rs`)
- `#[async_trait::async_trait]` for async trait methods
- `#[allow(clippy::too_many_arguments)]` for functions with many parameters
- `#[cfg(test)] mod tests` for inline test modules
- `#[tokio::main]` for async main functions
- `#[tokio::test]` for async integration tests (10 test files in `agent-rs/tests/`)
- `#[path = "../src/audit.rs"] mod audit;` in legacy integration test files to import source modules directly (newer suites import the public `agent_rs::` library API instead)

**Ownership & Borrowing:**
- `&str` for string references, `String` for owned strings
- `Option<T>` used extensively for nullable values
- `Result<T, E>` for fallible operations
- `.unwrap()` and `.expect()` commonly used in application code (not just tests)
- `Mutex<Connection>` for thread-safe shared state

### Error Handling

**Patterns:**
- `Result<T, Box<dyn std::error::Error>>` for top-level main functions
- `Result<..., rusqlite::Result>` for database operations
- `?` operator for error propagation
- `eprintln!()` for error messages printed to stderr
- `.expect("descriptive message")` for unrecoverable errors
- `unwrap_or_default()` for fallback values
- `match` expressions for handling `Option` and `Result`

**Anti-patterns:**
- Heavy use of `.unwrap()` in application code risks panics
- Broad `except Exception` equivalents not present in Rust, but `.ok()` calls sometimes ignore errors

### Module Organization

**Structure:**
- `src/lib.rs` declares all modules with `pub mod` statements
- `src/main.rs` is the binary entry point using `use agent_rs::{...}`
- Feature modules in subdirectories: `agent_core/`, `context/`, `security/`, `tui/`, `razorpay/`
- Each subdirectory has `mod.rs` for module declarations
- Re-exports in `lib.rs` for public API: `pub use types::{ChatMessage, ChatResponse, ...}`, `pub use razorpay::{...}` via `src/razorpay/mod.rs`

### Razorpay Subsystem Conventions (`agent-rs/src/razorpay/`)

- **Domain types first**: all shared models live in `events.rs` (`PaymentEvent`, `PaymentBatch`, `FailureCategory`, `PolicyDecision`, `Diagnosis`, …) and are re-exported from `mod.rs`; consumers depend on types, not on each other
- **Money as integer paise** (`u64`) with inline `// in paise` comments; currency is `"INR"`
- **Typed errors**: `AdapterError` enum with `Display` + `std::error::Error` impls; returned as `Result<_, AdapterError>` from adapter/tool boundaries (`adapters/razorpay.rs`)
- **Deterministic rules**: `PolicyEngine` encodes policy as ordered if-else rule chain over `FailureCategory`; no magic numbers outside `PolicyConfig::default()`
- **Hash-chained records**: `AuditRecord`s derive `previous_hash`/`current_hash` via `Sha256(record_id + previous_hash)`; append-only writes to SQLite `FinancialAuditLedger`
- **Builder-style test fixtures**: `default_payment_event()` + `payment_event_with_reason(reason)` (struct-update `..default()`), `create_test_audit_record()` in `tests/razorpay_validation.rs`
- **Seeded determinism in simulators**: `Simulator`/`EvaluationDataset` accept a seed and use SplitMix64 (`SimpleRng`) so eval results reproduce

---

## TypeScript/React Conventions (web-ui)

### Naming Patterns

**Files:**
- `kebab-case` for config files (e.g., `tsconfig.app.json`, `vite.config.ts`)
- `PascalCase.tsx` for React components
- `camelCase.ts` for utility/logic files

**Configuration:**
- ESLint configured via `eslint.config.js`
- TypeScript strict mode enabled
- TailwindCSS with `tailwind.config.js`
- Vite as the build tool

---

## Cross-Cutting Patterns

### Configuration

**Environment Variables:**
- `HELIX_*` prefix for all environment configuration (e.g., `HELIX_GPU_LAYERS`, `HELIX_CONTEXT_SIZE`, `HELIX_JUDGE_URL`)
- Environment variable overrides checked at runtime: `os.environ.get("VAR_NAME", default)`
- Default values provided via `os.environ.get()` with fallback constants

**Config File Pattern:**
- Python: `scripts/config.py` generates `MODEL_NAME`, `GPU_LAYERS`, `CONTEXT_SIZE`, etc. as module-level constants
- Rust: `config::AppConfig::load_from_python()` reads Python config at startup
- `scripts/config.py` is the single source of truth for runtime configuration

### File Paths

**Project Structure:**
- `scripts/` — Python runtime scripts (config, server launcher, model install)
- `tests/` — Python test files (pytest)
- `agent-rs/src/` — Rust source code
- `agent-rs/tests/` — Rust integration tests
- `llama.cpp/` — Submodule for LLM inference engine
- `web-ui/` — React frontend
- `models/` — Downloaded model files
- `logs/` — Runtime log files
- `.helix/` — Persistent data (context DB, sessions)

**Path Resolution:**
- Python: `Path(__file__).parent.parent.absolute()` to get project root
- Rust: Relative path resolution with `std::path::Path::new()` checking multiple candidate locations
- Shell: `$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)` for script directory

---

## Conventions Summary

| Aspect | Python | Rust | TypeScript |
|--------|--------|------|------------|
| Formatting | None detected | None detected | ESLint |
| Linting | None detected | Clippy (implied) | ESLint |
| Test Framework | pytest | cargo test | — |
| Imports | `sys.path.insert` | `use` statements | ES modules |
| Error Handling | `sys.exit()` + print | `Result` + `?` | — |
| Logging | `print()` | `println!`/`eprintln!` | — |
| Config | `scripts/config.py` | `AppConfig` struct | — |

---

*Convention analysis: 2026-09-05*
