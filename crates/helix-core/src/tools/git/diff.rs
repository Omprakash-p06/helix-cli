//! Bounded read-only Git diff tool (`git_diff`) with file-level `+N -M` headers.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, Tool};

use super::exec::{run_git, tool_error, tool_ok, validate_ref_arg, validate_rel_path};

const DEFAULT_MAX_LINES: u32 = 200;

/// Input arguments for `git_diff`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitDiffInput {
    pub scope: String,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub stat_only: Option<bool>,
    #[serde(default)]
    pub max_lines: Option<u32>,
}

#[derive(Debug, Serialize)]
struct FileStat {
    path: String,
    added: u32,
    removed: u32,
}

/// Consolidated read-only Git diff tool.
#[derive(Debug, Default)]
pub struct GitDiffTool;

impl Tool for GitDiffTool {
    fn name(&self) -> String {
        "git_diff".to_string()
    }

    fn description(&self) -> String {
        "Call when the user asks to view unstaged changes, staged changes, a commit diff, or a range diff between branches/commits. Always returns +N -M file stats and truncates cleanly. Example: {\"scope\": \"unstaged\", \"max_lines\": 200}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "scope": {
                    "type": "string",
                    "enum": ["unstaged", "staged", "range", "commit"],
                    "description": "Diff scope."
                },
                "base": {
                    "type": "string",
                    "description": "Base ref for scope=range or commit SHA for scope=commit."
                },
                "head": {
                    "type": "string",
                    "description": "Head ref for scope=range (default HEAD)."
                },
                "path": {
                    "type": "string",
                    "description": "Optional repository-relative file path to narrow the diff."
                },
                "stat_only": {
                    "type": "boolean",
                    "description": "If true, return only file-level +N -M stats without patch lines."
                },
                "max_lines": {
                    "type": "integer",
                    "description": "Maximum diff lines to return (default 200)."
                }
            },
            "required": ["scope"],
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
        let input: GitDiffInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error(
                    &format!("Invalid git_diff arguments: {err}"),
                    "Provide {\"scope\": \"unstaged|staged|range|commit\", \"max_lines\": 200}",
                );
            }
        };

        let mut base_args = Vec::<String>::new();
        match input.scope.as_str() {
            "unstaged" => {
                base_args.push("diff".to_string());
            }
            "staged" => {
                base_args.push("diff".to_string());
                base_args.push("--cached".to_string());
            }
            "range" => {
                let Some(raw_base) = input.base.as_deref() else {
                    return tool_error(
                        "scope='range' requires 'base'",
                        "Pass {\"scope\": \"range\", \"base\": \"main\", \"head\": \"HEAD\"}",
                    );
                };
                let base_ref = match validate_ref_arg(raw_base) {
                    Ok(v) => v,
                    Err(err) => return tool_error(&err.to_string(), "Pass a valid base ref."),
                };
                let head_ref = match input.head.as_deref() {
                    Some(h) => match validate_ref_arg(h) {
                        Ok(v) => v,
                        Err(err) => return tool_error(&err.to_string(), "Pass a valid head ref."),
                    },
                    None => "HEAD".to_string(),
                };
                base_args.push("diff".to_string());
                base_args.push(format!("{base_ref}...{head_ref}"));
            }
            "commit" => {
                let target = match input.base.as_deref().or(input.head.as_deref()) {
                    Some(r) => match validate_ref_arg(r) {
                        Ok(v) => v,
                        Err(err) => {
                            return tool_error(&err.to_string(), "Pass a valid commit ref.");
                        }
                    },
                    None => "HEAD".to_string(),
                };
                base_args.push("show".to_string());
                base_args.push("--format=".to_string());
                base_args.push(target);
            }
            other => {
                return tool_error(
                    &format!("Unsupported git_diff scope '{other}'"),
                    "Use scope: unstaged, staged, range, or commit.",
                );
            }
        }

        let valid_path = match input.path.as_deref() {
            Some(p) => match validate_rel_path(p) {
                Ok(v) => Some(v),
                Err(err) => return tool_error(&err.to_string(), "Pass a repo-relative path."),
            },
            None => None,
        };

        let mut stat_args = base_args.clone();
        stat_args.push("--numstat".to_string());
        if let Some(p) = &valid_path {
            stat_args.push("--".to_string());
            stat_args.push(p.clone());
        }
        let stat_refs: Vec<&str> = stat_args.iter().map(String::as_str).collect();
        let stat_out = match run_git(&ctx.workspace_root, &stat_refs) {
            Ok(out) if out.success => out,
            Ok(out) => return tool_error(out.stderr.trim(), "Verify refs and path exist."),
            Err(err) => return tool_error(&err.to_string(), "Ensure workspace is a Git repo."),
        };

        let mut files = Vec::new();
        let mut total_added = 0u32;
        let mut total_removed = 0u32;
        for line in stat_out.stdout.lines() {
            let mut parts = line.split('\t');
            let (Some(a), Some(r), Some(p)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let added = a.parse::<u32>().unwrap_or(0);
            let removed = r.parse::<u32>().unwrap_or(0);
            total_added = total_added.saturating_add(added);
            total_removed = total_removed.saturating_add(removed);
            files.push(FileStat {
                path: p.to_string(),
                added,
                removed,
            });
        }

        if input.stat_only.unwrap_or(false) {
            return tool_ok(json!({
                "scope": input.scope,
                "summary": format!("+{total_added} -{total_removed} across {} file(s)", files.len()),
                "total_added": total_added,
                "total_removed": total_removed,
                "files": files,
                "truncated": false,
            }));
        }

        let mut patch_args = base_args;
        if let Some(p) = &valid_path {
            patch_args.push("--".to_string());
            patch_args.push(p.clone());
        }
        let patch_refs: Vec<&str> = patch_args.iter().map(String::as_str).collect();
        let patch_out = match run_git(&ctx.workspace_root, &patch_refs) {
            Ok(out) if out.success => out,
            Ok(out) => return tool_error(out.stderr.trim(), "Verify refs and path exist."),
            Err(err) => return tool_error(&err.to_string(), "Ensure workspace is a Git repo."),
        };

        let max_lines =
            usize::try_from(input.max_lines.unwrap_or(DEFAULT_MAX_LINES).clamp(1, 2000))
                .unwrap_or(200);
        let all_lines: Vec<&str> = patch_out.stdout.lines().collect();
        let truncated = all_lines.len() > max_lines;
        let diff_text = all_lines
            .into_iter()
            .take(max_lines)
            .collect::<Vec<_>>()
            .join("\n");

        let mut payload = json!({
            "scope": input.scope,
            "summary": format!("+{total_added} -{total_removed} across {} file(s)", files.len()),
            "total_added": total_added,
            "total_removed": total_removed,
            "files": files,
            "diff": diff_text,
            "truncated": truncated,
        });
        if truncated && let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "hint".to_string(),
                json!("Re-call git_diff with path=<file>"),
            );
        }
        tool_ok(payload)
    }
}
