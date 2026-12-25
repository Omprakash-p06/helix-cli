# ADR-001: Magnitude as the Primary Local Inference Runtime

- **Status:** Accepted
- **Date:** 2026-12-11
- **Phase:** 1 (`v2.0.0`)

## Context

`helix-cli` needs a local, privacy-preserving inference backend that runs on
laptop hardware with a hard disk budget. Candidate runtimes were Ollama,
a hand-managed `llama.cpp` server, and **Magnitude**
(`magnitudedev/magnitude`, Apache-2.0), exposed as `magnitude serve` on
`127.0.0.1:10100` with an OpenAI/Anthropic-compatible API.

## Decision

Adopt **Magnitude** as the primary runtime, managed by
`crates/helix-core/src/runtime/magnitude.rs`:

- Lifecycle: detect via `GET /v1/models`, spawn `magnitude serve --model <id>`
  when absent, poll readiness with a timeout, and stream completions.
- Capabilities found: on-device kernel tuning, GPU → RAM → NVMe SSD MoE
  streaming, `DFlash2` speculative decoding, prefix caching.
- **`llama-server` remains an automatic fallback** (`runtime/llamacpp.rs`) for
  model families Magnitude does not yet support with tuned kernels, or when a
  probe shows degraded tool-calling.
- Every runtime-mediated turn is gated by a startup probe
  (`runtime/probe.rs`) that measures real `tok/s` and verifies one synthetic
  tool call returns valid JSON.

## Optional Oktin backend

Set `HELIX_OKTIN_MODEL` to a locally installed Oktin model to opt into
managed startup. Helix resolves `oktin` and `oktin-edge` through
`HELIX_OKTIN_BIN` and `HELIX_OKTIN_EDGE_BIN`, the Helix bin directory,
then PATH. The daemon and HTTP gateway share a private socket. The gateway
binds to `127.0.0.1:10101` by default. `HELIX_OKTIN_ADDR` must be a
loopback socket address. Managed children stop with the owning session.
External gateways are discovered through their identifying health response.
Gateway health alone does not guarantee a model is loaded.

Managed Oktin uses strict ZDR and disables automatic pulls. Stable prompt
prefixes benefit runtimes that permit caching. They do not override an
engine's retention policy.

## Consequences

- Zero API keys are required for local operation (NFR-2).
- The runtime must be treated as an external managed binary (`>= 0.3.25`);
  `helix doctor` reports reachability and probe results with distinct exit
  codes.
- SSD-offloaded MoE models draw significantly more power on battery, so the
  ranker applies a `0.6x` score penalty when `on_battery` is true (see
  ADR-001's sibling, `model_hub/ranker.rs`).
- The runtimes share the
  OpenAI-compatible `/v1/chat/completions` surface so the client stays shared.
