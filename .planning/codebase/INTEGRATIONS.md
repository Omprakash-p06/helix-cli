# External Integrations

**Analysis Date:** 2026-08-18

## APIs & External Services

**LLM Inference (local, OpenAI-compatible):**
- llama.cpp `llama-server` — primary inference engine. OpenAI-compatible REST API on `http://127.0.0.1:8080/v1`. Endpoints used: `/v1/models`, `/v1/chat/completions`, `/props` (Jinja/function-calling detection in `agent-rs/src/config.rs` `probe_backend_capabilities`, line 147).
  - Launcher: `scripts/start_server.py` `run_llama_server` (line 97); binary at `llama.cpp/build/bin/llama-server[.exe]`
  - Client: raw `reqwest` HTTP calls + `async-openai 0.33.1` — no SDK-level auth (local only)
- KoboldCPP — fallback inference engine (same `/v1/*` surface, identified by `detect_server_flavor` via response body containing "kobold", `agent-rs/src/main.rs` line 19). Uses GBNF grammar for tool-calling (`should_enable_tool_grammar`, `main.rs` line 167).
  - Launcher: `scripts/start_server.py` `run_koboldcpp` (line 189)
- No external/cloud LLM API keys used — strictly local-first by design (README: "no cloud APIs, no data leaving your computer").

**HuggingFace Hub:**
- Model download — GGUF files pulled via `huggingface_hub.hf_hub_download` with `requests` streaming fallback to `https://huggingface.co/{repo}/resolve/{revision}/{filename}` (`scripts/model_install.py` `download_model_to_staging`, line 97)
- Repo search API — `GET https://huggingface.co/api/models?search=<q>&limit=10` (`setup.py` `hf_repo_search`, line 295)
- Repo tree API — `GET https://huggingface.co/api/models/{repo_id}/tree/main` to list `.gguf` files (`setup.py` `hf_tree_for_repo`, line 311)
- Trusted model registry with pinned revisions + SHA256 verification in `scripts/model_install.py` `TRUSTED_MODELS` (line 11). Unpinned models are blocked unless `allow_unverified` (setup interactive flow).
- Default models (setup.py `DEFAULT_MODELS`, line 28): `DavidAU/OpenAi-GPT-oss-20b-abliterated-uncensored-NEO-Imatrix-gguf`, `HauhauCS/Qwen3.5-9B-Uncensored-HauhauCS-Aggressive`

**Web Research (agent tool):**
- DuckDuckGo HTML search — `https://html.duckduckgo.com/html/?q=<query>+rust` (`agent-rs/src/agent_core/web_research/planner.rs` line 51)
- docs.rs — `https://docs.rs/<crate>` for crate docs fetches (`planner.rs` line 39)
- crates.io — `https://crates.io/crates/<crate>` (`planner.rs` line 43)
- Fetches are SSRF-guarded (`sanitize.rs` `is_ssrf_safe` blocks loopback/private/cloud-metadata IPs incl. decimal/hex/IPv6 encodings), rate-limited by `governor` at 2 req/s, body-size capped, HTML sanitized to Markdown via `scraper` + `htmd` (`worker.rs` `reqwest_fetch`, line 131; `sanitize.rs` line 129)

**GitHub (source fetch at setup):**
- `git clone https://github.com/ggerganov/llama.cpp.git` — performed by `setup.py` if `llama.cpp/` is absent (line 499); NOT a git submodule
- KoboldCPP binary download — `https://github.com/LostRuins/koboldcpp/releases/latest/download/koboldcpp-{win-x64|linux-x64|mac-x64}` per OS (`setup.py` `KOBOLD_URLS`, line 41)

## Data Storage

**Databases (all local SQLite via `rusqlite` bundled):**
- `logs/audit.db` — tamper-evident tool-execution audit log with SHA-256 hash chain (`agent-rs/src/audit.rs`, path from `AUDIT_DB_PATH` in `scripts/config.py` line 437). Tables: `audit_logs` + indexes on timestamp/path/tool/decision/outcome.
- `.helix/helix_context.db` — single context DB opened with three connections (`agent-rs/src/context/mod.rs` line 100):
  - `symbol_cache` / `symbols` / `import_edges` — tree-sitter Rust symbol index (`context/indexer.rs` line 32)
  - `sessions` / `memory` / `edit_ledger` — durable agent memory with SQLite FTS5 (`context/memory.rs` line 81)
  - `research_sources` / `research_evidence` / `research_citations` / `research_freshness_cache` — web research evidence store (`agent_core/web_research/store.rs` line 23)

**File Storage:**
- Local filesystem only. GGUF models in `models/` (staged via `models/.staging/` then moved by `scripts/model_install.py` `activate_model`, line 148); snapshots/backups in `.helix/backups/` (`agent-rs/src/main.rs` line 627); runtime logs in `logs/` (`start_server.stdout.log`, `start_server.stderr.log`, per-run `*.stdout.log`/`*.stderr.log`, `server.pid`).

**Sessions/State (JSON):**
- `~/.helix/onboarding_profile.json` — user preferences (`scripts/onboarding_profile.py`)
- `~/.helix/sessions/session.{latest|named}.json` — conversation sessions (`agent-rs/src/session.rs`; path via `HELIX_SESSION_DIR` or `~/.helix/sessions`)

**Caching:**
- In-process only: web-research freshness cache in SQLite (`research_freshness_cache`); no external cache service

## Authentication & Identity

**Auth Provider:**
- None external. Local-first: no API keys, no OAuth, no cloud identity.
- Local authorization model: permission tiers `read_only` / `workspace_write` / `full_exec` (`agent-rs/src/security/policy.rs` `PermissionTier`, line 12; configured via `TOOL_PERMISSION_TIER` in `scripts/config.py` line 431) plus command blocklists (`BLOCKLIST` in `scripts/config.py` line 147, `DANGEROUS_COMMANDS`) and interactive confirmation (`REQUIRE_CONFIRMATION`).
- Implementation: `agent_core/tool_runtime.rs` policy evaluation + `tui/approval.rs` `InquirePermissionRequester`; optional Docker sandbox (`security/sandbox.rs`, `bollard`) for isolated command execution.

## Monitoring & Observability

**Error Tracking:**
- None external. Diagnostics are local-only: stderr log parsing for OOM/CUDA errors (`agent-rs/src/main.rs` `latest_oom_excerpt`, line 200; `scripts/start_server.py` line 284), watchdog with restart/backoff (`agent-rs/src/watchdog.rs`).

**Logs:**
- Plain-text files in `logs/` (Python server bootstrap) plus console output; audit events in SQLite (`logs/audit.db`). Query via `--audit-query` flag (`agent-rs/src/main.rs` line 718) which also verifies the hash chain (`store.verify_chain()`).

## CI/CD & Deployment

**Hosting:**
- No hosting — local desktop runtime. Packaging helper exists: `scripts/build_zip.py` (zip artifact), `scripts/start_agent.sh`, `scripts/start_server.sh`.

**CI Pipeline:**
- GitHub Actions — `.github/workflows/ci.yml`: on push/PR to `main`; `test-python` job (ubuntu-latest, Python 3.11, `pip install requests tqdm openai huggingface_hub pytest pytest-asyncio pytest-cov`, `python -m pytest tests/`); `test-rust` job (ubuntu-latest, `dtolnay/rust-toolchain@stable`, `cargo test --manifest-path agent-rs/Cargo.toml`).

## Environment Configuration

**Required env vars:**
- None strictly required — everything has defaults in `scripts/config.py`. Optional overrides: `HELIX_MODEL_PATH`, `HELIX_MODEL_NAME`, `HELIX_SERVER_PORT` (default 8080), `HELIX_UI_MODE`, `HELIX_EXEC_MODE`, `AGENT_PERSONA`, `HELIX_GPU_LAYERS`, `HELIX_CONTEXT_SIZE`. Eval harness: `HELIX_JUDGE_URL`, `HELIX_JUDGE_TIMEOUT_S`, `HELIX_EVAL_MAX_TASKS`, `HELIX_EVAL_CATEGORIES`, `AGENT_BIN`. Full list in `STACK.md` → Configuration.

**Secrets location:**
- No secrets. No `.env` files, no key files, no credential files detected in the repo (verified by scan).

## Webhooks & Callbacks

**Incoming:**
- None. The only inbound HTTP surface is local: llama-server `/v1/*` on `127.0.0.1:8080` and the Rust axum API on `127.0.0.1:3000` (port resolution order: `HELIX_SERVER_PORT` → `HELIX_PORT` → 3000, `agent-rs/src/server.rs` line 99; routes `/chat`, `/health`, `/v1/status`, `/v1/tools`, `/v1/context`, CORS permissive).

**Outgoing:**
- Agent tool-triggered: web research fetches (DuckDuckGo/docs.rs/crates.io), Docker daemon operations (local socket via `bollard`), subprocess calls to `git`, `python`, `gsd-sdk` (GSD slash-command integration in `agent-rs/src/main.rs` line 969), `nvidia-smi` (VRAM detection, `scripts/config.py` line 46), `rg` (system file search tool), `taskkill`/`os.kill` (server cleanup, `start.py` line 236).

---

*Integration audit: 2026-08-18*