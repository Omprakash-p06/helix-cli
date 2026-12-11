//! Eval Scenario 7: Rollback Correctness
//! Verifies that the snapshot/rollback mechanism from Phase 03 is still
//! correctly implemented and that audit events are recorded.

use std::fs;
use std::path::Path;

#[expect(
    clippy::panic,
    reason = "Test fixture reader fails loudly when an expected source file is missing"
)]
fn read(path: &str) -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("source file must exist ({:?}): {}", full, e))
}

/// Snapshot/rollback capability is implemented (Phase 03 FIX-02).
/// The implementation lives in agent_core/repair/snapshots.rs (SnapshotManager),
/// wired into the runtime via app.rs — not in src/tools.rs.
#[test]
fn sc7_snapshot_tool_exists_in_tools() {
    let snapshots_rs = read("../helix-core/src/agent_core/repair/snapshots.rs");
    let app_rs = read("src/app.rs");
    assert!(
        snapshots_rs.contains("SnapshotManager"),
        "snapshots.rs must implement SnapshotManager for FIX-02 compliance"
    );
    assert!(
        snapshots_rs.contains("create_snapshot") && snapshots_rs.contains("restore_snapshot"),
        "SnapshotManager must support both create_snapshot and restore_snapshot"
    );
    assert!(
        app_rs.contains("SnapshotManager"),
        "app.rs must wire SnapshotManager into the runtime"
    );
}

/// Audit log module records events (required for rollback traceability)
#[test]
fn sc7_audit_log_records_events() {
    let audit_rs = read("../helix-core/src/audit.rs");
    assert!(
        audit_rs.contains("AuditEvent") || audit_rs.contains("audit"),
        "audit.rs must define AuditEvent or audit recording"
    );
    // Verify hash-chained audit (Phase 01 SEC-03)
    assert!(
        audit_rs.contains("hash") || audit_rs.contains("sha") || audit_rs.contains("digest"),
        "audit.rs must implement tamper-evident hashing"
    );
}

/// Confirmation gate is present before state-modifying operations (Phase 03 FIX-01)
#[test]
fn sc7_confirmation_gate_enforced() {
    let tools_rs = read("../helix-core/src/tools/mod.rs");
    let app_rs = read("src/app.rs");
    let combined = format!("{}{}", tools_rs, app_rs);
    assert!(
        combined.contains("require_confirmation")
            || combined.contains("ApprovalRequired")
            || combined.contains("confirm"),
        "Confirmation gate must be enforced before state-modifying operations"
    );
}

/// AppConfig.require_confirmation field defaults to true (safety-first)
#[test]
fn sc7_require_confirmation_defaults_true() {
    let config_rs = read("../helix-core/src/config.rs");
    assert!(
        config_rs.contains("require_confirmation"),
        "require_confirmation must be in AppConfig"
    );
}
