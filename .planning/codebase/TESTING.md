# Testing Patterns

**Analysis Date:** 2026-09-05

## Test Framework

### Python Tests

**Runner:** `pytest` (version 9.0.3)
- Test directory: `tests/`
- Test files discovered automatically via pattern `test_*.py`
- Cache directory: `.pytest_cache/`

**Execution Commands:**
```bash
# Run all Python unit tests
python -m pytest tests/

# Run a specific test suite with verbose output
python -m pytest tests/test_qwen_config.py -v

# Run tests matching an expression
python -m pytest tests/ -k "model_discovery"
```

**Assertion Library:**
- Python standard `assert` statements.

**CI Integration (`.github/workflows/ci.yml`):**
```yaml
- name: Run Python tests
  run: python -m pytest tests/
```

---

### Rust Tests (`agent-rs/`)

**Runner:** `cargo test`
- Workspace root: `agent-rs/`
- Target manifests: `agent-rs/Cargo.toml`
- 31 standalone integration test suites in `agent-rs/tests/`, plus inline `#[cfg(test)]` unit tests.

**Dev Dependencies:**
- `tempfile = "3.10"` — isolated temporary directories and database files
- `mockall = "0.13"` — trait mock generation
- `mockito = "1.4"` — HTTP mock server for network testing

**Execution Commands:**
```bash
# Run all Rust tests
cargo test --manifest-path agent-rs/Cargo.toml

# Run Razorpay revenue recovery validation suites
cargo test --manifest-path agent-rs/Cargo.toml --test razorpay_validation
cargo test --manifest-path agent-rs/Cargo.toml --test simulator_validation
cargo test --manifest-path agent-rs/Cargo.toml --test eval_validation

# Run a single test function
cargo test --manifest-path agent-rs/Cargo.toml test_dataset_metrics_computation
```

---

## Test File Organization

### Python Test Suite (`tests/`)
```text
tests/
├── eval.py                                       # Trajectory evaluation benchmark runner
├── dataset.json                                  # Benchmark evaluation tasks
├── test_accuracy.py                              # Tool call accuracy tests
├── test_download_model.py                        # HuggingFace model download tests
├── test_model_discovery.py                       # Local GGUF scanning tests
├── test_model_install.py                         # Model installation tests
├── test_onboarding_profile.py                    # Persistent profile tests
├── test_qwen_config.py                           # Parametrized VRAM-variant config tests
├── test_start_server_runtime_profile.py          # Environment override profile tests
├── test_start_server_runtime_profile_validation.py # Invalid config error handling tests
└── test_system_check.py                          # Hardware detection and tier scoring tests
```

### Rust Test Suite (`agent-rs/tests/`)
```text
agent-rs/tests/
├── razorpay_validation.rs                        # 22 tests: policy, adapter gates, idempotency, audit
├── simulator_validation.rs                       # 2 tests: seeded SplitMix64 batch generation
├── eval_validation.rs                            # 6 tests: full 500-event workflow evaluation & metrics
├── audit_log_mvp.rs                              # Operational audit store verification
├── tool_execution.rs                             # Tool execution runtime & contracts
├── tool_runtime_contracts.rs                     # Tool execution contracts
├── security_guardrails.rs                        # Security policy evaluation & sandboxing
├── test_secure_execution.rs                      # Execution boundary verification
├── context_engine_strengthening.rs               # AST symbol indexer & retrieval tests
├── context_integration.rs                        # Context memory persistence tests
├── eval_suite_*.rs                               # E2E agent evaluation suites (comprehension, etc.)
├── streaming_tui_refinement.rs                   # SSE streaming and TUI rendering tests
├── test_session_persistence.rs                   # Session state persistence tests
└── token_counter_validation.rs                   # BPE token counting tests
```

---

## Test Patterns & Real Examples

### 1. End-to-End Async Batch Evaluation (`eval_validation.rs`)
The evaluation validation suite exercises the full `RecoveryWorkflow` over batches of payment events with known ground-truth outcomes:

```rust
#[tokio::test]
async fn test_workflow_process_batch_eval_end_to_end() {
    let mut dataset = EvaluationDataset::new();
    let (batch, outcomes) = dataset.generate_with_known_outcomes(500);

    let policy_engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), policy_engine.clone());
    let audit_ledger = FinancialAuditLedger::new(":memory:").unwrap();
    let idempotency_store = Arc::new(Mutex::new(IdempotencyStore::new(3600)));
    let workflow = RecoveryWorkflow::new(policy_engine, adapter, audit_ledger, idempotency_store);

    let results = workflow.process_batch(&batch).await;
    assert_eq!(results.len(), 500);

    // Verify all results pass cryptographic audit chain validation
    for result in &results {
        assert!(result.audit_chain_valid);
    }
    assert!(workflow.audit_ledger().validate_chain().unwrap());

    let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);
    assert_eq!(metrics.total_events, 500);
    assert_eq!(metrics.unsafe_intervention_count, 0);
    assert_eq!(metrics.policy_violation_count, 0);
    assert_eq!(metrics.duplicate_action_count, 0);
    assert!(metrics.recovered_amount > 0);
}
```

### 2. Policy Enforcement & Idempotency Testing (`razorpay_validation.rs`)
Unit tests verify that safety gates strictly reject invalid or duplicate financial calls:

```rust
#[tokio::test]
async fn test_idempotency_prevents_duplicates() {
    let policy_engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), policy_engine);
    let event = default_payment_event();
    let diagnosis = default_diagnosis();

    // First attempt succeeds
    let first = adapter.execute_recovery(&event, &diagnosis).await;
    assert!(first.is_ok());

    // Second attempt with identical idempotency_key is rejected
    let second = adapter.execute_recovery(&event, &diagnosis).await;
    assert!(matches!(second, Err(AdapterError::DuplicateAction(_))));
}
```

### 3. Cryptographic Hash Chain Verification (`razorpay_validation.rs`)
Ensures that the SQLite audit ledger maintains an unbroken SHA-256 hash chain:

```rust
#[test]
fn test_audit_chain_validation() {
    let ledger = FinancialAuditLedger::new(":memory:").unwrap();
    let record1 = create_test_audit_record("pay_001", "rec_001");
    let record2 = create_test_audit_record("pay_002", "rec_002");

    ledger.append_record(&record1).unwrap();
    ledger.append_record(&record2).unwrap();

    assert!(ledger.validate_chain().unwrap());
}
```

### 4. Hardware Quantization Advice Testing (`test_system_check.py`)
Python unit tests verify hardware scoring and model quantization recommendations:

```python
def test_quantization_advice_reflects_configured_qwen_profile():
    advice = system_check.quantization_advice()
    assert config.MODEL_NAME in advice["detail"]
```

---

## Mocking & Fixtures

- **In-Memory SQLite:** Ledgers and context databases use SQLite `:memory:` connections or temporary directories (`tempfile::tempdir()`) during tests to ensure isolation and fast execution without leaving persistent artifacts on disk.
- **Seeded Simulators:** Tests using `EvaluationDataset` or `Simulator` initialize with fixed seeds, ensuring identical event streams across runs.
- **Mock Adapters:** `RazorpayAdapter` defaults to `"mock://razorpay"` which satisfies the trait contract while short-circuiting network transport.

---

*Testing analysis: 2026-09-05*
