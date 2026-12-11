# ADR-002: Remove the Legacy Python Layer and Web UI

- **Status:** Accepted
- **Date:** 2026-12-11
- **Phase:** 1 / Wave 5.2 (`v2.0.0`)

## Context

The original stack was a "Py + Rust hybrid": `scripts/` orchestrated model
download and `llama-server` startup, root `tests/` exercised it with pytest,
`helix-core::config` shelled out to `python -c` to read `scripts/config.py`,
and an `axum`-based `server.rs` plus `commands/web.rs` served a deprecated
React UI that has already been deleted.

This duplicated every runtime decision in two languages, required `venv` plus
`node_modules` (hundreds of MB) on a disk-constrained laptop, and made every
CLI path depend on a working `python` interpreter.

## Decision

Delete the Python and legacy web layers entirely:

- Remove `scripts/`, root `tests/`, `setup.py`/`start.py` (already absent), and
  the `test-python` CI job.
- Replace `AppConfig::load_from_python()` with a pure-Rust configuration
  loader: file/env/`model_hub` profiles, no interpreter bridge.
- Delete `crates/helix-cli/src/server.rs`, `commands/web.rs`, and the `axum` /
  `tower-http` dependencies.
- Model download and startup move to the Rust model hub and runtime modules.

## Consequences

- `helix` ships as a single native binary distributed via GitHub Releases,
  Cargo, and Homebrew; there is no second runtime to install or debug.
- Runtime behavior has exactly one implementation, so the CLI, TUI, and future
  GPUI app share `helix-core` directly.
- Users who relied on `scripts/config.py` must use environment variables or
  `~/.config/helix/config.toml`; the migration is documented in the release
  notes.
