//! Single integration-test binary.
//!
//! Each former top-level `tests/*.rs` target is now a module here so Cargo links
//! one test binary instead of 28, which removes the per-target debug-symbol
//! duplication that dominated `target/` disk usage.

mod audit_log_mvp;
mod context_engine_strengthening;
mod context_integration;
mod correctness_fixes_validation;
mod diagnostic_validation;
mod eval_suite_comprehension;
mod eval_suite_deterministic_first;
mod eval_suite_e2e;
mod eval_suite_reporting;
mod eval_suite_research;
mod eval_suite_retention;
mod eval_suite_rollback;
mod eval_suite_security;
mod eval_suite_tool_call;
mod git_reviewer_diff;
mod gsd_removal_validation;
mod magnitude_probe;
mod model_hub_battery;
mod model_hub_disk_guard;
mod os_diagnostics_integration;
mod routing_capability_validation;
mod runtime_profile_watchdog;
mod runtime_profile_watchdog_validation;
mod security_guardrails;
mod spec_reader_parsing;
mod streaming_tui_refinement;
mod test_secure_execution;
mod test_session_persistence;
mod token_counter_validation;
mod tool_execution;
mod tool_runtime_contracts;
mod web_research_adversarial;
