//! Bridge tool execution for Web Fit-Markdown tools and the 6-tool Git suite.

use super::research::{ResearchBanner, Source};
use super::{Request, RuntimeUiEvent, Sender, approval};
use helix_core::{
    agent_core::{
        repair::snapshots::SnapshotManager,
        tool_runtime::{ToolRequest, ToolRuntime},
    },
    audit::AuditStore,
    model_hub::catalog::data_dir,
    security::policy::{PermissionTier, PolicyContext, TrustLevel},
    tools::{ConfirmationPolicy, ToolRegistry, git::inspect_repo_state},
    types::{PermissionRequester, PermissionResponse},
};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub(super) const ACTIVE_GUI_TOOLS: &[&str] = &[
    "read_file",
    "write_file",
    "run_terminal_command",
    "git_inspect",
    "git_diff",
    "git_search",
    "git_commit_flow",
    "git_branch_flow",
    "git_remote_and_reset",
    "web_search",
    "web_fetch",
];

pub(super) fn is_mutating_git_tool(name: &str, args: &Value) -> bool {
    match name {
        "git_commit_flow" | "git_branch_flow" => true,
        "git_remote_and_reset" => args.get("action").and_then(Value::as_str) != Some("fetch"),
        _ => false,
    }
}

pub(super) fn is_read_only_tool(name: &str, args: &Value) -> bool {
    matches!(
        name,
        "read_file" | "git_inspect" | "git_diff" | "git_search" | "web_search" | "web_fetch"
    ) || (name == "git_remote_and_reset"
        && args.get("action").and_then(Value::as_str) == Some("fetch"))
}

fn capture_pre_snapshot(repo_root: &Path) -> String {
    let snap_dir = data_dir().join("snapshots");
    let mgr = SnapshotManager::new(&snap_dir);
    if let Ok(id) = mgr.create_snapshot() {
        return id;
    }
    let sha = inspect_repo_state(repo_root)
        .ok()
        .and_then(|s| s.head_sha)
        .unwrap_or_else(|| "worktree".to_string());
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("git-snap-{sha}-{ts}")
}

pub(super) async fn execute_gui_tool(
    id: String,
    name: String,
    args: Value,
    repo_root: &Path,
    registry: &Arc<ToolRegistry>,
    tx: &Sender,
    cancel: &CancellationToken,
) -> Result<(String, bool, String), String> {
    if !ACTIVE_GUI_TOOLS.contains(&name.as_str()) {
        return Err(format!(
            "Tool '{name}' is not enabled in the desktop workspace"
        ));
    }

    let mutating_git = is_mutating_git_tool(&name, &args);
    let snapshot_id = if name == "write_file" {
        let root = repo_root.to_path_buf();
        let args_copy = args.clone();
        tokio::task::spawn_blocking(move || {
            super::snapshot_store::capture_file_snapshot(&root, &args_copy)
                .unwrap_or_else(|| capture_pre_snapshot(&root))
        })
        .await
        .ok()
    } else if mutating_git || name == "run_terminal_command" {
        let root = repo_root.to_path_buf();
        tokio::task::spawn_blocking(move || capture_pre_snapshot(&root))
            .await
            .ok()
    } else {
        None
    };

    let needs_explicit_card = !is_read_only_tool(&name, &args) || name == "read_file";
    if needs_explicit_card {
        let (response, rx) = oneshot::channel();
        let event = RuntimeUiEvent::ToolCallRequested(Request {
            name: name.to_owned(),
            args: args.clone(),
            snapshot_id: snapshot_id.as_deref().map(str::to_owned),
            response,
            cancel: cancel.child_token(),
        });
        tx.send(event).await.map_err(|e| e.to_string())?;
        let decision = tokio::select! {
            biased;
            () = cancel.cancelled() => PermissionResponse::Deny,
            dec = rx => dec.unwrap_or(PermissionResponse::Deny),
        };
        if decision != PermissionResponse::Allow {
            return Ok((
                id,
                false,
                serde_json::json!({
                    "is_error": true,
                    "error": format!("User denied '{name}'"),
                    "hint": "Acknowledge the denial and ask the user how to proceed."
                })
                .to_string(),
            ));
        }
    }

    let audit = tokio::task::spawn_blocking(|| AuditStore::new(data_dir().join("audit.db")))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    let policy = PolicyContext {
        permission_tier: PermissionTier::WorkspaceWrite,
        trust_level: TrustLevel::Auto,
        workspace_root: repo_root.to_path_buf(),
        ..Default::default()
    };
    let path = policy.workspace_root.display().to_string();
    let requester: Arc<dyn PermissionRequester> = Arc::new(approval::GuiAutoApproved {
        tx: tx.clone(),
        cancel: cancel.child_token(),
        already_approved: needs_explicit_card,
        snapshot_id,
    });
    let req = ToolRequest {
        call_id: id,
        name: name.to_owned(),
        arguments: args.clone(),
        confidence: 1.0,
    };

    let (call_id, result, _) = ToolRuntime::new(Some(requester), None)
        .execute(
            req,
            vec![],
            ConfirmationPolicy::Bypassed,
            policy,
            Some(Arc::new(audit)),
            path,
            Arc::clone(registry),
            None,
        )
        .await;

    if result.success
        && (name == "web_search" || name == "web_fetch")
        && let Some(banner) = banner_from_web_tool(&name, &args, &result.output)
    {
        drop(tx.send(RuntimeUiEvent::ResearchProgress(banner)).await);
    }

    if result.success && (mutating_git || name == "write_file" || name == "run_terminal_command") {
        drop(tx.send(RuntimeUiEvent::RepoChanged).await);
    }

    Ok((call_id, result.success, result.output))
}

fn banner_from_web_tool(name: &str, args: &Value, raw_output: &str) -> Option<ResearchBanner> {
    let parsed: Value = serde_json::from_str(raw_output).ok()?;
    let mut banner = ResearchBanner {
        total: 1,
        elapsed: Some(std::time::Duration::from_millis(1)),
        ..Default::default()
    };

    if name == "web_search" {
        if let Some(q) = parsed.get("query").and_then(Value::as_str) {
            banner.queries.push(q.to_string());
        }
        if let Some(items) = parsed.get("results").and_then(Value::as_array) {
            for item in items {
                let url = item.get("url").and_then(Value::as_str).unwrap_or_default();
                let title = item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let snippet = item
                    .get("snippet")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Some(src) = Source::new(url.into(), title.into(), snippet.into()) {
                    banner.sources.push(src);
                }
            }
        }
        banner.quality = Some(format!("Search · {} hits", banner.sources.len()));
        return Some(banner);
    }

    if let Some(q) = args.get("query").and_then(Value::as_str) {
        banner.queries.push(q.to_string());
    }
    if let Some(url) = parsed.get("url").and_then(Value::as_str)
        && let Some(src) = Source::new(url.into(), "Fetched page".into(), String::new())
    {
        banner.sources.push(src);
    }
    if let Some(cites) = parsed.get("citations").and_then(Value::as_array) {
        for c in cites.iter().take(6) {
            let url = c.get("url").and_then(Value::as_str).unwrap_or_default();
            let label = c.get("label").and_then(Value::as_str).unwrap_or("link");
            if let Some(src) = Source::new(url.into(), label.into(), String::new())
                && !banner.sources.iter().any(|s| s.url == src.url)
            {
                banner.sources.push(src);
            }
        }
    }
    if let Some(q_obj) = parsed.get("quality") {
        let status = q_obj
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("good");
        let score = q_obj.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        if status == "degraded_or_blocked" {
            let reason = q_obj
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("degraded");
            banner.quality = Some(format!("Degraded ({reason}) · {score:.2}"));
        } else {
            banner.quality = Some(format!("Fit Markdown · Q {score:.2}"));
        }
    }
    Some(banner)
}
