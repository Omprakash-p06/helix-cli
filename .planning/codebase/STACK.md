# Technology Stack

**Analysis Date:** 2026-09-05

## Languages

**Primary:**
- **Python 3.10+** — Main orchestration, setup, server launcher, model installation, system detection
- **Rust (2024 Edition)** — Agent orchestrator, TUI, tool runtime, server, security, context engine

**Secondary:**
- **TypeScript (React)** — Web UI interface (optional browser-based frontend)
- **C/C++** — llama.cpp inference engine (built from source)

## Runtime

**Environment:**
- Python 3.10+ (required by setup.py and scripts)
- Rust toolchain (rustup/cargo) — required for building and running agent-rs
- Node.js 18+ (required for web-ui dev server)

**Package Manager:**
- `pip` — Python dependencies (requests, tqdm, openai, huggingface_hub, cmake, openvino)
- `cargo` — Rust dependencies (managed via Cargo.toml/Cargo.lock)
- `npm` — Web UI dependencies (managed via package.json)
- Lockfile: `agent-rs/Cargo.lock` present, `web-ui/package-lock.json` present

## Frameworks

**Core (Python):**
- `requests` — HTTP client for model downloads, server health checks, benchmark calls
- `tqdm` — Progress bars for model downloads
- `openai` — OpenAI-compatible API client for LLM server communication
- `huggingface_hub` — HuggingFace model discovery and download
- `cmake` (Python package) — Build system for llama.cpp

**Core (Rust — agent-rs):**
- `axum` 0.7 — HTTP web server for the agent API and web interface backend
- `tokio` 1.43 — Async runtime with full feature set
- `reqwest` 0.12.9 — Async HTTP client (json + stream features)
- `rustyline` 15 — Terminal readline for TUI input
- `ratatui` 0.26 — Terminal UI rendering framework
- `crossterm` 0.27 — Cross-platform terminal manipulation
- `tui-input` 0.8 — TUI input handling
- `serde` / `serde_json` — Serialization/deserialization
- `schemars` — JSON schema generation for tool definitions

**Core (Rust — AI/ML/System):**
- `async-openai` 0.33.1 — Async OpenAI-compatible client
- `tiktoken-rs` 0.9.1 — Token counting for context management
- `sysinfo` 0.38.4 — System info detection (CPU, memory, GPU)
- `bollard` 0.20.2 — Docker client (sandboxing support)
- `petgraph` 0.6 — Graph data structure for routing/classification
- `tree-sitter` / `tree-sitter-rust` — Code parsing and syntax analysis
- `tokio-stream` / `futures-util` — Stream processing for SSE events

**Core (Rust — TUI/UX):**
- `tachyonfx` 0.11.1 — Terminal animation effects
- `throbber-widgets-tui` 0.4.0 — Loading spinner widgets
- `evtx` 0.8.1 — Windows Event Log parsing
- `inquire` 0.9 — Interactive prompts

**Core (Rust — Security/Path):**
- `path-security` 0.2.0 — Path traversal protection
- `shell-sanitize` 0.1.0 — Shell command sanitization
- `soft-canonicalize` 0.5.6 — Safe path canonicalization
- `governor` 0.6 — Rate limiting
- `windows-service` 0.8.0 / `service-manager` 0.11 — Windows service support

**Web UI (React/TypeScript):**
- `react` ^19.2.4 — UI framework
- `react-dom` ^19.2.4 — DOM rendering
- `react-markdown` ^10.1.0 — Markdown rendering
- `rehype-raw` ^7.0.0 — Raw HTML in markdown
- `lucide-react` ^0.577.0 — Icon library
- `vite` ^8.0.1 — Build tool and dev server
- `tailwindcss` ^3.4.19 — CSS styling
- `typescript` ~5.9.3 — TypeScript compiler
- `@vitejs/plugin-react` ^6.0.1 — Vite React plugin
- `eslint` ^9.39.4 — Linting

**Build/Dev:**
- `cmake` — Build system for llama.cpp (C++ compilation)
- `ninja` (via cmake) — Build backend
- `git` — Repository management and llama.cpp cloning
- GitHub Actions — CI pipeline (`.github/workflows/ci.yml`)

## Key Dependencies

**Critical (LLM Inference):**
- `llama.cpp` (gerganov/llama.cpp) — Core LLM inference engine, built with CUDA/Vulkan/OpenVINO/CPU backends
- `KoboldCPP` (LostRuins/koboldcpp) — Fallback inference binary (downloaded via setup.py)
- GGUF model format — All models are quantized GGUF files (Q4_K_M, Q5_K_M, Q8_0, IQ4_NL)

**Critical (Python):**
- `requests` — All HTTP communication (model downloads, server health, benchmarks)
- `openai` — OpenAI-compatible chat/completions API client
- `huggingface_hub` — Model registry interaction

**Critical (Rust):**
- `axum` + `tokio` — Web server and async runtime
- `reqwest` — HTTP client for LLM server communication
- `rusqlite` 0.39 — Audit database storage (bundled SQLite)
- `async-openai` — Async OpenAI protocol client

**Infrastructure:**
- `bollard` — Docker client for sandboxing (SEC-01)
- `tiktoken-rs` — Token counting

## Configuration

**Environment:**
- `scripts/config.py` — Central Python configuration (server host/port, model paths, GPU layers, context size, batch sizes)
- `agent-rs/src/config.rs` — Rust AppConfig struct (deserialized from TOML/JSON)
- `scripts/onboarding_profile.py` — User profile persistence at `~/.helix/onboarding_profile.json`
- Environment variable overrides: `HELIX_MODEL_NAME`, `HELIX_MODEL_PATH`, `HELIX_SERVER_PORT`, `HELIX_BACKEND_HINT`, `HELIX_GPU_LAYERS`, `HELIX_CONTEXT_SIZE`, `HELIX_CPU_THREADS`, `HELIX_EXEC_MODE`, `HELIX_UI_MODE`, `HELIX_JUDGE_URL`, `HELIX_EVAL_MAX_TASKS`, `HELIX_RUN_AGENTIC_PREFLIGHT`, `HELIX_LOW_END_MODE`, `HELIX_GPU_VRAM_GB`

**Build:**
- `agent-rs/Cargo.toml` — Rust package manifest (edition 2024, all dependencies pinned)
- `web-ui/package.json` — Node.js package manifest
- `setup.py` — Unified installer (detects hardware, builds llama.cpp, installs Rust toolchain, generates config)
- `llama.cpp/CMakeLists.txt` — CMake build configuration (built with backend flags: GGML_CUDA, GGML_VULKAN, GGML_OPENVINO)

**Key Config Values:**
- `SERVER_HOST = "127.0.0.1"` (localhost only)
- `SERVER_PORT = 8080` (configurable via `HELIX_SERVER_PORT`)
- `BASE_URL = f"http://{SERVER_HOST}:{SERVER_PORT}/v1"` (OpenAI-compatible API)
- Models stored in `models/` directory as `.gguf` files
- Logs stored in `logs/` directory
- Audit database at `logs/audit.db`

## Platform Requirements

**Development:**
- Python 3.10+ with pip
- Rust toolchain (rustup)
- CMake 3.x+
- Git
- Node.js 18+ (for web-ui development)
- C++ build tools (MSVC on Windows, GCC/Clang on Linux)
- NVIDIA CUDA toolkit (optional, for CUDA backend)
- Vulkan SDK (optional, for Vulkan/iGPU backend)
- OpenVINO (optional, for Intel backend)

**Production:**
- Deploy target: local machine (Linux, Windows, or macOS)
- Architecture: x86_64 (AMD64), ARM64 supported via llama.cpp
- GPU: NVIDIA CUDA GPU (recommended), AMD Vulkan iGPU, Intel OpenVINO, or CPU-only
- Minimum RAM: 8 GB (Tier 2), 16 GB recommended (Tier 3+)
- Models: GGUF quantized models in `models/` directory

**Backend Support Matrix:**
| Backend | GPU | Platform | Build Flag |
|---------|-----|----------|------------|
| CUDA | NVIDIA dGPU | Linux/Windows | `GGML_CUDA=ON` |
| Vulkan | AMD iGPU | Linux/Windows | `GGML_VULKAN=ON` |
| OpenVINO | Intel iGPU | Linux/Windows | `GGML_OPENVINO=ON` |
| CPU | None | All | Default |

---

*Stack analysis: 2026-09-05*
