# External Integrations

**Analysis Date:** 2026-09-05

## APIs & External Services

**HuggingFace Hub:**
- **Purpose:** Model discovery/search/download for GGUF files
- **SDK/Client:** `huggingface_hub` (Python), `requests` fallback
- **Endpoints:** `https://huggingface.co/api/models`, `/api/models/{repo}/tree/main`, `/{repo}/resolve/{rev}/{file}`
- **Auth:** Public downloads; optional `HF_TOKEN` (not hardcoded)
- **Used in:** `scripts/setup.py`, `scripts/model_install.py`, `scripts/download_model.py`

**OpenAI-Compatible LLM API (local):**
- **Purpose:** Chat completions / streaming from a local llama.cpp or KoboldCPP server
- **SDK/Client:** `openai` (Python); `reqwest` + `async-openai` (Rust)
- **Endpoints:** `http://127.0.0.1:8080/v1/chat/completions`, `/v1/completions`, `/v1/models`
- **Auth:** None (localhost-only)
- **Used in:** `agent-rs/src/stream.rs`, `agent-rs/src/main.rs`, `agent-rs/src/eval.rs`, `scripts/start_server.py`
- **Flavor detection:** `agent-rs/src/main.rs` inspects `/v1/models` body for "kobold" vs "llama" to toggle GBNF tool grammar vs native tool-calling

**Razorpay Payments API (buildathon revenue-recovery agent):**
- **Purpose:** Simulated payment-capture calls for failed-payment recovery; adapter is deliberately **test-mode only**
- **SDK/Client:** hand-rolled `reqwest` client in `agent-rs/src/razorpay/adapters/razorpay.rs`
- **Endpoint:** `POST {base_url}/payments/{payment_id}/capture` (JSON body: amount, payment_id, idempotency_key)
- **Auth:** `RAZORPAY_API_KEY` env var read at adapter construction; `bearer_auth` on the request
- **Test-mode gating:** `test_mode` defaults to `true`; a `mock://` (or empty) `base_url` short-circuits to a canned `captured` response; empty key → `AdapterError::Authentication`
- **Gates before any call:** policy engine must return `AllowRetry`, then idempotency-store duplicate check
- **Used in:** `agent-rs/tests/razorpay_validation.rs` (via `mockito`), `agent-rs/tests/simulator_validation.rs`, `agent-rs/tests/eval_validation.rs`

**GitHub:**
- **Purpose:** Repo hosting, CI, llama.cpp source clone (`scripts/setup.py`)
- **CI:** `.github/workflows/ci.yml` — push branches `main`, `razorpay-buildathon`; PRs to `main`

**KoboldCPP Releases:**
- **Purpose:** Fallback inference binary if llama.cpp build fails
- **Download:** `https://github.com/LostRuins/koboldcpp/releases/latest/download/` (platform binaries)
- **Used in:** `scripts/setup.py`, `scripts/config.py`, `scripts/start_server.py`

## Data Storage

**Databases (SQLite via `rusqlite` 0.39 bundled):**
- `logs/audit.db` — main agent audit trail (hash-chained, `src/audit.rs`), created by `cargo test` at repo cwd (`test_audit*.db` gitignored)
- `.helix/helix_context.db` — context-engine symbol index + durable memory (SQLite + WAL)
- `financial_audit` table — razorpay append-only ledger (`src/razorpay/audit.rs`), each row carrying `previous_hash`/`current_hash` (SHA-256) and serialized action JSON; created at runtime path passed to `FinancialAuditLedger::new`
- Idempotency dedupe: **in-memory** `HashMap<String, i64>` keyed by idempotency key with TTL expiry (`src/razorpay/idempotency.rs`), not persisted

**Model/File Storage:**
- Local `.gguf` files in `models/` (staged in `models/.staging/`); logs in `logs/`
- Onboarding profile at `~/.helix/onboarding_profile.json`
- No cloud storage; local-first by design

**Caching:**
- None external; context-engine SQLite cache and in-memory idempotency maps only

## Authentication & Identity

**Auth Provider:**
- **Custom/Local** — no OAuth/SAML/SSO; agent server is localhost-only
- No interactive user auth; "identity" is the local user + onboarding profile

**API-key usage (razorpay):**
- `RAZORPAY_API_KEY` is read from the environment only in `RazorpayAdapter::new` / `with_idempotency_store`
- No production keys committed (CR-01 fix removed a hardcoded key); default state is test-mode/offline

## Monitoring & Observability

**Error Tracking:**
- None external (no Sentry/Datadog); server stderr → `logs/start_server.stderr.log`
- Main audit trail in `logs/audit.db`; razorpay `FinancialAuditLedger` for recovery actions
- `eval-results.json` for eval runs (gitignored)

**Logs:**
- File-based under `logs/`; watchdog + OOM excerpt helpers read `logs/start_server.stderr.log` (`agent-rs/src/main.rs`)
- Query path: `helix-agent --audit-query` prints last-50 audit events + chain validity

**Metrics:**
- Razorpay `DatasetMetrics` (recovery rate, false-recovery rate, escalation rate, unsafe interventions, duplicate actions, policy violations) rendered by `src/razorpay/dashboard.rs` ("Helix Recover" box dashboard)

## CI/CD & Deployment

**Hosting:**
- Local machine; `python start.py` launcher (setup → model server → agent)
- Packaged via `scripts/build_zip.py`; llama.cpp built from source (CUDA/Vulkan/OpenVINO/CPU)

**CI Pipeline — `.github/workflows/ci.yml`:**
- `test-python`: ubuntu-latest, Python 3.11, `pytest tests/`
- `test-rust`: ubuntu-latest, stable toolchain, `cargo test --manifest-path agent-rs/Cargo.toml`, then `rustsec/audit-check@v1.4.1` (continue-on-error) for Cargo dependency advisories

## Environment Configuration

**Required env vars (dev):**
- `HELIX_UI_MODE`, `HELIX_EXEC_MODE`, `AGENT_PERSONA`, `HELIX_GPU_LAYERS`, `HELIX_CONTEXT_SIZE`, `HELIX_SERVER_PORT`, `HELIX_MODEL_NAME`/`HELIX_MODEL_PATH`
- Razorpay: `RAZORPAY_API_KEY` only when exercising the real capture endpoint (not used by default `mock://` path)

**Secrets location:**
- No committed secrets; `.env` files absent; keys read from process env at runtime
- CI secrets: only `GITHUB_TOKEN` (standard Actions token)

## Webhooks & Callbacks

**Incoming:**
- None — no webhook receivers; the local LLM server API and `axum` web server (`agent-rs/src/server.rs`) are request/response, not webhook sinks

**Outgoing:**
- None to third parties — razorpay capture calls are the only outbound POST and are gated to test/mock endpoints in practice

---

*Integration audit: 2026-09-05*
*Update when adding/removing external services*
