# Technology Stack

**Analysis Date:** 2026-08-19

## Languages

**Primary:**
- Python 3.10+ - Setup, launcher, and model-server orchestration layer (`setup.py`, `start.py`, `scripts/*.py`). CI pins 3.11 (`.github/workflows/ci.yml`); local bytecode cache shows CPython 3.13 (`scripts/__pycache__/*.cpython-313.pyc`). No `requirements.txt` or `pyproject.toml` exists — dependencies are installed imperatively by `setup.py:95` (`install_python_dependencies`).
- Rust (edition 2024, stable toolchain via rustup) - Agent orchestrator, tool runtime, security policy, context engine, TUI, and web API server (`agent-rs/`). Single crate with lib target `agent_rs` and bin target `helix-agent` (`agent-rs/Cargo.toml`).

**Secondary:**
- TypeScript 5.9 - Web UI frontend (`web-ui/src/**`), strict mode (`web-ui/tsconfig.app.json`).
- C/C++ - llama.cpp inference engine, cloned and compiled at setup time; source is gitignored (`setup.py:493` `build_llama_cpp`).
- HTML/CSS - Tailwind-styled React components (`web-ui/src/App.css`, `web-ui/src/index.css`).
- Bash - Helper launchers (`scripts/start_server.sh`, `scripts/start_agent.sh`).

## Runtime

**Environment:**
- Python 3.10+ (CPython)
- Rust stable (installed automatically via rustup/winget in `setup.py:115` `install_rust_toolchain_if_missing`)
- Node.js + npm for the web UI (`start.py:379`)
- CMake + C++ build tools (Visual Studio Build Tools / `vcvars64.bat` on Windows, `setup.py:190`)
- Hardware backends (optional): NVIDIA CUDA Toolkit (nvcc), Vulkan SDK, Intel OpenVINO

**Package Manager:**
- Python: pip (no lockfile — ad-hoc installs in `setup.py:97`: `requests`, `tqdm`, `openai`, `huggingface_hub`; plus `cmake` and optional `openvino` at `setup.py:1271`)
- Rust: cargo + `agent-rs/Cargo.lock` (committed)
- Node: npm + `web-ui/package-lock.json` (committed)

## Frameworks

**Core:**
- llama.cpp (`llama-server`) - Primary local LLM inference backend, OpenAI-compatible `/v1` API on `http://127.0.0.1:8080/v1`. Built with CMake backend flags `GGML_CUDA` / `GGML_VULKAN` / `GGML_OPENVINO` (`setup.py:511-532`).
- KoboldCPP - Fallback inference binary downloaded from GitHub releases (`setup.py:41` `KOBOLD_URLS`), same OpenAI-compatible API surface.
- Tokio 1.50.0 - Async runtime for the Rust agent (`agent-rs/Cargo.lock`).
- Axum 0.7.9 - Web API server for web UI mode (`agent-rs/src/server.rs`), routes `/chat`, `/health`, `/v1/status`, `/v1/tools`, `/v1/context`, port 3000 by default.
- Ratatui 0.26/0.29 + crossterm 0.27 + tachyonfx 0.11.1 + tui-input + throbber-widgets-tui - TUI mode (`agent-rs/src/tui.rs`).
- React 19.2 + Vite 8 + Tailwind CSS 3.4 - Web UI (`web-ui/`).

**Testing:**
- pytest (Python; `tests/test_*.py`, `pytest-asyncio`, `pytest-cov` installed in CI at `.github/workflows/ci.yml:21`)
- cargo test with `mockall` 0.13, `mockito` 1.4, `tempfile` 3.10 as dev-dependencies (`agent-rs/Cargo.toml:66-69`); 35 `#[cfg(test)]` modules across `agent-rs/src/`
- Rust benchmark/eval harness: `tests/eval.py` + `tests/dataset.json` (agentic tool-call benchmark, judge via local model at `HELIX_JUDGE_URL`)

**Build/Dev:**
- CMake - llama.cpp build (`-DCMAKE_BUILD_TYPE=Release`)
- Vite 8 + `@vitejs/plugin-react` - web dev server / bundler (`web-ui/vite.config.ts`)
- ESLint 9 flat config + typescript-eslint - web linting (`web-ui/eslint.config.js`)
- GitHub Actions - CI (`push`/`pull_request` on `main`)

## Key Dependencies

**Critical:**
- `reqwest` 0.12.28 - All HTTP: LLM API calls, web research fetches, backend probing (`agent-rs/src/main.rs:352`, `agent-rs/src/server.rs:254`, `agent-rs/src/agent_core/web_research/worker.rs`)
- `serde` / `serde_json` 1.0.228 - Config bridge from Python, tool schemas, API payloads
- `rusqlite` 0.39.0 (bundled) - Embedded SQLite for audit log, context engine, and evidence store (no external DB server)
- `gbnf` 0.2.6 - GBNF grammar generation constraining the model to valid tool-call JSON (`agent-rs/src/tools.rs:776` `generate_tool_grammar`)
- `tiktoken-rs` 0.9.1 - cl100k_base token counting for context budgeting (`agent-rs/src/tokens.rs`)
- `schemars` 1.2.1 - JSON Schema generation for tool definitions
- `bollard` 0.20.2 - Docker API client for sandboxed interpreter execution (`agent-rs/src/security/sandbox.rs`)
- `huggingface_hub` (Python) - GGUF model downloads with revision support (`scripts/model_install.py:107`)
- `async-openai` 0.33.1 - Declared in `agent-rs/Cargo.toml:15` but NOT referenced anywhere in `agent-rs/src/`; the agent talks to the OpenAI-compatible endpoint via raw `reqwest` instead. Candidate for removal.

**Infrastructure:**
- `axum` 0.7.9 + `tower-http` (CORS) - local web API
- `tree-sitter` 0.24.7 + `tree-sitter-rust` 0.23 - symbol extraction for codebase indexing (`agent-rs/src/context/indexer.rs`)
- `governor` 0.6.3 - rate limiting for web fetches (2 req/s, `agent-rs/src/agent_core/web_research/worker.rs:42`)
- `scraper` 0.21 + `htmd` 0.1.6 - HTML parsing → Markdown for web research
- `evtx` 0.8.5 - Windows Event Log parsing (`agent-rs/src/agent_core/diagnostics/logs.rs:84`)
- `windows-service` 0.8.0 + `service-manager` 0.11 - Windows service diagnostics/repair (`agent-rs/src/agent_core/diagnostics/system.rs:163`, `agent-rs/src/agent_core/repair/tools.rs`)
- `sysinfo` 0.38, `network-interface`, `num_cpus` - system stats and hardware detection
- `petgraph` 0.6 - graph structures (code dependency analysis)
- `rustyline` 15 - terminal REPL
- `inquire` 0.9 - interactive prompts
- `sha2`, `hex` - audit chain hashing and evidence fingerprints
- `governor` rate limiter + `soft-canonicalize` / `path-security` / `shell-sanitize` - sandbox/path protections

## Configuration

**Environment:**
- No `.env` files exist. All configuration is via `scripts/config.py` (generated/tuned by `setup.py:1025` `generate_config`) plus `HELIX_*` environment variable overrides.
- `scripts/config.py` holds: `MODEL_NAME`, `MODEL_PATH`, `AVAILABLE_MODELS`, `MODEL_CATALOG` (static variant catalog for Qwen-3.6-27B/35B-MoE and Gemma-4-E4B), `SERVER_HOST=127.0.0.1`, `SERVER_PORT=8080`, `BASE_URL=http://127.0.0.1:8080/v1`, `GPU_LAYERS`, `CONTEXT_SIZE`, `CPU_THREADS`, `BATCH_SIZE`, `UBATCH_SIZE`, `BACKEND_HINT`, `KOBOLD_BIN`, `KOBOLDCPP_ARGS`, `CHAT_SYSTEM_PROMPT`, `AGENTIC_SYSTEM_PROMPT`, `REQUIRE_CONFIRMATION`, `TOOL_PERMISSION_TIER`, `LOG_COMMANDS`, `LOG_DIR=logs/`, `AUDIT_ENABLED`, `AUDIT_DB_PATH=logs/audit.db`, `DANGEROUS_COMMANDS`.
- The Rust agent loads this via a Python bridge: `config.rs:64` `load_from_python()` executes `config.py` and parses JSON.

**Key env vars (all optional):**
- `HELIX_UI_MODE` (`terminal`|`tui`|`web`), `HELIX_EXEC_MODE` (`agentic`|`chat`), `AGENT_PERSONA` (`coder`|`researcher`|`os_assistant`)
- `HELIX_MODEL_NAME`, `HELIX_MODEL_PATH`, `HELIX_SERVER_PORT` (default 8080), `HELIX_PORT` (web API, default 3000)
- `HELIX_GPU_LAYERS`, `HELIX_BACKEND_HINT`, `HELIX_CPU_THREADS`, `HELIX_BATCH_SIZE`, `HELIX_UBATCH_SIZE`, `HELIX_CONTEXT_SIZE`, `HELIX_FALLBACK_GPU_LAYERS`, `HELIX_FALLBACK_BACKEND_HINT`, `HELIX_RUNTIME_PROFILE`, `HELIX_GPU_VRAM_GB`
- `HELIX_MIN_TOK_S`, `HELIX_MIN_CONTEXT_SIZE`, `HELIX_LOW_END_MODE`, `HELIX_RUN_AGENTIC_PREFLIGHT`
- `HELIX_CHAT_MAX_TOKENS` (default 1024), `HELIX_HTTP_RETRY_DELAY_MS`, `HELIX_SERVER_STARTUP_TIMEOUT_S`, `HELIX_FORCE_TOOL_GRAMMAR`
- Eval: `HELIX_JUDGE_URL`, `HELIX_JUDGE_TIMEOUT_S`, `HELIX_EVAL_MAX_TASKS`, `HELIX_EVAL_CATEGORIES`, `AGENT_BIN`, `KOBOLDCPP_ARGS`

**Build:**
- `setup.py` - full first-run setup: hardware detection (`scripts/system_check.py`), Rust install, llama.cpp clone+build with backend fallback chain `cuda → vulkan → cpu` (`setup.py:454`), KoboldCPP download, model download from HuggingFace, token-speed gate (≥10 tok/s default, `setup.py:818`), optional agentic benchmark preflight.
- `web-ui/tsconfig*.json`, `web-ui/vite.config.ts`, `web-ui/eslint.config.js`, `web-ui/tailwind.config.js`, `web-ui/postcss.config.js`

## Platform Requirements

**Development:**
- Python 3.10+, Rust toolchain (rustup), Node.js + npm (web mode only)
- Windows: Visual Studio Build Tools (C++ workload, `vcvars64.bat`), winget or PowerShell for auto-install
- Linux: `--break-system-packages` pip flag used for system Python (`setup.py:105`)
- CMake; optional CUDA Toolkit, Vulkan SDK, OpenVINO; optional Docker daemon for sandboxed execution
- OS detection uses `nvidia-smi` (`scripts/config.py:47`), `wmic` (`scripts/system_check.py:131`), `/proc/cpuinfo` (`scripts/system_check.py:92`)

**Production:**
- Local-only desktop app — no deployment target. Requires a GGUF model in `models/` (gitignored) and either a built `llama-server` (`llama.cpp/build/bin/`) or the KoboldCPP fallback binary.
- Runtime state: `logs/` (logs + `audit.db`), `.helix/` (`helix_context.db` SQLite, gitignored).

---

*Stack analysis: 2026-08-19*
