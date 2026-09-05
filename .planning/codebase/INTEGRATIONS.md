# External Integrations

**Analysis Date:** 2026-09-05

## APIs & External Services

**HuggingFace Hub:**
- **Purpose:** Discovery, search, and download of GGUF quantized models
- **SDK/Client:** `huggingface_hub` Python package, with `requests` streaming fallback
- **Endpoints:**
  - Metadata: `https://huggingface.co/api/models`
  - File trees: `https://huggingface.co/api/models/{repo}/tree/main`
  - Downloads: `https://huggingface.co/{repo}/resolve/{revision}/{filename}`
- **Authentication:** None required for public models; optional `HF_TOKEN` read from environment
- **Used in:** `setup.py`, `scripts/model_install.py`, `scripts/download_model.py`

**OpenAI-Compatible LLM API (Local):**
- **Purpose:** Chat completions, token streaming, and tool invocation from the local inference backend
- **SDK/Client:** `openai` Python SDK (setup/health checks); `reqwest` and `async-openai` (Rust agent loop)
- **Endpoints:**
  - Health/Models: `http://127.0.0.1:8080/v1/models`
  - Chat completions: `http://127.0.0.1:8080/v1/chat/completions`
  - Raw completions: `http://127.0.0.1:8080/v1/completions`
- **Authentication:** None (localhost-only communication)
- **Used in:** `agent-rs/src/main.rs`, `agent-rs/src/stream.rs`, `agent-rs/src/eval.rs`, `scripts/start_server.py`
- **Flavor Detection:** `agent-rs/src/main.rs` inspects `/v1/models` response bodies for `"kobold"` vs `"llama"` to toggle native OpenAI tool formatting vs GBNF grammar constraints

**Razorpay Payments API (Revenue Recovery Subsystem):**
- **Purpose:** Automated capture and retry execution for failed payment recovery
- **SDK/Client:** Custom async HTTP client using `reqwest` in `agent-rs/src/razorpay/adapters/razorpay.rs`
- **Endpoint:** `POST {base_url}/payments/{payment_id}/capture` (JSON payload: `amount`, `payment_id`, `idempotency_key`)
- **Authentication:** `RAZORPAY_API_KEY` environment variable read at adapter initialization; passed as HTTP Bearer token
- **Safety Gates & Test Mode:**
  - Adapter initializes with `test_mode: true` by default
  - `mock://` base URL short-circuits to simulated captured responses without making outbound network requests
  - Missing API key when targeting real URLs raises `AdapterError::Authentication`
  - All calls must pass `PolicyEngine` approval (`PolicyDecision::AllowRetry`) and `IdempotencyStore` uniqueness checks before invocation
- **Used in:** `agent-rs/src/razorpay/demo.rs`, `agent-rs/tests/razorpay_validation.rs`, `agent-rs/tests/simulator_validation.rs`, `agent-rs/tests/eval_validation.rs`

**KoboldCPP Release Binaries:**
- **Purpose:** Precompiled binary fallback for environments unable to build llama.cpp from source
- **Download Source:** `https://github.com/LostRuins/koboldcpp/releases/latest/download/`
- **Used in:** `setup.py`, `scripts/config.py`, `scripts/start_server.py`

**GitHub:**
- **Purpose:** Source code version control, automated CI workflows, and llama.cpp submodule cloning
- **CI Workflow:** `.github/workflows/ci.yml` triggers on pushes to `main` and `razorpay-buildathon` branches, and PRs to `main`

## Data Storage

**Databases (SQLite via bundled `rusqlite` 0.39):**
- `logs/audit.db` — main agent operational audit trail with SHA-256 hash chaining (`agent-rs/src/audit.rs`)
- `.helix/helix_context.db` — code symbol index, dependency graph, and durable agent memory with SQLite WAL mode (`agent-rs/src/context/`)
- `financial_audit` table — append-only financial audit ledger recording payment diagnosis, policy gates, and recovery attempts (`agent-rs/src/razorpay/audit.rs`)

**In-Memory State:**
- `IdempotencyStore` (`agent-rs/src/razorpay/idempotency.rs`) — in-memory `HashMap<String, i64>` recording idempotency keys with insertion timestamps and TTL eviction

**Filesystem Storage:**
- Models: `.gguf` weight files in `models/` (staging directory: `models/.staging/`)
- Logs: text log files in `logs/` (`start_server.stdout.log`, `start_server.stderr.log`)
- User Profile: `~/.helix/onboarding_profile.json` (persists preferred model, UI mode, execution mode)
- Snapshots: `.helix/backups/` (file rollback snapshots managed by `agent-rs/src/agent_core/repair/snapshots.rs`)

## Authentication & Identity

**Auth Provider:**
- Local-first architecture — no OAuth, SAML, or cloud identity providers
- All agent and web server endpoints bind to `127.0.0.1`
- `web-ui` communicates with the local agent server without tokens

**API Key Handling:**
- `RAZORPAY_API_KEY` is parsed dynamically from the environment in `RazorpayAdapter::new`
- No credentials or API keys are committed to git; `.gitignore` covers local environment and key files

## Monitoring & Observability

**Error Tracking:**
- Local log files: `logs/start_server.stderr.log` captured by the watchdog (`agent-rs/src/watchdog.rs`)
- Tamper-evident ledger: `AuditStore` verifies chain integrity via SHA-256 validation (`verify_chain()`)
- CLI audit queries: `helix-agent --audit-query` outputs the latest 50 operations with hash validity status
- Razorpay recovery audit: `FinancialAuditLedger::validate_chain()` validates cryptographic integrity of financial actions

**Metrics & Reporting:**
- Recovery Metrics: `DatasetMetrics` computes revenue recovered, recovery rate, false-recovery rate, escalation rate, unsafe interventions, and policy violations
- Terminal Dashboard: `agent-rs/src/razorpay/dashboard.rs` renders formatted ASCII status boards
- Evaluation Benchmark: `tests/eval.py` generates `tests/benchmark_results.md`

## CI/CD & Deployment

**CI Pipeline (`.github/workflows/ci.yml`):**
- **Job `test-python`:** Ubuntu runner, Python 3.11, runs `pytest tests/`
- **Job `test-rust`:** Ubuntu runner, Rust stable toolchain, runs `cargo test --manifest-path agent-rs/Cargo.toml` and `rustsec/audit-check` for security vulnerability scanning

**Release Packaging:**
- `scripts/build_zip.py` compiles dependencies, strips unneeded artifacts, and packages portable release archives

## Environment Configuration

**Key Environment Variables:**
- `HELIX_SERVER_PORT` — port for model inference server (default: `8080`)
- `HELIX_MODEL_NAME`, `HELIX_MODEL_PATH` — path and identifier for the loaded model
- `HELIX_EXEC_MODE` — security permission tier (`readonly`, `workspace_write`, `full_exec`)
- `HELIX_UI_MODE` — interface mode (`tui`, `repl`, `web`)
- `HELIX_GPU_LAYERS` — number of GPU layers offloaded to hardware
- `HELIX_CONTEXT_SIZE` — token context budget (default: `4096`)
- `RAZORPAY_API_KEY` — API key for Razorpay adapter (test mode defaults to mock)

## Webhooks & Callbacks

**Incoming:**
- None — the agent runs as a local client/server without publicly exposed webhook receivers

**Outgoing:**
- None in production — `RazorpayAdapter` is isolated to mock/test endpoints unless explicitly pointed to a live URL with a configured API key

---

*Integration audit: 2026-09-05*
