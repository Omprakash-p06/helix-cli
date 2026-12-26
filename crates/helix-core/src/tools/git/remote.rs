//! Gated Git remote synchronization, reset, and revert tool (`git_remote_and_reset`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, Tool};

use super::exec::{inspect_repo_state, run_git, tool_error, tool_ok, validate_ref_arg};

/// Input arguments for `git_remote_and_reset`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitRemoteAndResetInput {
    pub action: String,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub force_with_lease: Option<bool>,
}

/// Consolidated gated Git remote/reset/revert tool.
#[derive(Debug, Default)]
pub struct GitRemoteAndResetTool;

impl Tool for GitRemoteAndResetTool {
    fn name(&self) -> String {
        "git_remote_and_reset".to_string()
    }

    fn description(&self) -> String {
        "Call when the user asks to fetch, pull, push, revert a commit, or reset HEAD (soft/mixed/hard). Fetch is read-safe; mutating operations require approval and protected force-push is denied by default. Example: {\"action\": \"fetch\", \"remote\": \"origin\"}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["fetch", "pull", "push", "reset_soft", "reset_mixed", "reset_hard", "revert"],
                    "description": "Remote or reset operation."
                },
                "remote": {
                    "type": "string",
                    "description": "Remote name (default origin)."
                },
                "branch": {
                    "type": "string",
                    "description": "Branch name for pull or push."
                },
                "target": {
                    "type": "string",
                    "description": "Target commit/ref for reset_* or revert."
                },
                "force_with_lease": {
                    "type": "boolean",
                    "description": "Use --force-with-lease on push (blocked on main/master by default)."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    fn is_transactional(&self) -> bool {
        true
    }

    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: ConfirmationPolicy,
        ctx: &PolicyContext,
    ) -> ToolResult {
        let input: GitRemoteAndResetInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error(
                    &format!("Invalid git_remote_and_reset arguments: {err}"),
                    "Provide {\"action\": \"fetch|pull|push|reset_soft|reset_mixed|reset_hard|revert\"}",
                );
            }
        };

        let root = &ctx.workspace_root;
        let remote = match input.remote.as_deref() {
            Some(r) => match validate_ref_arg(r) {
                Ok(v) => v,
                Err(err) => return tool_error(&err.to_string(), "Pass a valid remote name."),
            },
            None => "origin".to_string(),
        };

        let cmd: Vec<String> = match input.action.as_str() {
            "fetch" => {
                let mut v = vec!["fetch".to_string(), remote];
                if let Some(b) = input.branch.as_deref() {
                    match validate_ref_arg(b) {
                        Ok(valid) => v.push(valid),
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid branch."),
                    }
                }
                v
            }
            "pull" => {
                let mut v = vec!["pull".to_string(), "--ff-only".to_string(), remote];
                if let Some(b) = input.branch.as_deref() {
                    match validate_ref_arg(b) {
                        Ok(valid) => v.push(valid),
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid branch."),
                    }
                }
                v
            }
            "push" => {
                let force_lease = input.force_with_lease.unwrap_or(false);
                let branch = match input.branch.as_deref() {
                    Some(b) => match validate_ref_arg(b) {
                        Ok(valid) => Some(valid),
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid branch."),
                    },
                    None => inspect_repo_state(root).ok().and_then(|s| s.branch),
                };
                if force_lease
                    && matches!(branch.as_deref(), Some("main" | "master"))
                    && !ctx.allows_protected_force_push()
                {
                    return tool_error(
                        "Force-push to protected branch (main/master) is denied by policy",
                        "Push to a feature branch instead or explicitly enable protected force-push override.",
                    );
                }
                let mut v = vec!["push".to_string()];
                if force_lease {
                    v.push("--force-with-lease".to_string());
                }
                v.push(remote);
                if let Some(b) = branch {
                    v.push(b);
                }
                v
            }
            "reset_soft" | "reset_mixed" | "reset_hard" => {
                let mode = match input.action.as_str() {
                    "reset_soft" => "--soft",
                    "reset_mixed" => "--mixed",
                    _ => "--hard",
                };
                let target = match input.target.as_deref() {
                    Some(t) => match validate_ref_arg(t) {
                        Ok(valid) => valid,
                        Err(err) => {
                            return tool_error(&err.to_string(), "Pass a valid target ref.");
                        }
                    },
                    None => "HEAD".to_string(),
                };
                vec!["reset".to_string(), mode.to_string(), target]
            }
            "revert" => {
                let Some(raw_target) = input.target.as_deref() else {
                    return tool_error(
                        "revert requires 'target' commit SHA or ref",
                        "Pass {\"action\": \"revert\", \"target\": \"HEAD\"}",
                    );
                };
                let target = match validate_ref_arg(raw_target) {
                    Ok(valid) => valid,
                    Err(err) => return tool_error(&err.to_string(), "Pass a valid commit ref."),
                };
                vec!["revert".to_string(), "--no-edit".to_string(), target]
            }
            other => {
                return tool_error(
                    &format!("Unsupported git_remote_and_reset action '{other}'"),
                    "Use fetch, pull, push, reset_soft, reset_mixed, reset_hard, or revert.",
                );
            }
        };

        let refs: Vec<&str> = cmd.iter().map(String::as_str).collect();
        match run_git(root, &refs) {
            Ok(out) if out.success => {
                let state = inspect_repo_state(root).ok();
                tool_ok(json!({
                    "action": input.action,
                    "stdout": out.stdout.trim(),
                    "stderr": out.stderr.trim(),
                    "state": state,
                }))
            }
            Ok(out) => {
                let msg = if out.stderr.trim().is_empty() {
                    out.stdout.trim()
                } else {
                    out.stderr.trim()
                };
                tool_error(
                    msg,
                    "Check remote configuration, branch status, and permissions.",
                )
            }
            Err(err) => tool_error(&err.to_string(), "Ensure workspace is inside a Git repo."),
        }
    }
}
