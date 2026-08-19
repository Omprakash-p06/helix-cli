# External Integrations

**Analysis Date:** 2026-08-19

## APIs & External Services

**Model Distribution (Hugging Face Hub):**
- Used for GGUF model downloads and repo discovery.
  - Client: `huggingface_hub` Python package (`hf_hub_download`) with `requests` + `tqdm` fallback (`scripts/model_install.py:105-145`, `scripts/download_model.py`)
  - REST endpoints hit directly: search `https://huggingface.co/api/models` and tree `https://huggingface.co/api/models/{repo}/tree/main` (`setup.py:295-321`)
  - Auth: none (public repos). No HF token used anywhere.
  - Trusted registry pins revision + SHA256 for integrity verification: GPT-OSS-20B (`DavidAU/OpenAi-GPT-oss-20b-abliterated-uncensored-NEO-Imatrix-gguf`), Qwen3.5-9B-Uncensored (`HauhauCS/Qwen3.5-9B-Uncensored-HauhauCS-Aggressive`), Qwen-3.6-27B/35B-MoE (`Qwen/Qwen3.6-27B-Instruct-GGUF`, `Qwen/Qwen3.6-35B-Instruct-GGUF`), Gemma-4-E4B (`unsloth/gemma-4-E4B-it-GGUF`) — see `scripts/model_install.py:11-46` and `scripts/download_model.py:36-55`

**Local LLM Inference Endpoint (primary integration point):**
- The Rust agent talks exclusively to an OpenAI-compatible REST API served locally by `llama-server` (llama.cpp) or KoboldCPP.
  - Base URL: `http://127.0.0.1:8080/v1` (from `scripts/config.py:399-410`; overridable via `HELIX_SERVER_PORT`)
  - Endpoints used: `/v1/models`, `/v1/chat/completions` (streaming + tool calls), `/v1/completions` (token-speed benchmark), `/v1/tokenize`, plus llama.cpp `/props` for capability probing (`agent-rs/src/config.rs:168-235`)
  - Client: raw `reqwest` (`agent-rs/src/main.rs:352`, `agent-rs/src/server.rs:254`, `agent-rs/src/context/compaction.rs:47`). The `async-openai` crate is declared in `agent-rs/Cargo.toml` but never used.
  - Request building: `agent-rs/src/main.rs:396-402` (chat probe), `agent-rs/src/server.rs:239-251` (grammar + tools payload injection)
  - Server flavor detection (llama.cpp vs KoboldCPP) via `/v1/models` body sniffing (`agent-rs/src/main.rs:19-39`)

**KoboldCPP GitHub Releases:**
- Fallback inference binary downloaded at setup: `koboldcpp.exe` (Windows), `koboldcpp-linux-x64`, `koboldcpp-mac-x64` from `https://github.com/LostRuins/koboldcpp/releases/latest/download/...` (`setup.py:41-45`)

**llama.cpp GitHub Repository:**
- Source cloned from `https://github.com/ggerganov/llama.cpp.git` at setup when absent (`setup.py:497-503`); directory is gitignored.

**Web Search / Research (direct HTTP, no API keys):**
- DuckDuckGo HTML search: `https://html.duckduckgo.com/html/?q=...` (`agent-rs/src/agent_core/web_research/planner.rs:51`)
- docs.rs and crates.io for crate documentation lookups (`agent-rs/src/agent_core/web_research/planner.rs:39-45`)
- Fetch worker: `reqwest` GET with 30s timeout, 1MB body cap, SSRF guard (`is_ssrf_safe` in `agent-rs/src/agent_core/web_research/sanitize.rs`), 2 req/s rate limit, HTML→Markdown via `scraper` + `htmd` (`agent-rs/src/agent_core/web_research/worker.rs`)

**Docker Daemon (local socket):**
- Sandboxed interpreter execution via `bollard` (`Docker::connect_with_local_defaults()`), creates containers from `alpine:3.20` image, bind-mounts the workspace with target `/workspace`, restricted to workspace paths (`agent-rs/src/security/sandbox.rs:77-200`)

**CI:**
- GitHub Actions `.github/workflows/ci.yml` — `actions/checkout@v4`, `actions/setup-python@v5` (3.11), `dtolnay/rust-toolchain@stable`; runs `pytest tests/` and `cargo test --manifest-path agent-rs/Cargo.toml` on `ubuntu-latest`; installs `ripgrep` for Rust tests.

## Data Storage

**Databases:**
- SQLite via `rusqlite` (bundled, no server) — three distinct stores:
  - `logs/audit.db` — tamper-evident audit trail of policy decisions and tool executions, hash-chained rows (`agent-rs/src/audit.rs:32-60`; configured at `scripts/config.py:437`)
  - `.helix/helix_context.db` — context engine: code index, memory, web-research evidence in one file (`agent-rs/src/context/mod.rs:129-157`, path set at `agent-rs/src/main.rs:646-649`); SQLite files `.helix/helix_context.db{,-shm,-wal}` present at runtime
  - `~/.helix/sessions/` — session state files (`agent-rs/src/session.rs:123`)
- Connection: `rusqlite::Connection::open` (file path), `open_in_memory` in tests.

**File Storage:**
- Local filesystem only. `models/` (GGUF weights, gitignored), `logs/` (server stdout/stderr, benchmark logs, token-benchmark reports), `.helix/` (runtime DB, backups at `.helix/backups` via `agent-rs/src/agent_core/repair/snapshots.rs`, PID file), REPL history at `~/.helix_history` (`agent-rs/src/input.rs:61`).

**Caching:**
- In-process only: LRU token-count cache (`agent-rs/src/tokens.rs:28`). No external cache/Redis.

## Authentication & Identity

**Auth Provider:**
- None. The system is explicitly local-first: "no cloud APIs, no data leaving your computer" (`README.md:3`). No API keys, OAuth, or cloud accounts are used anywhere. All endpoints bind to `127.0.0.1`.
  - Implementation: OpenAI-compatible endpoint on loopback with no auth; web API uses `CorsLayer::permissive()` (`agent-rs/src/server.rs:105`).

## Monitoring & Observability

**Error Tracking:**
- None (no Sentry/DataDog/etc.).

**Logs:**
- File-based: `logs/start_server.stdout.log`, `logs/start_server.stderr.log` (redirected by `start.py:261-264`); timestamped per-run logs for llama-server and token benchmarks (`setup.py:607-619`); `logs/audit.db` SQLite audit trail; watchdog state in `agent-rs/src/watchdog.rs`. Benchmarks write `tests/benchmark_results.md` (`tests/eval.py:15`).

## CI/CD & Deployment

**Hosting:**
- None — local desktop application; no cloud deployment target.

**CI Pipeline:**
- GitHub Actions (`.github/workflows/ci.yml`): Python tests (pytest) + Rust tests (cargo test). No publish/deploy steps.

## Environment Configuration

**Required env vars:**
- None strictly required — `scripts/config.py` supplies defaults and `setup.py` generates tuned values. Optional overrides are listed in STACK.md (the `HELIX_*` family).

**Secrets location:**
- No secrets file exists. No `.env` files present. Model registry hashes are committed in plain Python (`scripts/model_install.py`). HF access tokens are never configured.

## Webhooks & Callbacks

**Incoming:**
- None external. The Rust agent exposes a loopback web API in web mode (not a webhook receiver): `POST /chat` (SSE stream), `GET /health`, `GET /v1/status`, `GET /v1/tools`, `GET /v1/context` on `http://127.0.0.1:3000` (`agent-rs/src/server.rs:99-112`). The web UI consumes it via `fetch` on `http://127.0.0.1:{port}/chat` (`web-ui/src/App.tsx:38`).

**Outgoing:**
- None. All outbound HTTP is request/response: Hugging Face downloads, DuckDuckGo/docs.rs/crates.io research fetches, and the local LLM endpoint. No callbacks are registered with third parties.

---

*Integration audit: 2026-08-19*
