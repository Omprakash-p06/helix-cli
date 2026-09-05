# Technology Stack

**Analysis Date:** 2026-09-05

## Languages

**Primary:**
- **Python 3.10+** — Setup/launcher, model-server launcher, hardware detection, model installation, onboarding profiles (`setup.py`, `start.py`, `scripts/*.py`)
- **Rust (2024 Edition)** — Agent orchestrator (`agent-rs`): terminal TUI, tool runtime, axum HTTP server, security policy engine, context engine, tamper-evident audit ledger, and the Razorpay revenue-recovery subsystem (`agent-rs/src/`)
- **TypeScript / React** — `web-ui` browser frontend (React 19, Vite, Tailwind CSS)

**Secondary:**
- **C/C++** — llama.cpp inference engine (built from source via CMake, gitignored local build in `llama.cpp/`)
- **SQL** — SQLite DDL/queries embedded in Rust via `rusqlite` (`agent-rs/src/audit.rs`, `agent-rs/src/razorpay/audit.rs`, `agent-rs/src/context/`)

## Runtime

**Environment:**
- **Python 3.10+** (used by `setup.py`, `start.py`, `scripts/`; GitHub Actions CI runs Python 3.11)
- **Rust Toolchain (rustup/cargo, edition 2024)** — required to compile and run `agent-rs`
- **Node.js 18+** (dev server and build runner for `web-ui`)

**Package Manager:**
- `pip` — Python dependencies (`requests`, `tqdm`, `openai`, `huggingface_hub`, `pytest`, `pytest-asyncio`, `pytest-cov`)
- `cargo` — Rust dependencies (locked in `agent-rs/Cargo.lock`)
- `npm` — Web UI dependencies (locked in `web-ui/package.json`)

## Frameworks

**Core (Python):**
- `requests` — HTTP for model downloads and server health checks (`scripts/system_check.py`, `scripts/download_model.py`)
- `openai` — OpenAI-compatible chat client protocol for inference pings (`start.py`, `tests/eval.py`)
- `huggingface_hub` — model discovery and GGUF quantization downloads (`scripts/model_install.py`)
- `tqdm`, `cmake` (via pip) — terminal progress meters and llama.cpp build bootstrapping

**Core (Rust — agent orchestrator):**
- `tokio` 1.43 (full) — async execution runtime
- `axum` 0.7 + `tower-http` 0.5 (cors) — HTTP server (`agent-rs/src/server.rs`) for web/API endpoints with SSE streaming
- `reqwest` 0.12.9 (json, stream) — HTTP client to the local LLM server and Razorpay payment adapter
- `rustyline` 15 + `rustyline-derive` 0.10 — terminal REPL with history
- `ratatui` 0.26 + `crossterm` 0.27 + `tui-input` 0.8 — terminal user interface (`agent-rs/src/tui/`)
- `serde` / `serde_json` 1.0, `schemars` 1.2.1 — serialization and JSON-schema tool payload generation
- `async-openai` 0.33.1 — OpenAI protocol data structures and types
- `tiktoken-rs` 0.9.1 — BPE token calculation; `sysinfo` 0.38.4 — system hardware interrogation

**Core (Rust — intelligence & context):**
- `tree-sitter` 0.24 + `tree-sitter-rust` 0.23 — AST symbol indexing (`agent-rs/src/context/indexer.rs`)
- `petgraph` 0.6 — workspace dependency graph construction (`agent-rs/src/context/skeleton.rs`)
- `rusqlite` 0.39.0 (bundled) — embedded SQLite for audit databases and context memory
- `scraper` 0.21 + `htmd` 0.1 — HTML parsing and Markdown conversion for web research (`agent-rs/src/agent_core/web_research/`)
- `governor` 0.6 + `nonzero_ext` 0.3 — rate limiting; `evtx` 0.8.1 — Windows Event Log parsing

**Core (Rust — security):**
- `bollard` 0.20.2 — Docker daemon API client for isolated sandbox execution (`agent-rs/src/security/sandbox.rs`)
- `shell-sanitize` 0.1.0, `path-security` 0.2.0, `soft-canonicalize` 0.5.6 — command sanitization and filesystem jail validation
- `windows-service` 0.8.0 / `service-manager` 0.11 — OS service daemon management

**Core (Rust — Razorpay revenue recovery subsystem):**
- `chrono` 0.4.44 — UTC timestamps on payment events and cryptographic audit entries
- `sha2` 0.11.0 + `hex` 0.4.3 — SHA-256 hash chaining for tamper-evident financial ledgers
- `rusqlite` 0.39.0 — SQLite persistence for `FinancialAuditLedger` (`financial_audit` table)
- `reqwest` 0.12.9 — HTTP capture requests via `RazorpayAdapter`

**Testing (Rust dev-dependencies):**
- `tempfile` 3.10 — isolated temporary directories and SQLite test databases
- `mockall` 0.13 — trait mocking
- `mockito` 1.4 — HTTP mock server for network testing

**Web UI (`web-ui/`):**
- `react` ^19.2.4 + `react-dom` ^19.2.4 — UI framework
- `react-markdown` ^10.1.0 + `rehype-raw` ^7.0.0 — Markdown message rendering
- `lucide-react` ^0.577.0 — UI iconography
- `vite` ^8.0.1 + `@vitejs/plugin-react` ^6.0.1 — build tool and dev server
- `tailwindcss` ^3.4.19 + `postcss` ^8.5.8 + `autoprefixer` ^10.4.27 — utility-first styling
- `typescript` ~5.9.3 + `eslint` ^9.39.4 — type checking and linting

## Key Dependencies

**Critical (LLM Inference):**
- `llama.cpp` — primary inference engine (source cloned at repo root, gitignored); provides `llama-server` binary
- `KoboldCPP` — fallback inference binary; auto-detected via `/v1/models` endpoint checks

**Critical (Agent Core):**
- `tokio` + `axum` + `reqwest` — async loop, HTTP serving, and LLM communication
- `rusqlite` (bundled) — audit store (`logs/audit.db`) and context index (`.helix/helix_context.db`)
- `tree-sitter` — AST-based workspace symbol indexer
- `tiktoken-rs` — context window token budgeting

**Critical (Razorpay Subsystem):**
- `sha2` + `hex` + `chrono` — SHA-256 tamper-evident ledger chaining with millisecond timestamps
- `rusqlite` — append-only financial audit table

## Configuration

**Environment:**
- `scripts/config.py` — primary Python configuration (server host/port, active model, GPU layers, context window, security blocklists)
- `agent-rs/src/config.rs` — Rust `AppConfig` (loaded via Python runtime interrogation + `HELIX_*` environment variable overrides)
- Persistence: `~/.helix/onboarding_profile.json` stores user profile preferences across sessions

**Supported Environment Overrides:**
- `HELIX_MODEL_NAME`, `HELIX_MODEL_PATH` — active model selection
- `HELIX_SERVER_PORT` — model server listening port (default: `8080`)
- `HELIX_BACKEND_HINT` — backend preference (`cuda`, `vulkan`, `openvino`, `cpu`)
- `HELIX_GPU_LAYERS` — number of layers offloaded to GPU
- `HELIX_CONTEXT_SIZE` — LLM context window size in tokens
- `HELIX_CPU_THREADS` — CPU threads for inference
- `HELIX_EXEC_MODE` — security policy mode (`readonly`, `workspace_write`, `full_exec`)
- `HELIX_UI_MODE` — interface mode (`tui`, `repl`, `web`)
- `HELIX_RUNTIME_PROFILE` — hardware profile override (`tier1_low`, `tier2_mid`, `tier3_high`)
- `HELIX_FORCE_TOOL_GRAMMAR` — force GBNF grammar for tool calling
- `AGENT_PERSONA` — agent system prompt persona
- `RAZORPAY_API_KEY` — API key for Razorpay adapter (test-mode-only; defaults to `mock://` with no outbound requests)

## Platform Requirements

**Development:**
- OS: Windows 10/11, Ubuntu/Debian Linux, macOS
- Languages: Python 3.10+, Rust (edition 2024), Node.js 18+
- Build Tools: CMake 3.x+, C++ compiler (MSVC on Windows, GCC/Clang on Linux), Git

**Production:**
- Deployment target: Local workstation / edge machine (zero cloud lock-in)
- Hardware: Minimum 8 GB RAM (16+ GB recommended for 20B/27B models)
- GPU: Optional NVIDIA CUDA, AMD/Intel Vulkan, or Intel OpenVINO acceleration

**CI Workflow (`.github/workflows/ci.yml`):**
- `test-python`: runs on `ubuntu-latest` with Python 3.11, executing `pytest tests/`
- `test-rust`: runs on `ubuntu-latest` with Rust stable toolchain, executing `cargo test --manifest-path agent-rs/Cargo.toml` followed by `rustsec/audit-check`

---

*Stack analysis: 2026-09-05*
