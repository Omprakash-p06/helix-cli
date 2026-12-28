//! `helix review`: iterative git diff review, optionally posted to a PR.

use std::path::Path;

use anyhow::Result;
use helix_core::agent_core::git_reviewer::{ReviewComment, Severity, review_diff};
use helix_core::agent_core::repair::snapshots::SnapshotManager;
use helix_core::audit::AuditStore;
use helix_core::security::policy::{PermissionTier, PolicyContext, TrustLevel};
use helix_core::tools::mcp_bridge::{GateDecision, McpBridge, McpServer, McpToolGate};
use serde_json::json;

use crate::cli::ReviewArgs;
use crate::tui::approval::TerminalPermissionRequester;

/// Exit code used when the diff contains blocking findings.
pub const EXIT_FINDINGS: i32 = 1;

/// Review the configured ref range and return the process exit code.
pub async fn run(args: ReviewArgs) -> Result<i32> {
    let workspace = helix_core::tools::get_allowed_dir();
    let comments = review_diff(&workspace, &args.base, &args.head)?;

    if let Some(pull_request) = args.post_pr {
        post_review(pull_request, &comments, &workspace).await?;
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&comments)?);
    } else if comments.is_empty() {
        println!("No findings between {} and {}.", args.base, args.head);
    } else {
        for comment in &comments {
            println!("{}", comment.render());
        }
        println!("\n{} finding(s).", comments.len());
    }

    let blocking = comments
        .iter()
        .any(|comment| comment.severity == Severity::Error);
    Ok(if blocking { EXIT_FINDINGS } else { 0 })
}

/// Post the findings to a GitHub pull request through the gated MCP bridge.
///
/// Posting is a mutating action, so it requires `GITHUB_TOKEN`, an explicit
/// approval prompt, a pre-execution snapshot, and an audit entry.
async fn post_review(
    pull_request: u64,
    comments: &[ReviewComment],
    workspace: &Path,
) -> Result<()> {
    let token = std::env::var("GITHUB_TOKEN")
        .map_err(|_| anyhow::anyhow!("GITHUB_TOKEN must be set to post a review"))?;
    let repository = std::env::var("GITHUB_REPOSITORY").map_err(|_| {
        anyhow::anyhow!("GITHUB_REPOSITORY (owner/repo) must be set to post a review")
    })?;
    let (owner, repo) = repository.split_once('/').ok_or_else(|| {
        anyhow::anyhow!("GITHUB_REPOSITORY must use the `owner/repo` form, got `{repository}`")
    })?;

    let helix_dir = workspace.join(".helix");
    tokio::fs::create_dir_all(&helix_dir).await?;
    let audit = AuditStore::new(helix_dir.join("audit.db"))?;
    let snapshots = SnapshotManager::new(helix_dir.join("backups"));
    let approver = TerminalPermissionRequester;
    let policy = PolicyContext {
        permission_tier: PermissionTier::WorkspaceWrite,
        trust_level: TrustLevel::from_permission_tier(PermissionTier::WorkspaceWrite),
        exec_mode: "agentic".to_string(),
        workspace_root: workspace.to_path_buf(),
        sandbox_interpreters: true,
    };
    let gate = McpToolGate {
        policy: &policy,
        approver: &approver,
        snapshots: &snapshots,
        audit: &audit,
    };

    let bridge = McpBridge::connect_with_env(
        McpServer::Github,
        workspace,
        &[("GITHUB_PERSONAL_ACCESS_TOKEN", token.as_str())],
    )
    .await?;

    let body = if comments.is_empty() {
        "Helix review: no findings.".to_string()
    } else {
        comments
            .iter()
            .map(ReviewComment::render)
            .collect::<Vec<_>>()
            .join("\n")
    };

    let mut arguments = serde_json::Map::new();
    arguments.insert("owner".to_string(), json!(owner));
    arguments.insert("repo".to_string(), json!(repo));
    arguments.insert("pull_number".to_string(), json!(pull_request));
    arguments.insert("body".to_string(), json!(body));

    let outcome = bridge
        .call_tool("create_pull_request_review", arguments, &gate)
        .await?;

    let result = match outcome.decision {
        GateDecision::Authorized { .. } => "review posted",
        GateDecision::DeniedByPolicy { reason_code, .. } => {
            println!("Review not posted: blocked by policy ({reason_code}).");
            "blocked"
        }
        GateDecision::DeniedByUser => {
            println!("Review not posted: approval declined.");
            "declined"
        }
        GateDecision::SnapshotFailed { detail } => {
            println!("Review not posted: pre-execution snapshot failed ({detail}).");
            "snapshot-failed"
        }
    };
    println!(
        "PR #{pull_request}: {result} ({} finding(s)).",
        comments.len()
    );

    bridge.shutdown().await?;
    Ok(())
}
