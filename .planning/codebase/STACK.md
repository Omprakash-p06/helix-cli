# Technology Stack

**Analysis Date:** 2026-09-05

## Languages

**Primary:**
- **Python 3.10+** — Setup/launcher, model-server launcher, hardware detection, model install, onboarding profile
- **Rust (2024 Edition)** — Agent orchestrator (`agent-rs`): TUI, tool runtime, HTTP server, security layer, context engine, audit, and the Razorpay revenue-recovery subsystem
- **TypeScript / React** — `web-ui` browser frontend (currently a minimal Vite scaffold)

**Secondary:**
- **C/C++** — llama.cpp inference engine (built from source, gitignored local build)
- **SQL** — SQLite DDL embedded in Rust (`src/audit.rs`, `src/razorpay/audit.rs`)

## Runtime

**Environment:**
- Python 3.10+ (used by `setup.py`, `start.py`, `scripts/`); CI runs 3.11
- Rust toolchain (rustup/cargo, edition 2024) — required to build/run `agent-rs`
- Node.js 18+ (dev server for `web-ui`)

**Package Manager:**
- `pip` — Python deps (requests, tqdm, openai, huggingface_hub, cmake)
- `cargo` — Rust deps (locked in `agent-rs/Cargo.lock`)
- `npm` — Web UI deps (locked in `web-ui/package-lock.json`)

## Frameworks

**Core (Python):**
- `requests` — HTTP for model downloads, server health checks
- `openai` — OpenAI-compatible chat client
- `huggingface_hub` — model discovery/download
- `tqdm`, `cmake` (via pip) — progress bars, llama.cpp build bootstrap

**Core (Rust — agent):**
- `tokio` 1.43 (full) — async runtime
- `axum` 0.7 + `tower-http` 0.5 (cors) — HTTP server (`src/server.rs`) for web/API mode
- `reqwest` 0.12.9 (json, stream) — HTTP client to the local LLM server and Razorpay adapter
- `rustyline` 15 + `rustyline-derive` — terminal REPL
- `ratatui` 0.26 + `crossterm` 0.27 + `tui-input` 0.8 — TUI
- `serde`/`serde_json` 1.x, `schemars` 1.2 — serialization + JSON-schema tool payloads
- `async-openai` 0.33.1 — OpenAI protocol types/client
- `tiktoken-rs` 0.9.1 — token counting; `sysinfo` 0.38.4 — hardware detection

**Core (Rust — context/intelligence):**
- `tree-sitter` 0.24 + `tree-sitter-rust` 0.23 — symbol indexing (context engine)
- `petgraph` 0.6 — dependency graph for repo skeleton/routing
- `rusqlite` 0.39 (bundled) — SQLite for audit DBs and context index
- `scraper` 0.21 + `htmd` 0.1 — web research pipeline (Planner/Worker/Synthesizer)
- `governor` 0.6 — rate limiting; `evtx` 0.8.1 — Windows Event Log parsing

**Core (Rust — security):**
- `bollard` 0.20.2 — Docker sandbox client
- `shell-sanitize` 0.1.0, `path-security` 0.2.0, `soft-canonicalize` 0.5.6 — command/path safety
- `windows-service` 0.8.0 / `service-manager` 0.11 — OS service support

**Razorpay revenue-recovery subsystem (Rust):**
- `chrono` 0.4.44 — UTC timestamps on events/audit records
- `sha2` 0.11.0 + `hex` 0.4.3 — SHA-256 hash chaining for the financial audit ledger
- `rusqlite` 0.39 — `FinancialAuditLedger` persistence (`financial_audit` table)
- `reqwest` — HTTP capture calls through `RazorpayAdapter`

**Testing (Rust dev-dependencies):**
- `mockall` 0.13 — trait mocking
- `mockito` 1.4 — local mock HTTP server (adapter/validation tests)
- `tempfile` 3.10 — temp SQLite DBs for audit/idempotency tests

**Web UI (`web-ui/`):**
- `react` ^19.2.4, `react-dom`, `react-markdown` ^10.1.0, `rehype-raw` ^7.0.0, `lucide-react` ^0.577.0
- `vite` ^8.0.1, `typescript` ~5.9.3, `tailwindcss` ^3.4.19, `eslint` ^9.39.4

**Build/Dev:**
- `cmake`/`ninja` — llama.cpp builds (CUDA/Vulkan/OpenVINO/CPU backends)
- GitHub Actions — CI (`.github/workflows/ci.yml`)

## Key Dependencies

**Critical (LLM inference):**
- `llama.cpp` — inference engine (source cloned at repo root, gitignored); GGUF quantized models in `models/`
- `KoboldCPP` — fallback binary; detected via `/v1/models` response ("kobold" vs "llama")

**Critical (agent-rs):**
- `tokio` + `axum` + `reqwest` — async runtime, HTTP server, LLM client
- `rusqlite` (bundled) — audit store (`logs/audit.db`) and context index (`.helix/helix_context.db`)
- `tiktoken-rs` — token budgeting; `tree-sitter` — symbol index

**Critical (razorpay subsystem):**
- `chrono`, `sha2`, `hex` — timestamped, hash-chained financial audit trail
- `rusqlite` — append-only `financial_audit` ledger

## Configuration

**Environment:**
- `scripts/config.py` — central Python config (host/port, model path, GPU layers, context size)
- `agent-rs/src/config.rs` — Rust `AppConfig` (loaded from Python runtime + `HELIX_*` env overrides)
- Env overrides: `HELIX_MODEL_NAME`, `HELIX_MODEL_PATH`, `HELIX_SERVER_PORT`, `HELIX_BACKEND_HINT`, `HELIX_GPU_LAYERS`, `HELIX_CONTEXT_SIZE`, `HELIX_CPU_THREADS`, `HELIX_EXEC_MODE`, `HELIX_UI_MODE`, `HELIX_RUNTIME_PROFILE`, `HELIX_CHAT_MAX_TOKENS`, `HELIX_HTTP_RETRY_DELAY_MS`, `HELIX_RECOVERY_RETRY_ATTEMPTS`, `HELIX_SERVER_STARTUP_TIMEOUT_S`, `HELIX_FORCE_TOOL_GRAMMAR`, `AGENT_PERSONA`
- Razorpay: `RAZORPAY_API_KEY` (only consulted for real HTTP capture calls; adapter defaults to `test_mode: true` and `mock://` short-circuits)
- `~/.helix/onboarding_profile.json` — persisted user profile

**Key Config Values:**
- `SERVER_HOST = "127.0.0.1"`, `SERVER_PORT = 8080`, `BASE_URL = http://127.0.0.1:8080/v1`
- Audit DB: `logs/audit.db`; context DB: `.helix/helix_context.db`; backups: `.helix/backups`
- `PolicyConfig` defaults (razorpay): `max_retries: 3`, recovery band ₹1–₹1,000, `risk_threshold: 0.7`

## Platform Requirements

**Development:**
- Python 3.10+, Rust toolchain, CMake 3.x+, Git, Node.js 18+
- Optional GPU toolkits: CUDA, Vulkan SDK, OpenVINO

**Production:**
- Local-first: Linux/Windows/macOS, x86_64/ARM64, CPU-only or CUDA/Vulkan/OpenVINO GPU
- Min RAM 8 GB (tiered runtime profiles in `src/runtime_profile.rs`)
- No cloud deployment; packaging via `scripts/build_zip.py`

**Rust CI (`.github/workflows/ci.yml`):**
- `test-python`: pytest on `tests/` (Python 3.11)
- `test-rust`: `cargo test --manifest-path agent-rs/Cargo.toml` + `rustsec/audit-check` (continue-on-error)

---

*Stack analysis: 2026-09-05*
*Update after major dependency changes*
