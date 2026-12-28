//! Mutating Git staging, committing, amending, and discard tool (`git_commit_flow`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, Tool};

use super::exec::{inspect_repo_state, run_git, tool_error, tool_ok, validate_rel_path};

/// Input arguments for `git_commit_flow`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitCommitFlowInput {
    pub action: String,
    #[serde(default)]
    pub paths: Option<Vec<String>>,
    #[serde(default)]
    pub message: Option<String>,
}

/// Consolidated mutating Git commit workflow tool (policy + snapshot + HITL gated).
#[derive(Debug, Default)]
pub struct GitCommitFlowTool;

impl Tool for GitCommitFlowTool {
    fn name(&self) -> String {
        "git_commit_flow".to_string()
    }

    fn description(&self) -> String {
        "Call when the user asks to stage files, unstage files, create a commit, amend the last commit, or discard unstaged changes in a file. Example: {\"action\": \"stage\", \"paths\": [\"src/lib.rs\"]} or {\"action\": \"commit\", \"message\": \"feat(core): add helper\"}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["stage", "unstage", "commit", "amend", "discard_file"],
                    "description": "Commit workflow action."
                },
                "paths": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Repository-relative file paths for stage, unstage, or discard_file."
                },
                "message": {
                    "type": "string",
                    "description": "Commit message (required for commit; optional for amend)."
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
        let input: GitCommitFlowInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error(
                    &format!("Invalid git_commit_flow arguments: {err}"),
                    "Pass {\"action\": \"stage|unstage|commit|amend|discard_file\", \"paths\": [...], \"message\": \"...\"}",
                );
            }
        };

        let root = &ctx.workspace_root;
        match input.action.as_str() {
            "stage" => {
                let paths = match require_valid_paths(input.paths.as_deref()) {
                    Ok(p) => p,
                    Err(res) => return res,
                };
                let mut cmd = vec!["add".to_string(), "--".to_string()];
                cmd.extend(paths);
                run_commit_cmd(root, "stage", &cmd)
            }
            "unstage" => {
                let paths = match require_valid_paths(input.paths.as_deref()) {
                    Ok(p) => p,
                    Err(res) => return res,
                };
                let mut cmd = vec![
                    "restore".to_string(),
                    "--staged".to_string(),
                    "--".to_string(),
                ];
                cmd.extend(paths);
                run_commit_cmd(root, "unstage", &cmd)
            }
            "commit" => {
                let msg = input.message.as_deref().map(str::trim).unwrap_or("");
                if msg.is_empty() {
                    return tool_error(
                        "Commit message must not be empty",
                        "Provide a non-empty conventional commit message in 'message'.",
                    );
                }
                if let Some(paths) = input.paths.as_deref()
                    && !paths.is_empty()
                {
                    let valid = match require_valid_paths(Some(paths)) {
                        Ok(p) => p,
                        Err(res) => return res,
                    };
                    let mut add_cmd = vec!["add".to_string(), "--".to_string()];
                    add_cmd.extend(valid);
                    let add_refs: Vec<&str> = add_cmd.iter().map(String::as_str).collect();
                    if let Ok(out) = run_git(root, &add_refs)
                        && !out.success
                    {
                        return tool_error(out.stderr.trim(), "Fix paths before committing.");
                    }
                }
                let cmd = vec!["commit".to_string(), "-m".to_string(), msg.to_string()];
                run_commit_cmd(root, "commit", &cmd)
            }
            "amend" => {
                let mut cmd = vec!["commit".to_string(), "--amend".to_string()];
                if let Some(raw_msg) = input.message.as_deref() {
                    let trimmed = raw_msg.trim();
                    if trimmed.is_empty() {
                        return tool_error(
                            "Amend message cannot be empty when specified",
                            "Omit 'message' to keep the existing message or supply a non-empty string.",
                        );
                    }
                    cmd.push("-m".to_string());
                    cmd.push(trimmed.to_string());
                } else {
                    cmd.push("--no-edit".to_string());
                }
                run_commit_cmd(root, "amend", &cmd)
            }
            "discard_file" => {
                let paths = match require_valid_paths(input.paths.as_deref()) {
                    Ok(p) => p,
                    Err(res) => return res,
                };
                let mut cmd = vec![
                    "restore".to_string(),
                    "--worktree".to_string(),
                    "--".to_string(),
                ];
                cmd.extend(paths);
                run_commit_cmd(root, "discard_file", &cmd)
            }
            other => tool_error(
                &format!("Unsupported git_commit_flow action '{other}'"),
                "Use stage, unstage, commit, amend, or discard_file.",
            ),
        }
    }
}

fn require_valid_paths(paths: Option<&[String]>) -> Result<Vec<String>, ToolResult> {
    let Some(list) = paths.filter(|l| !l.is_empty()) else {
        return Err(tool_error(
            "paths array must contain at least one relative file path",
            "Pass \"paths\": [\"path/to/file.rs\"]",
        ));
    };
    let mut validated = Vec::with_capacity(list.len());
    for p in list {
        match validate_rel_path(p) {
            Ok(valid) => validated.push(valid),
            Err(err) => {
                return Err(tool_error(
                    &err.to_string(),
                    "Use repository-relative paths.",
                ));
            }
        }
    }
    Ok(validated)
}

fn run_commit_cmd(root: &std::path::Path, action: &str, cmd: &[String]) -> ToolResult {
    let refs: Vec<&str> = cmd.iter().map(String::as_str).collect();
    match run_git(root, &refs) {
        Ok(out) if out.success => {
            let state = inspect_repo_state(root).ok();
            tool_ok(json!({
                "action": action,
                "stdout": out.stdout.trim(),
                "state": state,
            }))
        }
        Ok(out) => tool_error(
            if out.stderr.trim().is_empty() {
                out.stdout.trim()
            } else {
                out.stderr.trim()
            },
            "Inspect git_inspect status and ensure staged changes exist.",
        ),
        Err(err) => tool_error(
            &err.to_string(),
            "Ensure workspace is inside a Git repository.",
        ),
    }
}
