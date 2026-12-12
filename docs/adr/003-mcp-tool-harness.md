# ADR-003: MCP Tool Harness via `rmcp` + `gix`

- **Status:** Accepted
- **Date:** 2026-12-11
- **Phase:** 1 groundwork, Phase 2 delivery (`v2.1.0`)

## Context

Open-weight models emit several different tool-call formats (OpenAI JSON,
Hermes/Qwen XML, Llama JSON). The existing in-process `ToolRegistry` works but
does not interoperate with the growing MCP ecosystem
(`server-filesystem`, `server-git`, `server-github`), and a bespoke Git wrapper
would pull in C `libgit2` through `git2`.

## Decision

Standardize tool execution on the official MCP Rust SDK (`rmcp`, client +
child-process transport) and parse Git data with pure-Rust `gix`
(gitoxide):

- `helix-core/src/tools/mcp_bridge.rs` connects to MCP servers over stdio and
  exposes their tools through the existing `ToolRegistry` contract.
- `agent_core/git_reviewer.rs` (Phase 2) extracts diff hunks with `gix`,
  enriches them with AST context from `ast-grep-core`, and returns structured
  line-level review comments.
- **Every mutating call remains gated** by `security/policy.rs`, TUI approval
  (`tui/approval.rs`), a pre-execution snapshot
  (`agent_core/repair/snapshots.rs`), and an immutable `audit.rs` entry —
  MCP does not bypass the approval gate.

## Consequences

- One tool contract spans built-in tools and third-party MCP servers.
- No C `libgit2` build cost; `gix` keeps the build pure Rust and fast.
- The MCP servers are external binaries; `helix doctor` reports their presence
  and the tool bridge degrades gracefully when one is missing.
