# Phase 05 Validation: Model Management & UX Polish

This document maps Phase 05 requirements to specific automated tests and verification criteria.

## Requirement Mapping

| ID | Requirement | Test Symbol(s) | Test Type | Automated Command | Status |
|----|-------------|----------------|-----------|-------------------|--------|
| MOD-02 | Dynamic model discovery from `models/` + catalog refresh after install | test_discovery, test_discovery_refresh | Unit | `python3 -m pytest tests/test_model_install.py -x` | green |
| MOD-02 | Startup model picker without breaking keyboard selection state | tui::state | Unit | `cargo test -p agent-rs tui::state -- --nocapture` | green |
| MOD-03 | HF GGUF download with staging and SHA256 verification | test_download, test_integrity | Unit / Integration | `python3 -m pytest tests/test_model_install.py -x` | green |
| MOD-02 | Runtime model handoff into the server launch path | test_start_server_runtime_profile | Integration | `python3 -m pytest tests/test_start_server_runtime_profile.py -x` | green |
| UX-01 | TUI ghost suggestion aligned with `/gsd` command state | up_scroll_refresh_gsd_autofill | Unit | `cargo test -p agent-rs up_scroll_refresh_gsd_autofill -- --nocapture` | green |

## Nyquist Audit

### Scope
- Phase 05 plans and summaries: 05-01 through 05-04
- Model discovery / download modules: `scripts/model_install.py`, `scripts/download_model.py`, `scripts/config.py`
- TUI autofill and startup picker: `agent-rs/src/tui.rs`
- Validation test suite: `tests/test_model_install.py`, `tests/test_start_server_runtime_profile.py`

### Gap Resolution Summary
- Gap 1 (MOD-02 discovery-refresh): resolved — discovery-refresh case proves a new file appears after reloading `scripts/config.py`.
- Gap 2 (MOD-03 downloader-specific): resolved — downloader/GGUF selection flow covered.
- Gap 3 (MOD-02 picker isolation): resolved — startup picker behavior isolated as a dedicated test target.

### Commands Executed During Audit
- `python3 -m pytest tests/test_model_install.py -x`
- `python3 -m pytest tests/test_start_server_runtime_profile.py -x`
- `cargo test -p agent-rs up_scroll_refresh_gsd_autofill -- --nocapture`
- `cargo test -p agent-rs tui::state -- --nocapture`

## Verification Criteria

### MOD-02: Dynamic Model Discovery
- [x] `models/` directory is scanned on startup and the model catalog reflects all available GGUF files.
- [x] Installing a new model refreshes the catalog without requiring a restart.
- [x] The startup model picker renders without breaking keyboard selection state.

### MOD-03: Hugging Face Downloader
- [x] Models can be downloaded from Hugging Face by repository name and filename.
- [x] SHA-256 checksum is verified before activation.
- [x] Downloads are staged before the model is made active.

### UX-01: GSD Message Autofill
- [x] The TUI suggests the next logical GSD command based on orchestration state.
- [x] Suggestions are constrained to the slash-command registry and last explicit GSD command.

### SEC-05: Blocklist Enforcement
- [x] Hardcoded, non-bypassable blocklist of destructive commands (e.g., `rm -rf /`, `mkfs`, `dd`) remains enforced by ToolRuntime.

## End-to-End Success Scenario
1. User launches Helix; the startup model picker lists discovered GGUF models from `models/`.
2. User downloads a new GGUF from Hugging Face; SHA-256 is verified and the model is staged.
3. Catalog refreshes and the new model appears without restart.
4. During a session the TUI suggests `/gsd plan` / `/gsd execute` based on orchestration state.
5. All destructive blocklisted commands are rejected by ToolRuntime.
6. Audit log records model activation, download, and command denials.

## Validation Audit Rerun

| Metric | Count |
|--------|-------|
| Gaps found | 3 |
| Resolved | 3 |
| Escalated | 0 |

Notes:
- Discovery-refresh, downloader coverage, and picker isolation gaps from RESEARCH.md Wave 0 are resolved and verified.
- Full suite: `python3 -m pytest tests && cargo test -p agent-rs` (kept green before handing to `/gsd-verify-work`).