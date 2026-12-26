//! Read-only Git inspection tool (`git_inspect`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, Tool};

use super::exec::{
    inspect_repo_state, run_git, tool_error, tool_ok, validate_ref_arg, validate_rel_path,
};

const DEFAULT_LIMIT: u32 = 20;

/// Input arguments for `git_inspect`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitInspectInput {
    pub action: String,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub ref_name: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub line_range: Option<String>,
}

/// Consolidated read-only Git repository inspection tool.
#[derive(Debug, Default)]
pub struct GitInspectTool;

impl Tool for GitInspectTool {
    fn name(&self) -> String {
        "git_inspect".to_string()
    }

    fn description(&self) -> String {
        "Call when the user asks to check git status, branches, commit log, commit details, blame, refs, stashes, merge-base, conflicts, or reflog. Example: {\"action\": \"status\"} or {\"action\": \"log\", \"limit\": 10}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": [
                        "status", "branches", "log", "show", "blame",
                        "refs", "stash_list", "merge_base", "conflicts", "reflog"
                    ],
                    "description": "Inspection action to run."
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum entries to return (default 20, max 100)."
                },
                "ref_name": {
                    "type": "string",
                    "description": "Branch, tag, or commit ref (used by show, log, merge_base, blame)."
                },
                "path": {
                    "type": "string",
                    "description": "Optional repository-relative file path (required for blame)."
                },
                "line_range": {
                    "type": "string",
                    "description": "Optional line range like '10,40' for blame."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: ConfirmationPolicy,
        ctx: &PolicyContext,
    ) -> ToolResult {
        let input: GitInspectInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error(
                    &format!("Invalid git_inspect arguments: {err}"),
                    "Provide {\"action\": \"status|branches|log|show|blame|refs|stash_list|merge_base|conflicts|reflog\"}",
                );
            }
        };

        let limit = input.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, 100);
        let root = &ctx.workspace_root;

        match input.action.as_str() {
            "status" => match inspect_repo_state(root) {
                Ok(state) => tool_ok(json!({ "action": "status", "state": state })),
                Err(err) => tool_error(&err.to_string(), "Ensure workspace is inside a Git repo."),
            },
            "branches" => run_list(
                root,
                "branches",
                &[
                    "branch",
                    "-a",
                    "--format=%(HEAD) %(refname:short) %(objectname:short) %(upstream:short)",
                ],
                limit,
            ),
            "log" => {
                let n_arg = format!("-n{limit}");
                let mut args_vec = vec![
                    "log".to_string(),
                    n_arg,
                    "--pretty=format:%h %ad %an | %s".to_string(),
                    "--date=short".to_string(),
                ];
                if let Some(r) = &input.ref_name {
                    match validate_ref_arg(r) {
                        Ok(valid) => args_vec.push(valid),
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid ref_name."),
                    }
                }
                if let Some(p) = &input.path {
                    match validate_rel_path(p) {
                        Ok(valid) => {
                            args_vec.push("--".to_string());
                            args_vec.push(valid);
                        }
                        Err(err) => return tool_error(&err.to_string(), "Pass a relative path."),
                    }
                }
                run_owned(root, "log", &args_vec, limit)
            }
            "show" => {
                let target = match input.ref_name.as_deref() {
                    Some(r) => match validate_ref_arg(r) {
                        Ok(valid) => valid,
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid ref_name."),
                    },
                    None => "HEAD".to_string(),
                };
                let args_vec = vec![
                    "show".to_string(),
                    "--stat".to_string(),
                    "--pretty=format:%H%nAuthor: %an <%ae>%nDate: %ad%n%n%B".to_string(),
                    target,
                ];
                run_owned(root, "show", &args_vec, 200)
            }
            "blame" => {
                let Some(raw_path) = input.path.as_deref() else {
                    return tool_error(
                        "blame requires 'path'",
                        "Pass {\"action\": \"blame\", \"path\": \"src/main.rs\", \"line_range\": \"1,30\"}",
                    );
                };
                let path = match validate_rel_path(raw_path) {
                    Ok(p) => p,
                    Err(err) => return tool_error(&err.to_string(), "Pass a relative file path."),
                };
                let mut args_vec = vec!["blame".to_string(), "--line-porcelain".to_string()];
                if let Some(range) = input
                    .line_range
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let normalized = range.replace(':', ",");
                    if !normalized.chars().all(|c| c.is_ascii_digit() || c == ',') {
                        return tool_error(
                            "Invalid line_range format",
                            "Use 'start,end' such as '10,40'.",
                        );
                    }
                    args_vec.push(format!("-L{normalized}"));
                }
                if let Some(r) = &input.ref_name {
                    match validate_ref_arg(r) {
                        Ok(valid) => args_vec.push(valid),
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid ref_name."),
                    }
                }
                args_vec.push("--".to_string());
                args_vec.push(path);
                run_owned(root, "blame", &args_vec, 200)
            }
            "refs" => run_list(
                root,
                "refs",
                &[
                    "for-each-ref",
                    "--format=%(refname:short) %(objectname:short) %(objecttype)",
                ],
                limit,
            ),
            "stash_list" => run_list(root, "stash_list", &["stash", "list"], limit),
            "merge_base" => {
                let Some(other) = input.ref_name.as_deref() else {
                    return tool_error(
                        "merge_base requires 'ref_name'",
                        "Pass {\"action\": \"merge_base\", \"ref_name\": \"main\"}",
                    );
                };
                let valid = match validate_ref_arg(other) {
                    Ok(v) => v,
                    Err(err) => return tool_error(&err.to_string(), "Pass a valid ref_name."),
                };
                run_owned(
                    root,
                    "merge_base",
                    &["merge-base".to_string(), "HEAD".to_string(), valid],
                    5,
                )
            }
            "conflicts" => match inspect_repo_state(root) {
                Ok(state) => tool_ok(json!({
                    "action": "conflicts",
                    "active_state": state.active_state,
                    "conflicts": state.conflicts,
                    "count": state.conflicts.len(),
                })),
                Err(err) => tool_error(&err.to_string(), "Check repository state."),
            },
            "reflog" => {
                let n_arg = format!("-n{limit}");
                let args_vec = vec![
                    "reflog".to_string(),
                    n_arg,
                    "--pretty=format:%h %gd %gs".to_string(),
                ];
                run_owned(root, "reflog", &args_vec, limit)
            }
            other => tool_error(
                &format!("Unsupported git_inspect action '{other}'"),
                "Use one of: status, branches, log, show, blame, refs, stash_list, merge_base, conflicts, reflog.",
            ),
        }
    }
}

fn run_list(root: &std::path::Path, action: &str, args: &[&str], limit: u32) -> ToolResult {
    match run_git(root, args) {
        Ok(out) if out.success => {
            let all_lines: Vec<&str> = out.stdout.lines().collect();
            let max = usize::try_from(limit).unwrap_or(20);
            let truncated = all_lines.len() > max;
            let lines: Vec<&str> = all_lines.into_iter().take(max).collect();
            tool_ok(json!({
                "action": action,
                "lines": lines,
                "truncated": truncated,
            }))
        }
        Ok(out) => tool_error(out.stderr.trim(), "Verify repository refs and arguments."),
        Err(err) => tool_error(&err.to_string(), "Ensure git is available in a valid repo."),
    }
}

fn run_owned(root: &std::path::Path, action: &str, args: &[String], limit: u32) -> ToolResult {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_list(root, action, &refs, limit)
}
