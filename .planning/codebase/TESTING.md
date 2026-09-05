# Testing Patterns

**Analysis Date:** 2026-09-05

## Test Framework

### Python

**Runner:** pytest 9.0.3
- No pytest configuration file (`pytest.ini`, `setup.cfg`, `pyproject.toml`) found
- Tests discovered via `python -m pytest tests/` command
- pytest-cache present at `.pytest_cache/` for `--lf` and `--ff` support
- `pytest-asyncio` and `pytest-cov` installed in CI but not configured

**Run Commands:**
```bash
python -m pytest tests/           # Run all Python tests
python -m pytest tests/test_qwen_config.py  # Run specific test file
python -m pytest tests/ -v         # Verbose output (implied, from CI)
```

**Assertion Library:** Built-in `assert`
- No external assertion library (no `assertpy`, `hamcrest`, etc.)
- Standard `assert` statements used throughout

**CI Pipeline:** GitHub Actions (`/.github/workflows/ci.yml`)
```yaml
python -m pip install --upgrade pip
pip install requests tqdm openai huggingface_hub pytest pytest-asyncio pytest-cov
python -m pytest tests/
```

### Rust

**Runner:** cargo test (built into Cargo)
- `cargo test --manifest-path agent-rs/Cargo.toml` in CI
- Test runner configured via `Cargo.toml` dev-dependencies

**Dev Dependencies:**
- `tempfile = "3.10"` — temporary file/directory fixtures
- `mockall = "0.13"` — mock generation for trait mocking
- `mockito = "1.4"` — HTTP server mocking for integration tests

**Assertion:** Built-in macros: `assert!`, `assert_eq!`, `assert_ne!`

**Run Commands:**
```bash
cargo test                              # Run all Rust tests
cargo test --manifest-path agent-rs/Cargo.toml  # Explicit manifest path
cargo test test_name                    # Run specific test by name
```

---

## Test File Organization

### Python Tests

**Location:** `tests/` directory at project root
- Co-located at same level as `scripts/`, not inside `scripts/`
- No subdirectories — all test files are flat in `tests/`

**Naming:** `test_*.py` convention
- Files: `test_accuracy.py`, `test_qwen_config.py`, `test_system_check.py`, `test_model_discovery.py`, etc.
- Classes used for grouping: `class TestScanModelsDirectory:`, `class TestStartupModelPicker:`
- No `__init__.py` in `tests/` directory

**Structure:**
```
tests/
├── eval.py                    # Benchmark/eval runner (not pytest)
├── test_accuracy.py           # Tool calling accuracy benchmark
├── test_qwen_config.py        # Parametrized VRAM-variant tests
├── test_model_discovery.py    # Model scanning logic tests
├── test_model_install.py      # Model download/install tests
├── test_onboarding_profile.py # Onboarding profile persistence
├── test_system_check.py       # System check rendering tests
├── test_start_server_runtime_profile.py    # Env override tests
├── test_start_server_runtime_profile_validation.py  # Invalid override tests
├── test_download_model.py     # HF downloader tests
└── test_*.py                  # Additional test files
```

### Rust Tests

**Location:** Two strategies used:
1. **Integration tests** in `agent-rs/tests/` — separate test files
2. **Unit tests** inline in source files via `#[cfg(test)] mod tests`

**Naming:** `snake_case.rs` files in `agent-rs/tests/`
- Files: `audit_log_mvp.rs`, `tool_execution.rs`, `context_integration.rs`, etc.
- 31 test files total in `agent-rs/tests/`

**Structure:**
```
agent-rs/tests/
├── audit_log_mvp.rs               # Audit store tests
├── tool_execution.rs              # Tool execution validation (361 lines)
├── context_integration.rs         # Context engine integration
├── eval_suite_*.rs                # Eval suite tests (5 files)
├── security_guardrails.rs         # Security policy tests
├── runtime_profile_*.rs           # Runtime profile tests
├── streaming_tui_refinement.rs    # TUI streaming tests
├── test_session_persistence.rs    # Session persistence tests
├── token_counter_validation.rs    # Token counting tests
└── ...                            # 20+ additional test files
```

---

## Test Structure

### Python Test Structure

**Suite Organization:**
```python
# Module-level imports with sys.path manipulation
PROJECT_ROOT = Path(__file__).parent.parent.absolute()
SCRIPTS_DIR = PROJECT_ROOT / "scripts"
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))
import config
import system_check

# Test functions (not classes) or class-based:
def test_quantization_advice_reflects_configured_qwen_profile():
    advice = system_check.quantization_advice()
    assert config.MODEL_NAME in advice["detail"]

# Or class-based for grouped tests:
class TestScanModelsDirectory:
    def test_returns_list_of_model_entries(self, tmp_path):
        result = scan_models_directory(str(tmp_path / "models"))
        assert isinstance(result, list)
```

**Setup Pattern:**
- Module imports at top, `sys.path` manipulation
- `tmp_path` pytest fixture for temporary directories
- `monkeypatch` fixture for environment variable manipulation
- No `setup()`/`teardown()` methods used
- Module-level state reset by re-importing config modules

**Teardown Pattern:**
- Manual file cleanup: `fs.remove_file(db_path)` in Rust tests
- `tmp_path` fixture auto-cleans temporary directories
- No `conftest.py` found (no shared fixtures across test files)

**Parameterized Tests:**
```python
@pytest.mark.parametrize(
    "vram, expected_quantization, expected_backend_hint, expected_gpu_layers",
    [
        (0, "Q4_K_M", "cpu", 0),
        (8, "Q4_K_M", "cuda", 24),
        (12, "Q5_K_M", "cuda", 48),
        (24, "Q8_0", "cuda", -1),
    ],
)
def test_qwen_27b_variant_selection_by_vram(vram, expected_quantization, ...):
    entry = config.build_model_entry("Qwen-3.6-27B-MoE", vram)
    assert entry["quantization"] == expected_quantization
```

### Rust Test Structure

**Integration Test Pattern:**
```rust
#[path = "../src/audit.rs"]
mod audit;

use audit::AuditStore;
use std::fs;

#[test]
fn test_audit_append_and_query() {
    let db_path = "test_audit.db";
    let _ = fs::remove_file(db_path);
    
    let store = AuditStore::new(db_path).expect("Failed to create AuditStore");
    // ... test logic ...
    
    let _ = fs::remove_file(db_path);  // Manual cleanup
}
```

**Inline Unit Test Pattern:**
```rust
#[cfg(test)]
mod tests {
    use super::{clean_chat_output, normalize_quotes};
    
    #[test]
    fn normalizes_curly_quotes() {
        let input = "“Hey” and ‘hi’";
        assert_eq!(normalize_quotes(input), "\"Hey\" and 'hi'");
    }
}
```

**Mock Pattern:**
- `mockall` and `mockito` in dev-dependencies
- `mockito` used for HTTP mocking (server simulation)
- `mockall` for trait-based mocking
- Direct import of source modules via `#[path = "../src/..."]` in test files

---

## Mocking

### Python Mocking

**Framework:** `unittest.mock` (standard library)

**Patterns:**
```python
from unittest.mock import patch, MagicMock

@patch("download_model._api")
@patch("download_model._repo_info")
def test_returns_gguf_files_only(self, mock_repo_info, mock_api):
    # Mock decorated functions
    ...

# monkeypatch for environment variables:
monkeypatch.setenv("HELIX_PROFILE_PATH", str(profile_file))
```

**What to Mock:**
- External API calls (HTTP requests, subprocess calls)
- Environment variables
- File system operations (via `tmp_path`)
- Module imports when needed

**What NOT to Mock:**
- Internal function logic (test real behavior)
- Configuration values (test actual config loading)

### Rust Mocking

**Frameworks:** `mockall`, `mockito`
- `mockall = "0.13"` — derive mock implementations for traits
- `mockito = "1.4"` — mock HTTP servers for integration tests

**Patterns:**
- `mockito` creates local HTTP servers that simulate API responses
- `mockall` generates mock structs for trait objects
- Direct module import (`#[path = "../src/..."]`) allows testing internal functions without exposing them publicly

---

## Fixtures and Factories

### Python Fixtures

**Built-in pytest fixtures:**
- `tmp_path` — temporary directory (used extensively)
- `monkeypatch` — environment variable and attribute manipulation
- `Path` objects created programmatically for test data

**Custom fixtures:** NOT found
- No `conftest.py` with custom fixtures detected
- No factory patterns for test data
- Test data created inline in test functions

**Test Data Pattern:**
```python
# Inline creation of test data
def test_finds_gguf_files(self, tmp_path):
    models_dir = tmp_path / "models"
    models_dir.mkdir()
    (models_dir / "test-model-7b.Q4_K_M.gguf").write_text("fake model")
    result = scan_models_directory(str(models_dir))
    assert len(result) == 2
```

### Rust Fixtures

**Built-in patterns:**
- `tempfile` crate for temporary directories
- Manual `std::fs::remove_file()` for cleanup of SQLite test databases
- `tmp_path` equivalent via `tempfile::tempdir()` (inferred from dev-deps)

**Test Database Pattern:**
```rust
let db_path = "test_audit.db";
let _ = fs::remove_file(db_path);
let store = AuditStore::new(db_path).expect("Failed to create AuditStore");
// ... test ...
let _ = fs::remove_file(db_path);
```

---

## Coverage

**Requirements:** Not enforced via configuration
- No `pytest --cov` configuration in repo
- CI installs `pytest-cov` but does not run with `--cov` flag
- No coverage threshold defined
- `cargo test` does not report coverage (no `tarpaulin` or `grcov` configured)

**View Coverage:**
```bash
python -m pytest tests/ --cov=scripts --cov-report=term-missing  # Manual if desired
cargo test --manifest-path agent-rs/Cargo.toml                   # No coverage
```

---

## Test Types

### Unit Tests

**Scope:** Individual function behavior in isolation

**Python examples:**
- `test_qwen_config.py`: Tests `config.build_model_entry()` with various VRAM inputs
- `test_system_check.py`: Tests `system_check.render_report()` with mock data
- `test_onboarding_profile.py`: Tests `onboarding_profile` module functions with `tmp_path`

**Rust examples:**
- `utils.rs` inline tests: Tests `clean_chat_output()`, `normalize_quotes()`, `strip_reasoning_blocks()`
- `audit_log_mvp.rs`: Tests `AuditStore` database operations

### Integration Tests

**Scope:** Multiple components working together, often requiring external services

**Python examples:**
- `test_accuracy.py`: Makes HTTP requests to running server, tests tool calling accuracy
- `test_download_model.py`: Tests Hugging Face downloader with mocked API calls
- `test_model_install.py`: Tests model installation pipeline with real file operations
- `eval.py`: Full benchmark suite requiring `agent-rs` binary and running LLM server

**Rust examples:**
- `context_integration.rs`: Tests context engine with database
- `eval_suite_*.rs`: Full eval suites requiring model server
- `web_research_adversarial.rs`: Tests web research with mocked external calls

### E2E Tests

**Framework:** Not used as formal E2E tests
- `tests/eval.py` serves as an end-to-end benchmark (runs agent binary against model server)
- `setup.py` contains integration preflight checks (`run_agentic_benchmark_preflight()`)
- No dedicated E2E framework (no Playwright, Cypress, etc.)

---

## Common Patterns

### Async Testing

**Python:** `pytest-asyncio` installed but not actively used in test files examined
- Async test functions would use `@pytest.mark.asyncio`
- Most Python tests are synchronous

**Rust:** `#[tokio::test]` attribute not observed in examined test files
- Most Rust tests are synchronous
- `#[test]` attribute used exclusively in examined files
- `tokio` is a dependency (for async runtime) but async test attributes not found

### Error Testing

**Python:**
```python
# Tests that sys.exit(1) is called:
# Not directly tested; error paths tested via assertions on return values
# Invalid input tested by checking function behavior:
def test_invalid_numeric_overrides_are_ignored(monkeypatch):
    monkeypatch.setenv("HELIX_BATCH_SIZE", "not-a-number")
    # Assert defaults remain unchanged
```

**Rust:**
```rust
// Tests that operations return expected errors:
assert!(!store.verify_chain().unwrap());  // Tamper detection
// expect() used for setup failures
```

### File-based Testing

**Python:**
```python
# Create files in tmp_path, run function, assert results
(tmp_path / "models" / "test.gguf").write_bytes(b"x" * 1024 * 1024)
result = scan_models_directory(str(models_dir))
assert result[0].size_mb > 0
```

**Rust:**
```rust
// Create temp files, use actual database paths
let db_path = "test_audit.db";
// Create store, perform operations, verify results
let _ = fs::remove_file(db_path);  // Cleanup
```

---

## Anti-Patterns in Tests

### Python Tests

1. **No `conftest.py`** — each test file independently manipulates `sys.path`
2. **Global state pollution** — modules like `config.py` are imported and mutated directly
3. **Tests depend on running services** — `test_accuracy.py` requires a live LLM server
4. **Broad exception handling** in test setup (missing `__init__.py`, no shared fixtures)
5. **Test code mixed with benchmark code** — `eval.py` is not a pytest test file, it's a standalone benchmark runner

### Rust Tests

1. **Hardcoded database paths** — `test_audit.db` at project root (not in temp dir)
2. **Manual cleanup required** — `fs::remove_file()` calls that can be skipped if test panics
3. **Source code import via `#[path = "..."]`** — bypasses module system, fragile if file moves
4. **Large test files** — `tool_execution.rs` at 361 lines with nested modules
5. **Comment-heavy test headers** — `// Nyquist validation tests for Phase 17:` style headers before every test block

---

## Test Patterns Summary

| Aspect | Python | Rust |
|--------|--------|------|
| Framework | pytest 9.0.3 | cargo test |
| Location | `tests/test_*.py` | `agent-rs/tests/*.rs` + inline `#[cfg(test)]` |
| Fixtures | `tmp_path`, `monkeypatch` | `tempfile`, manual `fs::remove_file()` |
| Mocking | `unittest.mock` | `mockall`, `mockito` |
| Parametrize | `@pytest.mark.parametrize` | Not observed |
| Assertion | `assert` | `assert!`, `assert_eq!`, `assert_ne!` |
| Coverage | `pytest-cov` (installed, not configured) | Not configured |
| CI | `python -m pytest tests/` | `cargo test --manifest-path agent-rs/Cargo.toml` |
| E2E | `tests/eval.py` standalone runner | `setup.py` benchmark preflight |

---

*Testing analysis: 2026-09-05*
