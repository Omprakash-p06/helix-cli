# ADR-004: Isolate GPUI in `crates/helix-gui`

- **Status:** Accepted
- **Date:** 2026-12-11
- **Phase:** 1 (workspace policy), Phase 3 delivery (`v2.2.0`)

## Context

The Phase 3 desktop application uses `gpui` + `gpui-kit`. Those crates pull in
windowing, Wayland/X11, Vulkan, and other graphics dependencies that
dramatically increase compile time and `target/` size. Development happens on a
laptop with a strict disk budget (NFR-1: repo + debug `target/` `< 2.5 GB`),
where a single accidental GUI build can consume gigabytes.

## Decision

Keep `crates/helix-gui` a **workspace member that is excluded from
`default-members`**:

```toml
[workspace]
members = ["crates/helix-core", "crates/helix-cli", "crates/helix-gui"]
default-members = ["crates/helix-core", "crates/helix-cli"]
```

- `cargo build`, `cargo test`, `cargo clippy` at the workspace root never pull
  GPU/windowing crates.
- The GUI is built explicitly with `cargo build -p helix-gui`.
- `helix-gui` depends on the umbrella `gpui-kit` crate so `gpui`, components,
  and icons stay version-locked together; no independent `gpui` pins.
- Any agent editing `crates/helix-gui` must read
  `.agents/skills/gpui-taste/SKILL.md` first (repo rule).

## Consequences

- Daily CLI/core builds stay fast and small; CI for the CLI never needs a
  display server.
- GUI work has an explicit opt-in build path and its own CI job when Phase 3
  lands.
