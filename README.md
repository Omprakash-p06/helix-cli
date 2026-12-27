<div align="center">

<img src="assets/media/brand/social.png" alt="Helix CLI" width="100%" />

# Helix CLI · v2.2.0

**Local-first AI coding assistant, model hub, and Rune desktop workstation — written in pure Rust.**

[![Version](https://img.shields.io/badge/version-2.2.0-09090B?style=flat-square)](Cargo.toml)
[![Rust](https://img.shields.io/badge/rust-2024%20edition-09090B?style=flat-square)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-09090B?style=flat-square)](Cargo.toml)

</div>

---

## Overview

Helix runs entirely on your own hardware with zero cloud API keys required. It connects local inference runtimes (`llama-server`, Magnitude, Ollama, or LM Studio) to a sandboxed workspace, Git, and web-research tool loop — available as a terminal REPL, a Ratatui TUI, or a native GPU-rendered **Rune** desktop application.

## How It Works

### 1. Self-Updating Model Hub & 3-Tier Offload (`helix-core::model_hub`)
- **Live Hugging Face GGUF Discovery & Search**: Zero-auth search and trending discovery (`filter=gguf`), filtering out auxiliary files (`mmproj`, `vision`, `clip`, `draft`, `imatrix`, `vocab`, `< 250 MB` artifacts) and surfacing trusted quantizers (`unsloth`, `ggml-org`, `bartowski`, `Qwen`, `google`, `meta-llama`, `mistralai`).
- **Stale-While-Revalidate Catalog**: `redb` catalog (`catalog.redb`) backed by a daily-refreshed seed manifest, conditional `ETag` (`304 Not Modified`) remote manifest sync, and automatic background revalidation (24h TTL).
- **Pure-Rust GGUF v2/v3 Header Probing**: Reads `general.architecture`, MoE `expert_count` / `expert_used_count`, `context_length`, `tokenizer.chat_template`, and tensor prefix hints (`per_layer_token_embd`, `engram`, `exps`) directly from local `.gguf` files (via `seek_relative`) or remote Hugging Face URLs (strict `HTTP 206 Partial Content` Range jumps) before downloading weights.
- **Hardware-Aware Ranking & 3-Tier Offload Planner**: Profiles CPU, RAM, discrete GPU VRAM, storage bandwidth (`NVMe PCIe 4.0+` / `3.0` / `SATA`), and AC/battery power via `HardwareGovernor`. Classifies models into `GPU`, `Hybrid`, `MoE RAM`, `SSD Engram`, or `Too Large` using a `5 GB` free-disk safety buffer and `Q8_0` KV-cache planning, and generates safe `llama-server` offload flags (`-ot`, `-cmoe`, `--moe-cache-fit`, `-lm dio`, `--cache-disk`).
- **Local Server Auto-Discovery**: Probes loopback `/v1/models` endpoints (`Magnitude :10100`, `llama-server :8080`, `Ollama :11434`, `LM Studio :1234`) concurrently.

### 2. Rune Desktop Workstation (`crates/helix-gui`)
- Built on **[Rune](https://github.com/anomalyco/rune)** with a monochrome T3 Code workstation layout (`#09090B` base, `1px` hairlines, virtualized lists, and responsive panes).
- **3-Pane Workspace**:
  - **Left Sidebar**: Active & collapsible `Settled` threads, search/filter, and bottom hardware/runtime telemetry strip.
  - **Center Canvas**: Streaming Markdown with tables, clickable file chips, auto-collapsing `<think>` / `<|channel>thought` reasoning blocks, adaptive thinking-budget & runaway-thought loop protection, inline tool approval cards (`Enter` / `Esc`), and sanitized web citation banners.
  - **Right Inspector**: Virtualized `Changes` (`vs HEAD` `+N -M`) and `Files` browser with horizontal/vertical scrolling and line-wrap toggle.
- **ModelTray (`Ctrl+M`)**: Instant local filtering + `300 ms` debounced live Hugging Face keyword search, `Active / Local Servers` switcher, one-click `Pull` with live `% · MB` progress and `Cancel`, two-step inline `Delete` confirmation for downloaded `.gguf` files, and `OffloadPopover` for live 3-tier VRAM/RAM/SSD tuning.

### 3. Local-First Web Research & Consolidated Git Suite
- **Fit-Markdown Web Pipeline**: Pure-Rust HTML content extraction and DOM pruning (`S_prune`), HTML table normalization, Okapi BM25 chunk ranking, SHA-256 + SimHash deduplication, `robots.txt` (RFC 9309) + SSRF redirect protection, conditional `ETag` caching, and random-nonce `<untrusted_web_source>` prompt-injection fencing.
- **6-Tool Consolidated Git Suite**: `git_inspect`, `git_diff`, `git_search`, `git_commit_flow`, `git_branch_flow`, and `git_remote_and_reset` built on `gix` + argument-array `git` execution (no shell invocation). Every mutating action passes through `security/policy.rs`, captures a pre-execution snapshot, requires explicit HITL approval, and records a tamper-evident entry in `audit.db`.
- **Hardened Local Tool Loop**: Flat tool schemas (`<= 10` active tools), argument type coercion, actionable error hints, and consecutive duplicate-call loop detection tuned for small/mid local models (0.8B–35B).

---

## Quick Start

```bash
# 1. Provision a prebuilt llama-server sidecar (SHA-256 verified, no C++ build required)
cargo run -p helix-cli -- doctor --install-runtime

# 2. Search Hugging Face GGUF models live and pick one to download
cargo run -p helix-cli -- models search "Qwen3.5" --pull

# 3. Launch the terminal agent (or Rune desktop app)
cargo run -p helix-cli
cargo run -p helix-gui
```

> **Note:** `crates/helix-gui` is excluded from workspace `default-members` in [`Cargo.toml`](Cargo.toml), so CLI builds (`cargo build` / `cargo test -p helix-cli`) never pull in desktop GPU dependencies.

---

## Commands (`helix-agent`)

| Command | Description |
|---|---|
| `cargo run -p helix-cli` | Start the agent CLI REPL (or TUI with `HELIX_UI_MODE=tui`) |
| `cargo run -p helix-gui` | Launch the native Rune desktop workstation |
| `cargo run -p helix-cli -- doctor --install-runtime` | Download & verify a prebuilt `llama-server` binary into Helix's `bin/` dir |
| `cargo run -p helix-cli -- doctor --probe-runtime` | Benchmark `tok/s` and verify tool-calling against the active local runtime |
| `cargo run -p helix-cli -- models list` | Rank all catalog & local models for this machine's hardware |
| `cargo run -p helix-cli -- models search <query> [--pull] [--local-only]` | Search Hugging Face GGUF repos live (or local cache with `--local-only`) |
| `cargo run -p helix-cli -- models pull <org>/<repo>[:quant]` | Download any GGUF repo (or specific quant) with 5 GB disk-safety guard |
| `cargo run -p helix-cli -- models plan <model> [--preset auto\|gpu\|ram\|ssd]` | Preview 3-tier VRAM/RAM/SSD split and `llama-server` offload flags |
| `cargo run -p helix-cli -- models sync` | Refresh remote manifest and trending Hugging Face GGUF models |
| `cargo run -p helix-cli -- review [--base HEAD~1] [--head HEAD]` | Run a local Git diff review |

---

## Local Execution & Privacy Controls

- **Zero Data Retention / Offline Mode**: Set `HELIX_OFFLINE=1` or `HELIX_ZDR=strict` to block all outbound HTTP requests (including loopback probes, model pulls, remote manifest sync, and web research) before dispatch while keeping local indexing and retrieval active.
- **Docker Command Sandbox**: Build with `cargo build -p helix-cli --features docker-sandbox` and start Docker to isolate shell tool execution.
- **Gated Hugging Face Repos**: Export `HF_TOKEN` when pulling gated models; Helix strips `Authorization` headers across cross-origin Xet/CDN redirects.

---

## Configuration

Defaults live in [`crates/helix-core/src/config.rs`](crates/helix-core/src/config.rs) and can be overridden via environment variables or `~/.config/helix/config.json`:

| Variable | Default | Description |
|---|---|---|
| `HELIX_UI_MODE` | `terminal` | `terminal` or `tui` |
| `HELIX_DATA_DIR` | OS data dir (`helix/`) | Catalog (`catalog.redb`), `audit.db`, `models/`, `web_cache/`, `bin/` |
| `HELIX_RUNTIME_URL` | auto-discovered | Override inference endpoint (`:10100`, `:8080`, `:11434`, `:1234`) |
| `HELIX_OFFLINE` / `HELIX_ZDR` | unset | Set `1` / `strict` to disable all outbound HTTP requests |
| `HELIX_CATALOG_URL` | repo `model_catalog.json` | Override remote catalog manifest URL |
| `HF_TOKEN` | unset | Optional Hugging Face token for gated repos |
| `HELIX_LLAMA_CTX_SIZE` | `8192` | Context window override for managed `llama-server` |

---

## Project Layout & Media

```text
crates/
  helix-core/          # model_hub, runtime, web_research, tools (git/fs/mcp), security, context, agent_core
  helix-cli/           # helix-agent binary: clap CLI, Ratatui TUI, REPL, doctor/models/review commands
  helix-gui/           # Rune desktop app (excluded from default-members)
assets/media/          # Brand marks, app icons (16–1024 px), ICO/SVG, terminal banners, screenshots
docs/                  # HELIX_V2_MASTER_PLAN.md and Architecture Decision Records (docs/adr/)
```

Brand marks, favicons, app icons, and usage guidelines live in [`assets/media/README.md`](assets/media/README.md) and [`assets/media/brand/README.md`](assets/media/brand/README.md).

## License

MIT
