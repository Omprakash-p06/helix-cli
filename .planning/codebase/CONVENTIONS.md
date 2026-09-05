# Coding Conventions

**Analysis Date:** 2026-09-05

## Project Overview

Helix CLI is a polyglot system composed of Python (orchestration and setup), Rust (core agent, tool runtime, security sandbox, and revenue recovery engine), and TypeScript/React (web frontend). Each language domain maintains clear internal conventions.

---

## Python Conventions

### Naming Patterns
- **Files:** `snake_case.py` (e.g. `start_server.py`, `system_check.py`, `download_model.py`).
- **Tests:** `test_*.py` prefixed flat files in `tests/` (e.g. `test_qwen_config.py`).
- **Functions:** `snake_case` (e.g. `detect_specs`, `scan_models_directory`). Private helper functions are prefixed with an underscore `_` (e.g. `_safe_int`, `_parse_parameter_count`).
- **Constants:** `UPPER_SNAKE_CASE` (e.g. `SERVER_PORT`, `PROJECT_DIR`, `DEFAULT_MODELS`). Immutable sets use `frozenset`.
- **Classes:** `PascalCase` with `@dataclass(frozen=True)` used for structured data models (e.g. `ModelEntry`).

### Code Style & Structure
- **Indentation:** 4 spaces per indent level.
- **Shebang:** Executable scripts begin with `#!/usr/bin/env python3`.
- **Type Hints:** Standard library `typing` hints (`Optional`, `Dict`, `List`, `Tuple`, `Any`) used across public signatures.
- **Imports:** Grouped in three blocks:
  1. Standard library (`os`, `sys`, `subprocess`, `pathlib`, `json`, `time`)
  2. Third-party packages (`requests`, `openai`, `huggingface_hub`, `pytest`, `tqdm`)
  3. Local imports using the project root pattern:
     ```python
     PROJECT_ROOT = Path(__file__).parent.parent.absolute()
     SCRIPTS_DIR = PROJECT_ROOT / "scripts"
     if str(SCRIPTS_DIR) not in sys.path:
         sys.path.insert(0, str(SCRIPTS_DIR))
     import config
     ```

### Error Handling & Output
- **Status Indicators:** Console output relies on visual status tags:
  - `[!]` — Errors and warnings
  - `[✓]` — Successful verification or completion
  - `[i]` — Informational status updates
- **Exit Codes:** Clean exits use `sys.exit(0)`; unrecoverable faults invoke `sys.exit(1)` after logging an error message.
- **Network Requests:** Explicit `response.raise_for_status()` on HTTP calls.

---

## Rust Conventions (`agent-rs/`)

### Naming Patterns
- **Files & Modules:** `snake_case.rs` (e.g. `tool_runtime.rs`, `events.rs`, `demo.rs`).
- **Types & Enums:** `PascalCase` (e.g. `PaymentEvent`, `PolicyEngine`, `ToolResult`).
- **Enum Variants:** `PascalCase` (e.g. `AllowRetry`, `Escalate`, `OfferAlternativeMethod`).
- **Functions & Methods:** `snake_case` (e.g. `process_batch`, `validate_chain`, `diagnose`).
- **Constants:** `UPPER_SNAKE_CASE` (e.g. `DEFAULT_TIMEOUT_SECS`).

### Language Edition & Attributes
- **Edition:** Rust 2024 (`edition = "2024"` in `agent-rs/Cargo.toml`).
- **Derives:** Structs derive `Debug`, `Clone`, `Serialize`, `Deserialize`. Domain enums additionally derive `PartialEq, Eq, Hash`.
- **Async Execution:** Async functions leverage `tokio::main` for entry points and `tokio::test` for integration tests.
- **Shared State:** Shared state across async tasks uses `Arc<tokio::sync::Mutex<T>>` or `Arc<std::sync::Mutex<T>>`.

### Error Handling
- **Result Propagation:** Functions return `Result<T, E>` with explicit custom error types implementing `std::fmt::Display` and `std::error::Error`.
- **The `?` Operator:** Used consistently for error propagation across fallible functions.
- **Fallback Defaults:** Nullable fields use `unwrap_or_default()` or `Option::unwrap_or` rather than raw unwraps in library code.
- **Typed Domain Errors:** Subsystems define domain-specific error enums (e.g. `AdapterError`, `SecurityError`).

### Razorpay Revenue Recovery Subsystem Conventions (`agent-rs/src/razorpay/`)
- **Domain Types First:** All core types reside in `agent-rs/src/razorpay/events.rs` and are re-exported by `mod.rs`. Components depend on domain models, avoiding circular inter-component coupling.
- **Paise for Currency:** All monetary values are represented as integer paise using `u64` (e.g. ₹500.00 is represented as `50000`) with explicit `// in paise` annotations. Conversion to INR is performed only at presentation boundaries (`amount as f64 / 100.0`).
- **Deterministic Policy Separation:** `PolicyEngine` implements pure, deterministic business logic over `FailureCategory`, amount boundaries, and attempt thresholds. The probabilistic AI diagnosis is never permitted to execute financial transactions directly without passing through `PolicyEngine` gates.
- **Cryptographic Chaining:** Audit records in `FinancialAuditLedger` chain hashes using SHA-256 (`Sha256::digest(format!("{}{}", prev_hash, record_id))`), maintaining tamper-evident integrity across all payment events.
- **Seeded Determinism:** Simulators and datasets accept integer seeds and utilize a SplitMix64 generator (`SimpleRng`) to produce 100% reproducible benchmark batches.

---

## TypeScript / React Conventions (`web-ui/`)

- **Component Files:** `PascalCase.tsx` (e.g. `App.tsx`).
- **Utility Files:** `camelCase.ts`.
- **Styling:** Tailwind CSS utility classes embedded directly within JSX elements.
- **Streaming UI:** Server-Sent Events (SSE) parsed iteratively through `fetch` response body streams.

---

## Cross-Cutting Patterns

### Configuration Single Source of Truth
- `scripts/config.py` acts as the primary source of truth for runtime constants.
- `agent-rs/src/config.rs` reads configuration from the Python runtime during initialization.
- All environment variable overrides follow the `HELIX_*` prefix convention (e.g. `HELIX_SERVER_PORT`, `HELIX_MODEL_NAME`).

---

*Convention analysis: 2026-09-05*
