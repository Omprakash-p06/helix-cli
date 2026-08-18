# Technology Stack

**Analysis Date:** 2026-08-18

## Languages

**Primary:**
- Python 3.10+ (README requirement; local runtimes observed at CPython 3.13 per `scripts/__pycache__/` and `tests/__pycache__/`; CI pins 3.11) — setup/installer (`setup.py`), launcher (`start.py`), model-server bootstrapping (`scripts/start_server.py`), hardware detection (`scripts/system_check.py`), model install (`scripts/model_install.py`), eval harness (`tests/eval.py`)
- Rust, edition 2024 (requires toolchain ≥ 1.85) — agent orchestrator `agent-rs/` (REPL, TUI, web API, tool execution, context engine, audit store). No `rust-toolchain.toml`; uses whatever stable is installed via rustup.

**Secondary:**
- TypeScript ~5.9 + React 19 — `web-ui/` (Vite SPA chat interface)
- C/C++ — `llama.cpp` (inference engine source; NOT a git submodule — the `llama.cpp/` directory is empty in-repo and cloned at setup time by `setup.py` from `https://github.com/ggerganov/llama.cpp.git`)

## Runtime

**Environment:**
- Desktop local-first runtime. No cloud backend. Targets Windows, Linux, macOS (per-OS branches in `setup.py`, `scripts/start_server.py`, `scripts/start_agent.sh`, `scripts/start_server.sh`).
- GPU inference backends: CUDA (`GGML_CUDA`), Vulkan (`GGML_VULKAN`), OpenVINO (`GGML_OPENVINO`), or CPU — resolved via fallback chain in `setup.py` (`backend_fallback_chain`, line 454).

**Package Manager:**
- Python: pip — no `requirements.txt`/`pyproject.toml`; dependencies installed at setup runtime by `setup.py` (`install_python_dependencies`, line 95): `requests`, `tqdm`, `openai`, `huggingface_hub`; optional `cmake` and `openvino` installed on demand.
- Rust: Cargo — `agent-rs/Cargo.toml` + `agent-rs/Cargo.lock` (committed).
- Node: npm — `web-ui/package.json` + `web-ui/package-lock.json` (committed). Vite 8 requires Node ^20.19.0 or >=22.12.0.

## Frameworks

**Core:**
- `llama.cpp` `llama-server` — local OpenAI-compatible inference server (built at `llama.cpp/build/bin/llama-server[.exe]`, launched by `scripts/start_server.py` on `127.0.0.1:8080`)
- KoboldCPP — fallback inference binary downloaded from GitHub releases by `setup.py` (per-OS: `koboldcpp.exe` / `koboldcpp-linux-x64` / `koboldcpp-mac-x64`), launched by `scripts/start_server.py` `run_koboldcpp` (line 189)
- Tokio 1.43 (async runtime, `features = ["full"]`) — `agent-rs`
- Axum 0.7.9 — HTTP API server for web mode (`agent-rs/src/server.rs`)
- Ratatui 0.26.3 + tachyonfx 0.11.1 + crossterm 0.27 + tui-input 0.8 — TUI mode (`agent-rs/src/tui/`)
- Rustyline 15 — classic terminal REPL mode (`agent-rs/src/input.rs`)

**Testing:**
- pytest 9.x + pytest-asyncio + pytest-cov — Python tests in `tests/` (installed by CI; cached pyc files confirm pytest 9.0.3)
- Cargo test — Rust tests in `agent-rs/src/**` (inline `#[cfg(test)]`) and `agent-rs/tests/` integration tests; dev-deps: `tempfile 3.10`, `mockall 0.13`, `mockito 1.4`

**Build/Dev:**
- CMake — builds llama.cpp (`setup.py` `build_llama_cpp`, line 493)
- MSVC Build Tools via `vcvars64.bat` — required on Windows for cargo build of native deps (`setup.py` `ensure_windows_cpp_build_tools`, line 190)
- Vite 8 + TypeScript 5.9 + ESLint 9 + TailwindCSS 3.4 — web-ui toolchain (`web-ui/package.json`)

## Key Dependencies

**Critical (Rust, `agent-rs/Cargo.toml`):**
- `async-openai 0.33.1` — typed OpenAI-compatible chat client for talking to the local LLM
- `reqwest 0.12.28` — HTTP client (features `json`, `stream`) for LLM calls, web research fetches, capability probing
- `serde`/`serde_json` — config bridge (Python → JSON → Rust), tool schemas
- `schemars 1.2.1` — JSON-schema generation for tool payloads (`tools.rs`)
- `gbnf 0.2.6` — compiles tool JSON schemas to GBNF grammar for KoboldCPP (`tools.rs` `generate_tool_grammar`)
- `tiktoken-rs 0.9.1` — cl100k token counting (`src/tokens.rs`, `src/context/budget.rs`)
- `rusqlite 0.39.0` (feature `bundled`) — SQLite for audit log, context/symbol index, memory, web-research evidence
- `tree-sitter 0.24.7` + `tree-sitter-rust 0.23` — Rust symbol indexer (`src/context/indexer.rs`)
- `bollard 0.20.2` — Docker sandbox for sandboxed command execution (`src/security/sandbox.rs`)
- `governor 0.6.3` + `nonzero_ext` — rate limiting of web fetches (2 req/s, `src/agent_core/web_research/worker.rs`)
- `scraper 0.21.0` + `htmd 0.1.6` — HTML→Markdown sanitization for web research (`src/agent_core/web_research/sanitize.rs`)
- `evtx 0.8.5` — Windows Event Log parsing (`get_system_logs` tool)
- `windows-service 0.8.0` + `service-manager 0.11` — Windows service status/repair tools
- `sysinfo 0.38.4` — CPU/memory/process stats
- `petgraph 0.6` — dependency graph (context engine / repo skeleton)
- `tachyonfx 0.11.1` — terminal effects in TUI

**Critical (Web, `web-ui/package.json`):**
- `react 19.2.4` / `react-dom 19.2.4` — UI framework
- `react-markdown 10.1.0` + `rehype-raw 7.0.0` — render assistant markdown output
- `lucide-react 0.577.0` — icons
- `tailwindcss 3.4.19` + `postcss 8.5.8` + `autoprefixer` — styling
- `vite 8.0.1` + `@vitejs/plugin-react 6.0.1` — dev server/bundler

**Critical (Python, installed at setup):**
- `requests` — model downloads, HF API queries, server readiness checks
- `huggingface_hub` — `hf_hub_download` for GGUF model pulls (`scripts/model_install.py` line 107)
- `tqdm` — download progress bars
- `openai` — installed by `setup.py` but NOT imported anywhere in `scripts/` (checked via grep) — vestigial/planned
- `cmake` — pip fallback when system cmake missing (`setup.py` `ensure_cmake_available`)
- `openvino` — pip-installed for Intel backend setups (`setup.py` line 1271)

## Configuration

**Environment:**
- Primary config source: `scripts/config.py` — generated/tuned by `setup.py` (`generate_config`, line 1025). Holds `MODEL_NAME`, `MODEL_PATH`, `SERVER_HOST`/`SERVER_PORT` (default `127.0.0.1:8080`), `BASE_URL`, `GPU_LAYERS`, `BACKEND_HINT`, `CONTEXT_SIZE`, `CPU_THREADS`, `BATCH_SIZE`, `UBATCH_SIZE`, `KOBOLD_BIN`, `KOBOLDCPP_ARGS`, prompts, `AUDIT_DB_PATH`, `DANGEROUS_COMMANDS`, `TOOL_PERMISSION_TIER`, model catalog (`MODEL_CATALOG`) with VRAM-tiered variants.
- The Rust agent reads config by executing Python and parsing JSON (`agent-rs/src/config.rs` `load_from_python`, line 43) — Python remains the single source of truth.
- Env vars override runtime values (full `HELIX_*` family): `HELIX_UI_MODE` (terminal/tui/web), `HELIX_MODEL_NAME`, `HELIX_MODEL_PATH`, `HELIX_SERVER_PORT`, `HELIX_GPU_LAYERS`, `HELIX_CONTEXT_SIZE`, `HELIX_BATCH_SIZE`, `HELIX_UBATCH_SIZE`, `HELIX_CPU_THREADS`, `HELIX_BACKEND_HINT`, `HELIX_FALLBACK_*`, `HELIX_EXEC_MODE`, `HELIX_RUNTIME_PROFILE`, `HELIX_CHAT_MAX_TOKENS`, `HELIX_HTTP_RETRY_DELAY_MS`, `HELIX_RECOVERY_RETRY_ATTEMPTS`, `HELIX_SERVER_STARTUP_TIMEOUT_S`, `HELIX_MIN_TOK_S`, `HELIX_MIN_CONTEXT_SIZE`, `HELIX_LOW_END_MODE`, `HELIX_RUN_AGENTIC_PREFLIGHT`, `HELIX_EVAL_MAX_TASKS`, `HELIX_EVAL_CATEGORIES`, `HELIX_JUDGE_URL`, `HELIX_JUDGE_TIMEOUT_S`, `HELIX_PROFILE_PATH`, `HELIX_SESSION_DIR`, `HELIX_FORCE_TOOL_GRAMMAR`, `HELIX_PORT`, `HELIX_GPU_VRAM_GB`; plus `AGENT_PERSONA` (coder/researcher/os_assistant), `GPU_LAYERS`, `KOBOLDCPP_ARGS`, `AGENT_BIN`.
- User onboarding profile persisted to `~/.helix/onboarding_profile.json` (`scripts/onboarding_profile.py` line 18).
- No `.env` files present (checked — none found). No secrets in repo.

**Build:**
- `agent-rs/Cargo.toml` / `Cargo.lock` — Rust build
- `setup.py` — orchestrates full build: pip deps → rustup → MSVC tools → cmake → llama.cpp clone+cmake build → KoboldCPP binary download → config generation → token-speed benchmark gate (≥10 tok/s default) → agentic preflight
- `web-ui/`: `vite.config.ts`, `tsconfig.json`/`tsconfig.app.json`/`tsconfig.node.json`, `eslint.config.js`, `tailwind.config.js`, `postcss.config.js`

## Platform Requirements

**Development:**
- Python 3.10+ (CI uses 3.11)
- Rust toolchain ≥1.85 (edition 2024); rustup auto-installed by `setup.py` on Linux/macOS, winget/powershell on Windows
- Node.js ^20.19.0 or >=22.12.0 (Vite 8 requirement) + npm
- CMake (auto-installed via pip if missing)
- Windows: Visual Studio Build Tools with C++ workload (auto-installed via winget if missing) — required for cargo build of native crates
- git (used by setup.py to clone llama.cpp; by `server.rs` for branch detection)

**Production:**
- Any supported desktop OS (Windows/Linux/macOS); deployment is "run locally"
- GPU (optional): NVIDIA CUDA, AMD/Intel Vulkan, Intel OpenVINO — else CPU-only with `--no-mmap`
- Disk: GGUF model files in `models/` (10–25 GB typical per model)
- CI: GitHub Actions `ubuntu-latest` (`.github/workflows/ci.yml`) — `pytest tests/` + `cargo test --manifest-path agent-rs/Cargo.toml`

---

*Stack analysis: 2026-08-18*