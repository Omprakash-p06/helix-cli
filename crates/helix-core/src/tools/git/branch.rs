//! Mutating Git branching, merging, rebasing, and stash tool (`git_branch_flow`).

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, Tool};

use super::exec::{
    RepoOperationState, inspect_repo_state, run_git, tool_error, tool_ok, validate_ref_arg,
};

/// Input arguments for `git_branch_flow`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitBranchFlowInput {
    pub action: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub from_ref: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

/// Consolidated mutating Git branch/merge/rebase/stash workflow tool.
#[derive(Debug, Default)]
pub struct GitBranchFlowTool;

impl Tool for GitBranchFlowTool {
    fn name(&self) -> String {
        "git_branch_flow".to_string()
    }

    fn description(&self) -> String {
        "Call when the user asks to create or switch branches, merge, rebase, cherry-pick, stash changes, or abort/continue a merge or rebase. Returns structured conflict files if conflicts occur. Example: {\"action\": \"create_branch\", \"target\": \"feat/my-fix\"}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": [
                        "create_branch", "switch", "merge", "rebase",
                        "cherry_pick", "stash_push", "stash_pop", "abort_op", "continue_op"
                    ],
                    "description": "Branch or history workflow action."
                },
                "target": {
                    "type": "string",
                    "description": "Branch name, commit SHA, or stash ref."
                },
                "from_ref": {
                    "type": "string",
                    "description": "Optional starting ref for create_branch."
                },
                "message": {
                    "type": "string",
                    "description": "Optional message for stash_push or merge."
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
        let input: GitBranchFlowInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error(
                    &format!("Invalid git_branch_flow arguments: {err}"),
                    "Provide {\"action\": \"create_branch|switch|merge|rebase|cherry_pick|stash_push|stash_pop|abort_op|continue_op\"}",
                );
            }
        };

        let root = &ctx.workspace_root;
        let cmd: Vec<String> = match input.action.as_str() {
            "create_branch" => {
                let target = match require_target(input.target.as_deref(), "create_branch") {
                    Ok(v) => v,
                    Err(res) => return res,
                };
                let mut v = vec!["checkout".to_string(), "-b".to_string(), target];
                if let Some(from) = input.from_ref.as_deref() {
                    match validate_ref_arg(from) {
                        Ok(valid) => v.push(valid),
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid from_ref."),
                    }
                }
                v
            }
            "switch" => {
                let target = match require_target(input.target.as_deref(), "switch") {
                    Ok(v) => v,
                    Err(res) => return res,
                };
                vec!["switch".to_string(), target]
            }
            "merge" => {
                let target = match require_target(input.target.as_deref(), "merge") {
                    Ok(v) => v,
                    Err(res) => return res,
                };
                let mut v = vec!["merge".to_string(), "--no-edit".to_string()];
                if let Some(msg) = input
                    .message
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    v.push("-m".to_string());
                    v.push(msg.to_string());
                }
                v.push(target);
                v
            }
            "rebase" => {
                let target = match require_target(input.target.as_deref(), "rebase") {
                    Ok(v) => v,
                    Err(res) => return res,
                };
                vec!["rebase".to_string(), target]
            }
            "cherry_pick" => {
                let target = match require_target(input.target.as_deref(), "cherry_pick") {
                    Ok(v) => v,
                    Err(res) => return res,
                };
                vec!["cherry-pick".to_string(), target]
            }
            "stash_push" => {
                let mut v = vec!["stash".to_string(), "push".to_string(), "-u".to_string()];
                if let Some(msg) = input
                    .message
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    v.push("-m".to_string());
                    v.push(msg.to_string());
                }
                v
            }
            "stash_pop" => {
                let mut v = vec!["stash".to_string(), "pop".to_string()];
                if let Some(t) = input.target.as_deref() {
                    match validate_ref_arg(t) {
                        Ok(valid) => v.push(valid),
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid stash ref."),
                    }
                }
                v
            }
            "abort_op" => match active_op_cmd(root, "--abort") {
                Ok(v) => v,
                Err(res) => return res,
            },
            "continue_op" => match active_op_cmd(root, "--continue") {
                Ok(v) => v,
                Err(res) => return res,
            },
            other => {
                return tool_error(
                    &format!("Unsupported git_branch_flow action '{other}'"),
                    "Use create_branch, switch, merge, rebase, cherry_pick, stash_push, stash_pop, abort_op, or continue_op.",
                );
            }
        };

        let refs: Vec<&str> = cmd.iter().map(String::as_str).collect();
        match run_git(root, &refs) {
            Ok(out) if out.success => {
                let state = inspect_repo_state(root).ok();
                tool_ok(json!({
                    "action": input.action,
                    "has_conflicts": false,
                    "stdout": out.stdout.trim(),
                    "state": state,
                }))
            }
            Ok(out) => {
                if let Ok(state) = inspect_repo_state(root)
                    && !state.conflicts.is_empty()
                {
                    let conflict_details =
                        collect_conflict_markers(&state.repo_root, &state.conflicts);
                    return tool_ok(json!({
                        "action": input.action,
                        "has_conflicts": true,
                        "active_state": state.active_state,
                        "conflicts": conflict_details,
                        "hint": "Resolve conflict markers in each listed file, stage them with git_commit_flow, then call git_branch_flow with action='continue_op' or 'abort_op'.",
                    }));
                }
                let msg = if out.stderr.trim().is_empty() {
                    out.stdout.trim()
                } else {
                    out.stderr.trim()
                };
                tool_error(msg, "Check git_inspect status and branch/commit names.")
            }
            Err(err) => tool_error(&err.to_string(), "Ensure workspace is inside a Git repo."),
        }
    }
}

fn require_target(target: Option<&str>, action: &str) -> Result<String, ToolResult> {
    let Some(raw) = target else {
        return Err(tool_error(
            &format!("action '{action}' requires 'target'"),
            "Provide a branch name or commit ref in 'target'.",
        ));
    };
    validate_ref_arg(raw).map_err(|err| tool_error(&err.to_string(), "Pass a valid ref name."))
}

fn active_op_cmd(root: &Path, flag: &str) -> Result<Vec<String>, ToolResult> {
    let state = inspect_repo_state(root)
        .map_err(|err| tool_error(&err.to_string(), "Ensure workspace is inside a Git repo."))?;
    match state.active_state {
        RepoOperationState::Merging => Ok(vec!["merge".to_string(), flag.to_string()]),
        RepoOperationState::Rebasing => Ok(vec!["rebase".to_string(), flag.to_string()]),
        RepoOperationState::CherryPicking => Ok(vec!["cherry-pick".to_string(), flag.to_string()]),
        RepoOperationState::Bisecting => Ok(vec!["bisect".to_string(), "reset".to_string()]),
        RepoOperationState::Clean => Err(tool_error(
            "No in-progress merge, rebase, or cherry-pick operation found",
            "Check git_inspect status before calling abort_op or continue_op.",
        )),
    }
}

fn collect_conflict_markers(repo_root: &Path, files: &[String]) -> Vec<Value> {
    files
        .iter()
        .map(|rel| {
            let full = repo_root.join(rel);
            let markers: Vec<String> = fs::read_to_string(&full)
                .ok()
                .map(|content| {
                    content
                        .lines()
                        .enumerate()
                        .filter(|(_, line)| {
                            line.starts_with("<<<<<<<")
                                || line.starts_with("=======")
                                || line.starts_with(">>>>>>>")
                        })
                        .take(18)
                        .map(|(idx, line)| format!("L{}: {line}", idx + 1))
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "path": rel,
                "markers": markers,
            })
        })
        .collect()
}
