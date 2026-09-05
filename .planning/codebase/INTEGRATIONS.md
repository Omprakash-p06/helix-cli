# External Integrations

**Analysis Date:** 2026-09-05

## APIs & External Services

**HuggingFace Hub:**
- **Purpose:** Model discovery, search, and download for GGUF model files
- **SDK/Client:** `huggingface_hub` (Python), `requests` (fallback)
- **Endpoints:** `https://huggingface.co/api/models` (search), `https://huggingface.co/api/models/{repo_id}/tree/main` (file tree), `https://huggingface.co/{repo_id}/resolve/{revision}/{filename}` (download)
- **Auth:** No persistent auth; models downloaded publicly or via `HF_TOKEN` env var (not coded)
- **Used in:** `scripts/setup.py` (model selection), `scripts/model_install.py` (download), `scripts/download_model.py`

**OpenAI-Compatible LLM API:**
- **Purpose:** Chat completions and token generation via local llama.cpp/KoboldCPP server
- **SDK/Client:** `openai` (Python), `async-openai` (Rust), `reqwest` (Rust direct HTTP)
- **Endpoints:** `http://127.0.0.1:8080/v1/chat/completions`, `http://127.0.0.1:8080/v1/completions`, `http://127.0.0.1:8080/v1/models`
- **Auth:** None (localhost-only server)
- **Used in:** `scripts/start_server.py`, `agent-rs/src/server.rs`, `agent-rs/src/stream.rs`, `agent-rs/src/eval.rs`, `tests/eval.py`

**GitHub:**
- **Purpose:** Repository hosting, CI pipeline, llama.cpp source clone
- **SDK/Client:** `git clone` for llama.cpp, GitHub Actions for CI
- **Endpoints:** `https://github.com/ggerganov/llama.git` (llama.cpp source), `https://github.com/LostRuins/koboldcpp/releases` (fallback binary)
- **Used in:** `scripts/setup.py` (clone llama.cpp), `.github/workflows/ci.yml`

**KoboldCPP Releases:**
- **Purpose:** Fallback inference binary when llama.cpp build fails or for quick deployment
- **Download URL:** Platform-specific releases from `https://github.com/LostRuins/koboldcpp/releases/latest/download/`
- **Platforms:** Windows (`koboldcpp.exe`), Linux (`koboldcpp-linux-x64`), macOS (`koboldcpp-mac-x64`)
- **Used in:** `scripts/setup.py` (download), `scripts/config.py` (config), `scripts/start_server.py` (launch)

## Data Storage

**Databases:**
- **SQLite** (via `rusqlite` 0.39, bundled) — Agent audit trail at `logs/audit.db`
- **SQLite** (via `helix_context.db`) — Agent context data at `.helix/helix_context.db`
- **File-based** — Model metadata, onboarding profile (`~/.helix/onboarding_profile.json`), benchmark results (`tests/benchmark_results.md`)

**Model Storage:**
- **Local filesystem** — All models stored as `.gguf` files in `models/` directory
- **Staging** — Downloads staged in `models/.staging/` before activation
- **No cloud storage** — Everything is local-first

**File Storage:**
- **Local filesystem only** — Models, logs, config, and audit data all stored locally
- **Logs directory:** `logs/` — stdout/stderr logs, PID files, audit DB

**Caching:**
- **None detected** — No Redis, Memcached, or similar caching layer
- Model files are not cached externally; downloaded once to local `models/`

## Authentication & Identity

**Auth Provider:**
- **Custom/Local** — No external OAuth, SAML, or identity provider
- All access is localhost-only; no authentication tokens required
- User profile stored at `~/.helix/onboarding_profile.json` (preferred model, interface, exec mode)

**Implementation:**
- Onboarding profile persists user preferences (model, interface, mode)
- `scripts/onboarding_profile.py` handles profile loading/saving
- No password, API key, or token-based authentication in the codebase
- Security is handled via path traversal protection (`path-security`), command blocklisting (`config.py` BLOCKLIST), and permission tiers (`shell-sanitize`, `governor` rate limiting)

## Monitoring & Observability

**Error Tracking:**
- **None** — No external error tracking service (Sentry, Datadog, etc.)
- Error output captured to `logs/start_server.stderr.log` and `logs/{tag}_{timestamp}.stderr.log`
- Agent audit trail in `logs/audit.db` (SQLite)

**Logs:**
- **Approach:** File-based logging to `logs/` directory
- Server logs: `logs/start_server.stdout.log`, `logs/start_server.stderr.log`
- Benchmark logs: `logs/token_benchmark_*.stdout.log`, `logs/phase7_preflight.*.log`
- Runtime logs: PID file at `logs/server.pid`
- Audit database: `logs/audit.db` with SQLite backend

**Metrics:**
- Token speed benchmark: measured via `setup.py` (`_measure_token_speed_once`)
- System scoring: 8-factor weighted scoring in `scripts/system_check.py`
- Eval results: `tests/benchmark_results.md` and `agent-rs/eval-results.json`

## CI/CD & Deployment

**Hosting:**
- **Local machine** — No cloud hosting; runs entirely on user's hardware
- Deployed via `python setup.py` (first-time setup) and `python start.py` (launcher)
- Packaged via `scripts/build_zip.py` into `gpt-oss-agent-release.zip`

**CI Pipeline:**
- **GitHub Actions** (`.github/workflows/ci.yml`)
  - `test-python` job: Ubuntu latest, Python 3.11, runs `pytest tests/`
  - `test-rust` job: Ubuntu latest, stable Rust toolchain, runs `cargo test --manifest-path agent-rs/Cargo.toml`
  - Branches: `main`, `razorpay-buildathon`

**Build:**
- llama.cpp built via CMake with backend-specific flags (CUDA/Vulkan/OpenVINO/CPU)
- Rust agent built via `cargo build` / `cargo run`
- Web UI built via `npm run build` (Vite + TypeScript)

**Deployment Target:**
- Local Linux, Windows, or macOS machine
- No Docker deployment (Docker checked as optional sandbox via `bollard`, but not primary deployment)

## Environment Configuration

**Required env vars:**
- `HELIX_MODEL_NAME` — Default model name override
- `HELIX_MODEL_PATH` — Path to GGUF model file
- `HELIX_SERVER_PORT` — Port for LLM server (default 8080)
- `HELIX_BACKEND_HINT` — Backend override (cuda/vulkan/openvino/cpu)
- `HELIX_GPU_LAYERS` — GPU offload layer count
- `HELIX_CONTEXT_SIZE` — Context window size
- `HELIX_CPU_THREADS` — CPU thread count
- `HELIX_EXEC_MODE` — Agent execution mode (agentic/chat)
- `HELIX_UI_MODE` — Interface mode (terminal/tui/web)
- `HELIX_JUDGE_URL` — URL for benchmark judge endpoint
- `HELIX_EVAL_MAX_TASKS` — Max eval tasks
- `HELIX_RUN_AGENTIC_PREFLIGHT` — Run agentic benchmark (y/N)
- `HELIX_LOW_END_MODE` — Enable low-end optimizations
- `HELIX_GPU_VRAM_GB` — Override GPU VRAM detection
- `HELIX_PROFILE_PATH` — Override onboarding profile path
- `HELIX_SESSION_DIR` — Override session directory
- `HELIX_RUNTIME_PROFILE` — Apply runtime profile override

**Secrets location:**
- No secrets stored in the repository
- No `.env` files present
- Model downloads are public (HuggingFace)
- Docker sandboxing may require Docker daemon credentials (external)

## Webhooks & Callbacks

**Incoming:**
- **None** — No webhook endpoints configured
- The local LLM server exposes an OpenAI-compatible HTTP API on `127.0.0.1:8080` but is not a webhook receiver

**Outgoing:**
- **None** — No outgoing webhook calls to external services
- All communication is localhost-only between Python scripts, Rust agent, and LLM server

---

*Integration audit: 2026-09-05*
