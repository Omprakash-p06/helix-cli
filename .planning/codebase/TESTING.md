# Testing Patterns

**Analysis Date:** 2026-08-18

## Overview

Three separate test stacks exist — one per language. There is **no shared harness**, and the two primary stacks (pytest, cargo test) are run independently by CI.

## Test Framework

### Python (`tests/`)

**Runner:**
- pytest (9.0.3 observed in `.pytest_cache`; CI installs latest)
- Config: none — no `pytest.ini`, `pyproject.toml` `[tool.pytest]`, `setup.cfg`, or `conftest.py` anywhere in the repo

**Assertion Library:**
- Plain `assert` (pytest-style), `pytest.raises`, `pytest.mark.parametrize`

**Run Commands:**
```bash
python -m pytest tests/                    # Full suite (CI uses exactly this)
python -m pytest tests/test_download_model.py -k normalize -v   # Single file/filter
```

### Rust (`agent-rs/`)

**Runner:**
- cargo test (built-in test harness)
- Config: none beyond `[dev-dependencies]` in `agent-rs/Cargo.toml` (tempfile 3.10, mockall 0.13, mockito 1.4)

**Run Commands:**
```bash
cd agent-rs && cargo test                  # All unit + integration tests
cd agent-rs && cargo test --test eval_suite_security    # One integration suite
cd agent-rs && cargo test policy           # Filter by name substring
```

### Web (`web-ui/`)

- **No test framework.** No jest/vitest/playwright config, no `*.test.*`/`*.spec.*` files, and no test script in `web-ui/package.json`. Quality gates are `npm run lint` (eslint) and `npm run build` (`tsc -b && vite build`).

## Test File Organization

### Python

**Location:** `tests/test_*.py` at repo root — separate directory, not co-located.

```
tests/
├── test_accuracy.py                              # live-server benchmark (NOT pytest)
├── test_download_model.py
├── test_model_discovery.py
├── test_model_install.py
├── test_onboarding_profile.py
├── test_qwen_config.py
├── test_start_server_runtime_profile.py
├── test_start_server_runtime_profile_validation.py
├── test_system_check.py
├── eval.py                                       # LLM-judge benchmark harness (NOT pytest)
└── dataset.json                                  # eval.py fixtures
```

**Naming:** `test_<module>.py`; test functions `test_<behavior>`; test classes `Test<Feature>`.

**Boilerplate (every file):**
```python
PROJECT_ROOT = Path(__file__).parent.parent.absolute()
SCRIPTS_DIR = PROJECT_ROOT / "scripts"
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))
import config
import system_check
```
(`tests/test_system_check.py:5-11`) — there is no `conftest.py`, so this sys.path shim is repeated per file. Keep the pattern when adding tests.

### Rust

Two tiers:

1. **Inline unit tests** — `#[cfg(test)] mod tests` at the bottom of the source file itself. Present in **39 of ~55 source files** (`agent-rs/src/**`), e.g. `security/policy.rs:554`, `context/indexer.rs:417`, `tui/state.rs:489`, every `agent_core/*` submodule.
2. **Integration tests** — `agent-rs/tests/*.rs`, 23 files:
   ```
   agent-rs/tests/
   ├── audit_log_mvp.rs, context_integration.rs, diagnostic_validation.rs
   ├── eval_suite_{comprehension,e2e,reporting,research,retention,rollback,security,tool_call}.rs
   ├── gsd_orchestration_validation.rs, os_diagnostics_integration.rs
   ├── plugin_sdk_ide_bridge_validation.rs, runtime_profile_watchdog{,_validation}.rs
   ├── security_guardrails.rs, streaming_tui_refinement.rs
   ├── test_secure_execution.rs, test_session_persistence.rs
   ├── tool_execution.rs, tool_runtime_contracts.rs, web_research_adversarial.rs
   ```
   Integration tests import via the library crate: `use agent_rs::agent_core::web_research::sanitize::{...}` (`agent-rs/tests/web_research_adversarial.rs:5-7`).

## Test Structure

### Python suite organization

Class-based grouping for functions with many cases (`tests/test_download_model.py`):

```python
class TestListRepoFiles:
    """Test repository file listing functionality."""

    @patch("download_model._api")
    @patch("download_model._repo_info")
    def test_returns_gguf_files_only(self, mock_repo_info, mock_api):
        ...
        assert len(result) == 1
        assert result[0]["filename"] == "model-Q4_K_M.gguf"
```

Function-based for integration-ish cases (`tests/test_start_server_runtime_profile_validation.py`):

```python
def test_invalid_numeric_overrides_are_ignored(monkeypatch):
    config.BATCH_SIZE = 512
    monkeypatch.setenv("HELIX_BATCH_SIZE", "not-a-number")
    start_server.apply_runtime_overrides()
    assert config.BATCH_SIZE == 512
```

**Parameterization** (`tests/test_qwen_config.py:15`):
```python
@pytest.mark.parametrize("value,expected", [...])
def test_parse(value, expected): ...
```

**Fixture usage** (`tests/test_model_install.py:22`):
```python
@pytest.fixture
def temp_models_dir(tmp_path):
    models_dir = tmp_path / "models"
    staging_dir = models_dir / ".staging"
    models_dir.mkdir(); staging_dir.mkdir()
    return models_dir, staging_dir
```

### Rust unit test structure

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(tier: PermissionTier) -> PolicyContext { ... }   // local factory helper

    mod risk {                                               // nested submodules for grouping
        use super::*;

        #[test]
        fn dangerous_operator_denied() {
            let decision = evaluate_command_risk(
                &json!({"command": "git status && rm -rf /"}),
                &ctx(PermissionTier::FullExec),
            );
            assert!(
                matches!(decision, PolicyDecision::Deny { reason_code, .. } if reason_code == "OPERATOR_DENY")
            );
        }
    }
}
```
(`agent-rs/src/security/policy.rs:554-649`) — key traits: local `ctx()`/factory helpers, `matches!` with reason-code guards on enum payloads, nested `mod` blocks per feature.

### Rust integration test structure

```rust
#[tokio::test]
async fn test_tool_runtime_basic_execution() {
    let registry = Arc::new(tools::create_default_registry());
    ...
    assert_eq!(id, "test_1");
    assert!(result.success);
    assert!(result.output.contains("RAM"));
}
```
(`agent-rs/tests/tool_runtime_contracts.rs:10-45`) — note `#[tokio::test]` for async, plain `#[test]` otherwise. Adversarial suites use `//!` module docs to state the threat model (`agent-rs/tests/web_research_adversarial.rs:1-3`).

**Internal-module include pattern** (used when the module isn't re-exported by the lib):

```rust
#[path = "../src/types.rs"]
mod types;

mod session {
    include!("../src/session.rs");
}

use session::{has_latest, latest_path, load_latest, load_named, save_latest, save_named};
```
(`agent-rs/tests/test_session_persistence.rs:6-13`)

## Mocking

### Python

**Framework:** `unittest.mock` — `@patch` decorators + `MagicMock` (no pytest-mock plugin, though `monkeypatch` fixtures are used for env/paths).

**Patterns:**
```python
@patch("download_model._api")
@patch("download_model._repo_info")
def test_returns_gguf_files_only(self, mock_repo_info, mock_api):
    mock_sibling_gguf = MagicMock()
    mock_sibling_gguf.rfilename = "model-Q4_K_M.gguf"
    ...
    mock_repo_info.return_value = mock_repo_obj
    result = list_repo_files("test/repo")
```
(`tests/test_download_model.py:26-52`)

**What to mock:**
- Network/API modules (`download_model._api`, `_repo_info`)
- Downloads and long-running functions (`monkeypatch.setattr("model_install.download_model_to_staging", lambda spec, **kwargs: dummy_model)` — `tests/test_model_install.py:61`)

**What NOT to mock:**
- Pure functions (`format_size`, `normalize_repo_id`) — tested directly
- Filesystem behavior — use `tmp_path`/`monkeypatch.setenv` for real temp dirs and env-var isolation (`tests/test_onboarding_profile.py:11-13`)

### Rust

**Framework:** mockall (`mockall::mock!` macro) for trait mocks; mockito is declared in `Cargo.toml` but no `mockito` usage found in tests (unused dev-dep as of this analysis).

**Pattern** (`agent-rs/src/tui/approval.rs:46-71`):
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

**What to mock:** traits behind async boundaries (`PermissionRequester`); nothing else is mocked — HTTP/FS effects are avoided by using pure functions (`sanitize_html_to_markdown`, `is_ssrf_safe` in `agent-rs/tests/web_research_adversarial.rs`) or real temp files.

## Fixtures and Factories

### Python

- Built-in `tmp_path` fixture for filesystem isolation — dominant pattern
- `monkeypatch.setenv` for env-var isolation (e.g. `HELIX_PROFILE_PATH`, `HELIX_SESSION_DIR`)
- One custom fixture (`temp_models_dir`) in `tests/test_model_install.py:22`; no shared fixture files

### Rust

- `tempfile::tempdir()` / `NamedTempFile` for FS isolation (`agent-rs/tests/diagnostic_validation.rs:4`, `agent-rs/tests/context_integration.rs:10`)
- Static `Mutex` guard + `unsafe { std::env::set_var(...) }` for env-dependent tests (needed because `std::env::set_var` is unsafe in edition 2024):
  ```rust
  fn env_lock() -> &'static Mutex<()> {
      static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
      LOCK.get_or_init(|| Mutex::new(()))
  }
  let _guard = env_lock().lock().expect("env lock");
  unsafe { std::env::set_var("HELIX_SESSION_DIR", &dir); }
  ```
  (`agent-rs/tests/test_session_persistence.rs:16-19, 53-56`)
- Factory helpers: `sample_messages()`, `test_dir(name)` in the same file; `ctx(tier)` in `policy.rs` tests
- Unique temp paths per run: `format!("helix_session_test_{}_{}", std::process::id(), name)` and `SystemTime::now()...as_nanos()` (`agent-rs/src/security/policy.rs:570-578`) to avoid cross-test collisions

## Coverage

- **Python:** `pytest-cov` is installed in CI (`ci.yml:21`) but **no threshold, no config, no `--cov` flag** — coverage is not enforced.
- **Rust:** `cargo test` with no `-C instrument-coverage` / tarpaulin; coverage not enforced.
- **Web:** N/A (no test framework).

## Test Types

**Python Unit Tests:** the bulk of `tests/` — pure functions, model discovery, integrity checks, env-override logic. Run in isolation, no server required.

**Python Live/Benchmark (NOT part of `pytest tests/` run):**
- `tests/test_accuracy.py` — standalone script requiring a running server at `127.0.0.1:8080`; asserts tool-call routing accuracy (not a pytest module — no `test_*` functions).
- `tests/eval.py` — trajectory benchmark: runs the built `agent-rs/target/debug/agent-rs` binary with `--prompt`, judges PASS/FAIL via an LLM judge endpoint, writes `tests/benchmark_results.md`. Controlled by env vars `HELIX_EVAL_MAX_TASKS`, `HELIX_EVAL_CATEGORIES`, `HELIX_JUDGE_URL`.

**Rust Unit Tests:** inline `#[cfg(test)]` — policy decisions, token accounting, context budgeting, sanitization edge cases.

**Rust Integration Tests:** `agent-rs/tests/` — end-to-end tool runtime execution, session persistence round-trips, SSRF/prompt-injection adversarial cases, SQLite-backed audit-log tamper detection (see `agent-rs/tests/audit_log_mvp.rs`, `agent-rs/tests/eval_suite_security.rs`). Some tests assert on Python source files as a cross-stack contract, e.g. `read("../scripts/config.py")` and check `BLOCKLIST` contents (`agent-rs/tests/eval_suite_security.rs:58-63`).

**E2E:** None automated — the only E2E-adjacent coverage is `tests/eval.py` (requires built binary + judge endpoint) and `tests/test_accuracy.py` (requires live server). Neither runs in CI.

## Async Testing

- **Rust:** `#[tokio::test]` is the standard for async code (`agent-rs/tests/tool_runtime_contracts.rs:10`, `agent-rs/src/tui/approval.rs:54`). Concurrent tests use `join_all` + `sort_by_key` for deterministic ordering (`agent-rs/tests/tool_runtime_contracts.rs:94-98`).
- **Python:** No `@pytest.mark.asyncio` usage found in `tests/`; pytest-asyncio is installed in CI but unused — async code lives only in Rust.
- **Web:** N/A.

## Error Testing

```python
# Python — exception assertions
mock_repo_info.side_effect = Exception("Repository not found")
with pytest.raises(Exception):
    list_repo_files("nonexistent/repo")
# and regex-matched messages:
with pytest.raises(ValueError, match="No .gguf files found"):
    list_repo_files("test/repo")
```
(`tests/test_download_model.py:84-104`)

```rust
// Rust — Result is_err + message inspection
let result = load_latest();
assert!(result.is_err());
assert!(result.err().unwrap_or_default().to_lowercase().contains("malformed"));
```
(`agent-rs/tests/test_session_persistence.rs:87-93`)

## CI Integration

`.github/workflows/ci.yml` (the only workflow):

```yaml
test-python:  # ubuntu-latest, Python 3.11
  - pip install requests tqdm openai huggingface_hub pytest pytest-asyncio pytest-cov
  - run: python -m pytest tests/

test-rust:    # ubuntu-latest, dtolnay/rust-toolchain@stable
  - run: cargo test --manifest-path agent-rs/Cargo.toml
```

Notes for contributors:
- Python tests must pass on **Python 3.11** in CI (local dev uses 3.13).
- The Rust test job covers BOTH inline unit tests and `agent-rs/tests/` integration tests in one `cargo test`.
- Web-ui has **no CI job** — `npm run lint` / `npm run build` are local-only gates.
- `tests/test_accuracy.py` and `tests/eval.py` are not executed by CI and require manual/serviced runs.

## Common Patterns Quick Reference

| Need | Python | Rust |
|------|--------|------|
| Group related cases | `class TestX:` + methods | nested `mod` inside `mod tests` |
| Temp files/dirs | `tmp_path` fixture | `tempfile::tempdir()` / `NamedTempFile` |
| Env isolation | `monkeypatch.setenv` | `env_lock()` Mutex + `unsafe { std::env::set_var }` |
| Mock a dependency | `@patch("mod._api")` + `MagicMock` | `mockall::mock!` for traits |
| Assert error | `pytest.raises(ValueError, match=...)` | `assert!(result.is_err())` + message check |
| Parameterize | `@pytest.mark.parametrize` | loop over cases in a single `#[test]` |
| Async test | (unused) | `#[tokio::test]` |

---

*Testing analysis: 2026-08-18*
