//! Offline end-to-end integration tests for the 6-tool Git suite.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use helix_core::agent_core::tool_runtime::{ToolRequest, ToolRuntime};
use helix_core::audit::AuditStore;
use helix_core::security::policy::{PermissionTier, PolicyContext, TrustLevel};
use helix_core::tools::{ConfirmationPolicy, create_default_registry};
use helix_core::types::{PermissionRequest, PermissionRequester, PermissionResponse};
use serde_json::{Value, json};
use tempfile::tempdir;

struct ApproveAll;

#[async_trait::async_trait]
impl PermissionRequester for ApproveAll {
    async fn request_permission(&self, _request: PermissionRequest) -> PermissionResponse {
        PermissionResponse::Allow
    }
}

fn init_temp_repo(root: &Path) -> anyhow::Result<()> {
    let run = |args: &[&str]| -> anyhow::Result<()> {
        let out = Command::new("git")
            .current_dir(root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(args)
            .output()?;
        anyhow::ensure!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(())
    };

    run(&["init", "-b", "main"])?;
    run(&["config", "user.name", "Helix Test"])?;
    run(&["config", "user.email", "helix-test@example.org"])?;
    fs::write(root.join("README.md"), "# Helix Repo\ninitial line\n")?;
    fs::write(root.join("lib.rs"), "pub fn alpha() -> i32 { 1 }\n")?;
    run(&["add", "."])?;
    run(&["commit", "-m", "chore: initial commit"])?;
    Ok(())
}

async fn call_tool(
    runtime: &ToolRuntime,
    registry: &Arc<helix_core::tools::ToolRegistry>,
    policy: &PolicyContext,
    audit: &Arc<AuditStore>,
    name: &str,
    args: Value,
) -> (bool, Value) {
    let req = ToolRequest {
        call_id: format!("call-{name}"),
        name: name.to_string(),
        arguments: args,
        confidence: 1.0,
    };
    let (_, res, _) = runtime
        .execute(
            req,
            vec![],
            ConfirmationPolicy::Bypassed,
            policy.clone(),
            Some(Arc::clone(audit)),
            "test".to_string(),
            Arc::clone(registry),
            None,
        )
        .await;
    let parsed = serde_json::from_str(&res.output).unwrap_or_else(|_| json!({ "raw": res.output }));
    (res.success, parsed)
}

#[tokio::test]
async fn end_to_end_six_git_tools_conflicts_policy_and_audit() -> anyhow::Result<()> {
    let dir = tempdir()?;
    init_temp_repo(dir.path())?;

    let audit_path = dir.path().join("audit.db");
    let audit = Arc::new(AuditStore::new(&audit_path).unwrap());
    let registry = Arc::new(create_default_registry());
    let approving_rt = ToolRuntime::new(Some(Arc::new(ApproveAll)), None);
    let no_approval_rt = ToolRuntime::new(None, None);

    let policy = PolicyContext {
        permission_tier: PermissionTier::WorkspaceWrite,
        trust_level: TrustLevel::Auto,
        workspace_root: dir.path().to_path_buf(),
        ..Default::default()
    };

    // 1. Create a feature branch via git_branch_flow
    let (ok, res) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_branch_flow",
        json!({ "action": "create_branch", "target": "feat/demo" }),
    )
    .await;
    assert!(ok, "create_branch failed: {res}");
    assert_eq!(res["state"]["branch"], "feat/demo");

    // 2. Edit a file with many lines to test git_diff truncation & stat header
    let big_content: String = (0..60)
        .map(|i| format!("pub fn fn_{i}() -> usize {{ {i} }}\n"))
        .collect();
    fs::write(dir.path().join("lib.rs"), &big_content).unwrap();

    let (ok, diff_res) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_diff",
        json!({ "scope": "unstaged", "max_lines": 15 }),
    )
    .await;
    assert!(ok, "git_diff failed: {diff_res}");
    assert_eq!(diff_res["truncated"], true);
    assert_eq!(diff_res["hint"], "Re-call git_diff with path=<file>");
    assert!(diff_res["total_added"].as_u64().unwrap_or(0) >= 60);

    // 3. Reject empty commit message, then stage & commit via git_commit_flow
    let (ok, empty_err) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_commit_flow",
        json!({ "action": "commit", "message": "   " }),
    )
    .await;
    assert!(!ok);
    assert_eq!(empty_err["is_error"], true);

    let (ok, _) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_commit_flow",
        json!({ "action": "stage", "paths": ["lib.rs"] }),
    )
    .await;
    assert!(ok);

    let (ok, staged_diff) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_diff",
        json!({ "scope": "staged", "stat_only": true }),
    )
    .await;
    assert!(ok);
    assert_eq!(staged_diff["files"][0]["path"], "lib.rs");

    let (ok, _) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_commit_flow",
        json!({ "action": "commit", "message": "feat(demo): add generated helpers" }),
    )
    .await;
    assert!(ok);

    // 4. Pickaxe search finds the new commit
    let (ok, search_res) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_search",
        json!({ "mode": "pickaxe_string", "query": "fn_42" }),
    )
    .await;
    assert!(ok, "git_search failed: {search_res}");
    assert_eq!(search_res["count"], 1);

    // 5. Trigger a real merge conflict, inspect conflict markers, and abort cleanly
    let (ok, _) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_branch_flow",
        json!({ "action": "switch", "target": "main" }),
    )
    .await;
    assert!(ok);

    fs::write(dir.path().join("lib.rs"), "pub fn alpha() -> i32 { 999 }\n").unwrap();
    let (ok, _) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_commit_flow",
        json!({ "action": "commit", "paths": ["lib.rs"], "message": "fix(main): conflicting change" }),
    )
    .await;
    assert!(ok);

    let (ok, merge_res) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_branch_flow",
        json!({ "action": "merge", "target": "feat/demo" }),
    )
    .await;
    assert!(
        ok,
        "merge conflict should return structured output: {merge_res}"
    );
    assert_eq!(merge_res["has_conflicts"], true);
    assert_eq!(merge_res["conflicts"][0]["path"], "lib.rs");

    let (ok, abort_res) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_branch_flow",
        json!({ "action": "abort_op" }),
    )
    .await;
    assert!(ok, "abort_op failed: {abort_res}");
    assert_eq!(abort_res["state"]["active_state"], "clean");

    // 6. Inspect reflog
    let (ok, reflog_res) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_inspect",
        json!({ "action": "reflog", "limit": 10 }),
    )
    .await;
    assert!(ok, "reflog failed: {reflog_res}");
    assert!(!reflog_res["lines"].as_array().unwrap().is_empty());

    // 7. Policy denials: reset_hard without approval & force-push to main
    let (ok, reset_denied) = call_tool(
        &no_approval_rt,
        &registry,
        &policy,
        &audit,
        "git_remote_and_reset",
        json!({ "action": "reset_hard", "target": "HEAD~1" }),
    )
    .await;
    assert!(!ok, "reset_hard must fail without approval: {reset_denied}");

    let (ok, force_denied) = call_tool(
        &approving_rt,
        &registry,
        &policy,
        &audit,
        "git_remote_and_reset",
        json!({ "action": "push", "remote": "origin", "branch": "main", "force_with_lease": true }),
    )
    .await;
    assert!(
        !ok,
        "force-push to main must be denied by policy: {force_denied}"
    );
    assert!(
        force_denied["raw"]
            .as_str()
            .unwrap_or("")
            .contains("PROTECTED_BRANCH_FORCE_PUSH")
    );

    // 8. Verify tamper-evident audit chain
    assert!(audit.verify_chain()?);
    let events = audit.query_events(None, None, None, Some("git_commit_flow"), None, None)?;
    assert!(!events.is_empty());
    Ok(())
}
