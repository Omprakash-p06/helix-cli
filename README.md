# Helix CLI

A local-first AI assistant that runs entirely on your machine — no cloud APIs, no data leaving your computer.

## What it is

Helix CLI connects a local LLM (like Llama.cpp or KoboldCPP) with tools that let the AI read and write files, search your codebase, browse the web, and execute commands — all through a terminal or TUI interface.

## Quick start

```bash
cargo run -p helix-cli -- doctor --install-runtime   # provision a prebuilt runtime if needed
cargo run -p helix-cli                               # start the agent CLI
```

You never compile `llama.cpp` yourself. `helix-agent` ships as one small
native binary (see the `cargo-dist` installers in the GitHub Releases) and,
on `doctor --install-runtime`, downloads the official prebuilt
`llama-server` release for your OS/CPU into `~/.local/share/helix/bin`
sidecar directory (`$XDG_DATA_HOME/helix/bin` or `$HELIX_DATA_DIR/bin`),
verifying its SHA-256 checksum before installing it. If Magnitude, Ollama,
LM Studio, or a hand-started `llama-server` is already serving locally, the
agent simply points at that endpoint instead of downloading anything.

## Local execution controls

Set `HELIX_OFFLINE=1` or `HELIX_ZDR=strict` for deterministic tool-only
work. Helix blocks its HTTP requests before dispatch, including loopback
runtime probes, model pulls, and web research. Local indexing and retrieval
still work. These switches do not erase local audit records or constrain
networking by independently launched tools.

For sandboxed terminal commands, build with
`cargo build -p helix-cli --features docker-sandbox` and start Docker.
If policy requires the sandbox and it is unavailable, Helix refuses the
command. The default build omits the Docker client.

## Commands

| Command | Description |
|---------|-------------|
| `cargo run -p helix-cli -- doctor --install-runtime` | Install a prebuilt `llama-server` sidecar if no runtime is available |
| `cargo run -p helix-cli -- doctor --probe-runtime` | Verify the local runtime answers with tool calls |
| `cargo run -p helix-cli -- models list` | Rank catalog models for this machine |
| `cargo run -p helix-cli -- models pull <repo_id>` | Download a GGUF quantization (disk-safety checked) |
| `cargo run -p helix-cli` | Start agent CLI only |
| `cargo run -p helix-gui` | Start the GPUI desktop app (not a default workspace member) |

## Modes

- **Terminal** (default) — classic REPL with readline
- **TUI** — `HELIX_UI_MODE=tui` for rich streaming UI
- **Desktop** (v2.2.0) — `cargo run -p helix-gui` opens the GPUI workspace: a dockable repository sidebar, the streaming chat and tool log with approval cards, and a diff inspector. `crates/helix-gui` stays outside `default-members`, so CLI builds never pull in the GPU stack.

## Configuration

Set via environment variables (the Python `scripts/config.py` layer was
removed in v2.0.0; defaults live in `crates/helix-core/src/config.rs`):

| Variable | Default | Description |
|----------|---------|-------------|
| `HELIX_UI_MODE` | `terminal` | `terminal`, `tui`, or `web` |
| `AGENT_PERSONA` | `os_assistant` | `coder`, `researcher`, or `os_assistant` |
| `GPU_LAYERS` | auto | GPU offload layers |
| `HELIX_CONTEXT_SIZE` | auto | Context window size |
| `HELIX_DATA_DIR` | `~/.local/share/helix` | Catalog, audit DB, models, and sidecar binaries |

## Requirements

- Rust toolchain (`rustup`) to build `helix-agent` / `helix-gui`
- A prebuilt inference runtime: Magnitude, Ollama, LM Studio, an installed
  `llama-server`, or the sidecar installed by `doctor --install-runtime`
- A GGUF model in the helix data directory (`models pull`)

## Project layout

```
crates/
  helix-core/          — model_hub, runtime, context, security, tools, agent_core
  helix-cli/           — helix-agent binary: clap CLI, TUI, chat loop, commands
  helix-gui/           — GPUI desktop app (excluded from default-members)
docs/HELIX_V2_MASTER_PLAN.md — v2 architecture and phase specs
```

Runtime state (catalog, `audit.db`, downloaded models, sidecar binaries)
lives under `~/.local/share/helix/` — never in the working directory,
so running the agent inside a repository does not pollute it.

## License

MIT
