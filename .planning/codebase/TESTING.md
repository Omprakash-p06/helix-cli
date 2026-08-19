# Testing Patterns

**Analysis Date:** 2026-08-19

## Overview

The repo has **two independent test suites** (Python pytest + Rust cargo test) and **no tests for the web UI**. There is also a custom LLM-judged eval harness. No CI pipeline exists (`.github/` is empty); quality gates are enforced manually per-phase via `pytest tests/ -q` and `cargo test --package agent-rs -q` / `cargo clippy -- -D warnings` (see `.planning/STATE.md:28`).

## Python Test Suite (pytest)

### Test Framework

**Runner:** pytest (no version pinned; no `pyproject.toml`/`pytest.ini`/`conftest.py` — defaults only). `.pytest_cache/` confirms pytest has been run from the repo root.

**Assertions:** plain `assert` statements (pytest style) — no unittest `assertX` methods.

**Run Commands:**
```bash
pytest tests/ -q                                  # Full Python suite (52 tests green per phase-10 summary)
pytest tests/test_qwen_config.py -q               # Single file
pytest tests/test_model_discovery.py tests/test_qwen_config.py tests/test_download_model.py -q   # Subset
python -m pytest tests/test_qwen_config.py tests/test_system_check.py -q
```

### Test File Organization

**Location:** all tests in `tests/`, named `test_<target>.py` — e.g. `tests/test_model_install.py` tests `scripts/model_install.py`.

**Import bootstrap convention (no conftest):** every test file re-inserts the scripts dir into `sys.path` at module top:

```python
PROJECT_ROOT = Path(__file__).parent.parent.absolute()
SCRIPTS_DIR = PROJECT_ROOT / "scripts"
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))
```

(`tests/test_model_install.py:9-12`). New test files must replicate this block. Two variants exist: inserting `scripts/` (`tests/test_model_install.py`) and inserting the repo root to use `from scripts import onboarding_profile` (`tests/test_onboarding_profile.py:4-8`).

### Test Structure

**Suite organization:** either module-level `test_*` functions (majority) or classes named `Test<Subject>` grouping related cases with `test_*` methods (`tests/test_model_discovery.py:19`, `tests/test_download_model.py:18`). Docstrings on classes describe the requirement covered (e.g. `"""Tests for MOD-02: Dynamic Model Discovery"""`).

**Patterns:**
- **Isolation via `tmp_path` + `monkeypatch`** — never touch real `models/` or real config:

```python
def test_install_model_spec_checksum_failure(tmp_path, monkeypatch):
    monkeypatch.setattr("model_install.MODELS_DIR", tmp_path / "models")
    monkeypatch.setattr("model_install.STAGING_DIR", tmp_path / "models" / ".staging")
    monkeypatch.setattr("model_install.download_model_to_staging", lambda spec, **kwargs: dummy_model)
    assert install_model_spec(spec) is False
```

(`tests/test_model_install.py:49-74`)

- **Env isolation:** `monkeypatch.setenv("HELIX_...", ...)` to drive `apply_runtime_overrides` and assert config mutation (`tests/test_start_server_runtime_profile_validation.py:10-29`).
- **Parameterization** for table-driven cases:

```python
@pytest.mark.parametrize("vram, expected_quantization, expected_backend_hint, expected_gpu_layers", [
    (0, "Q4_K_M", "cpu", 0),
    (8, "Q4_K_M", "cuda", 24),
    (24, "Q8_0", "cuda", -1),
])
def test_qwen_27b_variant_selection_by_vram(vram, ...):
    entry = config.build_model_entry("Qwen-3.6-27B-MoE", vram)
```

(`tests/test_qwen_config.py:15-29`)

- **Side-effect-free config tests:** tests import `config` and reset module globals to known values before calling the function under test (`tests/test_start_server_runtime_profile.py:30-43`).

### Mocking

**Framework:** stdlib `unittest.mock` (`patch`, `MagicMock`) — not pytest-mock.

**Patterns:**
```python
from unittest.mock import patch, MagicMock

@patch("download_model._api")
@patch("download_model._repo_info")
def test_returns_gguf_files_only(self, mock_repo_info, mock_api):
    mock_sibling_gguf = MagicMock()
    mock_sibling_gguf.rfilename = "model-Q4_K_M.gguf"
    ...
    mock_repo_info.return_value = mock_repo_obj
    result = list_repo_files("test/repo")
    assert len(result) == 1
```
(`tests/test_download_model.py:26-52`)

**What to Mock:** HuggingFace API clients, downloads, and subprocess/network boundaries (`download_model._api`, `model_install.download_model_to_staging`).

**What NOT to Mock:** config-parsing logic, pure functions, and integrity checks — those run for real (e.g. `verify_model_integrity` against real `hashlib` in `tests/test_model_install.py:33-41`).

### Fixtures and Factories

- No `conftest.py` — fixtures are defined inline in test files:
  - `tmp_path` (built-in) for all filesystem work.
  - `monkeypatch` (built-in) for env vars and module attributes.
  - One custom fixture example: `temp_models_dir(tmp_path)` in `tests/test_model_install.py:22-31` (largely superseded by direct `monkeypatch.setattr` usage).

### Coverage

- **No coverage tool configured** (no `pytest-cov` config, no `--cov` in any script). Coverage is not enforced; per-phase plans track test counts instead.

### Test Types

- **Unit tests:** the bulk of `tests/` — pure logic, config mapping, model integrity, env-override behavior.
- **Live/integration:** `tests/test_accuracy.py` — standalone script (not pytest) that hits a **running** local server at `http://127.0.0.1:8080/v1/chat/completions` and asserts tool-call accuracy; exits 1 on failure, prints `[ ✓ ]`/`[ ✗ ]` per case. Run manually after starting the stack.
- **Eval harness:** `tests/eval.py` + dataset `tests/dataset.json` — LLM-judged benchmark (see "Eval Harness" below).

## Rust Test Suite (cargo test)

### Test Framework

**Runner:** built-in `cargo test` (lib + integration). `[dev-dependencies]` in `agent-rs/Cargo.toml:66-69`: `tempfile = "3.10"`, `mockall = "0.13"`, `mockito = "1.4"`.

**Run Commands:**
```bash
cargo test --package agent-rs -q                          # Full Rust suite
cargo test --package agent-rs config -q                   # Filter by module/name substring
cargo test --package agent-rs --lib security::policy      # Lib unit tests only
cargo test --package agent-rs --test diagnostic_validation # Single integration test file
cargo test --package agent-rs web_research -q
cargo clippy -- -D warnings                                # Lint gate — must exit 0
cargo test --package agent-rs -- --nocapture               # Show output
```

Phase docs show targeted invocation patterns: `cargo test --package agent-rs context::indexer::benchmark_symbol_lookup_under_3s -p agent-rs --release 2>&1 | Select-String "FAILED"` (`.planning/phases/08-.../08-02-PLAN.md:470`).

### Test File Organization

**Two complementary layers:**

1. **Inline unit tests** — `#[cfg(test)] mod tests { use super::*; }` at the bottom of 34 source files across `agent-rs/src/` (e.g. `src/config.rs:237-278`, `src/tools.rs:969-998`, `src/eval.rs:23-38`, `src/tui/approval.rs:40-72`).
2. **Integration tests** — `agent-rs/tests/*.rs` (29 files), named by concern: `audit_log_mvp.rs`, `tool_execution.rs`, `security_guardrails.rs`, `context_integration.rs`, `eval_suite_*.rs`, `*_validation.rs`. These import the public crate: `use agent_rs::security::policy::{PermissionTier, PolicyContext, TrustLevel};` (`agent-rs/tests/test_secure_execution.rs:3`).

**Internal-module access trick** when a module is not public:
```rust
#[path = "../src/audit.rs"]
mod audit;
use audit::AuditStore;
```
(`agent-rs/tests/audit_log_mvp.rs:1-4`)

### Test Structure

**Suite organization:** plain `#[test] fn test_*` functions; `mod` blocks group related tests with section comments referencing requirement IDs (`agent-rs/tests/tool_execution.rs:11`, `:91`). Eval-suite tests use scenario-prefixed names (`sc5_*`, `sc6_*` in `agent-rs/tests/eval_suite_security.rs`).

**Async tests** use tokio:
```rust
#[tokio::test]
async fn secure_runtime_logs_safe_and_blocked_commands() { ... }
```
(`agent-rs/tests/test_secure_execution.rs:37`)

**Typical unit-test shape:**
```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_tool_permission_tier_values_map_correctly() {
        assert_eq!(PermissionTier::from_config_value("read_only"), Some(PermissionTier::ReadOnly));
    }
}
```
(`agent-rs/src/config.rs:247-261`)

### Mocking

**Framework:** `mockall` (dev-dependency). Used for trait mocking:

```rust
mock! {
    pub Requester {}
    #[async_trait::async_trait]
    impl PermissionRequester for Requester {
        async fn request_permission(&self, request: PermissionRequest) -> PermissionResponse;
    }
}

#[tokio::test]
async fn test_permission_requester_mock() {
    let mut mock = MockRequester::new();
    mock.expect_request_permission()
        .with(predicate::eq(request_clone))
        .times(1)
        .returning(|_| PermissionResponse::Allow);
    ...
}
```
(`agent-rs/src/tui/approval.rs:46-71`)

**mockito** is declared for HTTP server mocking (web research tests) but no `mockito::` usage found in the current tree.

**What NOT to mock:** real sandbox/policy logic runs against real inputs; external daemons (docker) are detected at runtime and the test skips:

```rust
fn docker_available() -> bool { ... }
if !docker_available() {
    eprintln!("Skipping secure execution test because docker is unavailable.");
    return;
}
```
(`agent-rs/tests/test_secure_execution.rs:10-42`)

### Fixtures and Factories

- `tempfile` dev-dependency available for temp dirs; current DB-backed tests instead use nanosecond-timestamped temp paths: `std::env::temp_dir().join(format!("helix-secure-execution-{unique}.db"))` (`agent-rs/tests/test_secure_execution.rs:29-35`) and cwd-relative `test_audit*.db` cleaned up in a `let _ = fs::remove_file(...)` at test end (`agent-rs/tests/audit_log_mvp.rs:9,39`).
- **Artifacts:** DB files and `eval-results.json` are gitignored (`agent-rs/agent-rs/.gitignore:9-13`).

### Platform Guarding

Tests with OS-specific behavior are gated at compile time:
```rust
#[test]
#[cfg(not(target_os = "windows"))] // relies on POSIX /etc diagnostic paths
fn search_system_files_allows_benign_diagnostic_paths() { ... }
```
(`agent-rs/src/tools.rs:973-978`) — and runtime-availability checks for daemons (docker) as above.

### Cross-Language Integration Tests

Some Rust tests assert against **Python source** by reading it:
```rust
fn read(path: &str) -> String { fs::read_to_string(path).expect("source file must exist") }

#[test]
fn sc6_blocklist_defined_in_python_config() {
    let cfg = read("../scripts/config.py");
    assert!(cfg.contains("BLOCKLIST"), "BLOCKLIST must exist in scripts/config.py");
}
```
(`agent-rs/tests/eval_suite_security.rs:8-9,57-63`) — note the relative path `../scripts/config.py` assumes `cargo test` runs with `agent-rs/` as CWD.

## Eval Harness (LLM-Judged Benchmarks)

**Location:** `tests/eval.py` + `tests/dataset.json` (29 tasks with `category`, `eval_criteria`) + `src/eval.rs` (Rust-side `EvalResult` type).

**Flow (`tests/eval.py`):**
1. Run the compiled `agent-rs` binary in one-shot mode against each dataset prompt: `subprocess.run([AGENT_BIN, "--prompt", prompt], timeout=300)`.
2. Send the agent trajectory + criteria to a judge LLM (`HELIX_JUDGE_URL`, default local OpenAI-compatible endpoint) and get PASS/FAIL.
3. Write a Markdown report to `tests/benchmark_results.md`.

**Env knobs:** `HELIX_EVAL_MAX_TASKS` (default 4 for setup preflight), `HELIX_EVAL_CATEGORIES` (comma-separated filter), `HELIX_JUDGE_TIMEOUT_S` (180), `AGENT_BIN` (binary override) (`tests/eval.py:53-54,9-13`).

**Rust eval suites:** `agent-rs/tests/eval_suite_*.rs` (e2e, security, rollback, retention, research, reporting, comprehension, tool_call, deterministic_first) are cargo tests that emit `EvalResult`s and can write `agent-rs/eval-results.json` (gitignored).

**Setup integration:** `setup.py` invokes the Python eval preflight after install when `HELIX_RUN_AGENTIC_PREFLIGHT` is set or the user opts in (`setup.py:882-948,951-960`).

## Coverage

- **No coverage enforcement** anywhere: no pytest-cov, no tarpaulin/llvm-cov, no coverage thresholds in plans. Verification is "exit 0" of the full suites plus targeted acceptance-test commands per phase.

## Common Patterns Reference

**Async/await testing (Rust):**
```rust
#[tokio::test]
async fn test_name() { ... }
```

**Error-path testing (Rust):**
```rust
let err = enforce_sandbox("/etc/shadow").expect_err("/etc/shadow should be blocked");
assert!(err.contains("SECURITY VIOLATION"));
```
(`agent-rs/src/tools.rs:982-984`)

**Error-path testing (Python):**
```python
with pytest.raises(ValueError, match="No .gguf files found"):
    list_repo_files("test/repo")
```
(`tests/test_download_model.py:103-104`)

## Test Coverage Gaps

- **web-ui/ has zero tests** — no test runner, no `*.test.*`/`*.spec.*` files, no vitest/jest dependency. The UI (SSE streaming, markdown rendering, approval UI) is untested. Priority: High if UI changes are planned.
- **`scripts/config.py` is generated** — its tests are lock-in tests against current generated state (`tests/test_qwen_config.py`, `tests/test_system_check.py`); regenerating config can break them by design.
- **`test_accuracy.py` and `eval.py` require a live running server** — not runnable in CI-like environments; no mocking path.
- **Python tests mutate `os.environ` directly** in `tests/test_start_server_runtime_profile.py:14-20` (no monkeypatch) — can leak between tests if run out of order.

---

*Testing analysis: 2026-08-19*
