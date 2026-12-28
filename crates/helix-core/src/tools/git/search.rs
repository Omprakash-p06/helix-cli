//! Read-only Git history search tool (`git_search`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, Tool};

use super::exec::{run_git, tool_error, tool_ok, validate_rel_path};

const DEFAULT_LIMIT: u32 = 20;

/// Input arguments for `git_search`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitSearchInput {
    pub mode: String,
    pub query: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Consolidated read-only Git history search tool.
#[derive(Debug, Default)]
pub struct GitSearchTool;

impl Tool for GitSearchTool {
    fn name(&self) -> String {
        "git_search".to_string()
    }

    fn description(&self) -> String {
        "Call when the user asks to find which commit added/removed a string or regex (pickaxe), search commit messages, or inspect a file's commit history. Example: {\"mode\": \"pickaxe_string\", \"query\": \"HardwareGovernor\", \"limit\": 10}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "mode": {
                    "type": "string",
                    "enum": ["pickaxe_string", "pickaxe_regex", "commit_message", "file_history"],
                    "description": "Search mode."
                },
                "query": {
                    "type": "string",
                    "description": "String, regex, commit message pattern, or file path (for file_history)."
                },
                "author": {
                    "type": "string",
                    "description": "Optional author name/email filter."
                },
                "since": {
                    "type": "string",
                    "description": "Optional date filter such as '2026-01-01' or '30 days ago'."
                },
                "path": {
                    "type": "string",
                    "description": "Optional repository-relative path filter."
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum commits to return (default 20, max 100)."
                }
            },
            "required": ["mode", "query"],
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
        let input: GitSearchInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error(
                    &format!("Invalid git_search arguments: {err}"),
                    "Pass {\"mode\": \"pickaxe_string|pickaxe_regex|commit_message|file_history\", \"query\": \"...\"}",
                );
            }
        };

        let query = input.query.trim();
        if query.is_empty() {
            return tool_error(
                "query must not be empty",
                "Provide a non-empty search query.",
            );
        }

        let limit = input.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, 100);
        let mut git_args = vec![
            "log".to_string(),
            format!("-n{limit}"),
            "--pretty=format:%h %ad %an | %s".to_string(),
            "--date=short".to_string(),
        ];

        if let Some(author) = input
            .author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            git_args.push(format!("--author={author}"));
        }
        if let Some(since) = input
            .since
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            git_args.push(format!("--since={since}"));
        }

        let mut path_filter = input.path.clone();

        match input.mode.as_str() {
            "pickaxe_string" => {
                git_args.push(format!("-S{query}"));
            }
            "pickaxe_regex" => {
                git_args.push(format!("-G{query}"));
            }
            "commit_message" => {
                git_args.push("--fixed-strings".to_string());
                git_args.push(format!("--grep={query}"));
            }
            "file_history" => {
                git_args.push("--follow".to_string());
                if path_filter.is_none() {
                    path_filter = Some(query.to_string());
                }
            }
            other => {
                return tool_error(
                    &format!("Unsupported git_search mode '{other}'"),
                    "Use pickaxe_string, pickaxe_regex, commit_message, or file_history.",
                );
            }
        }

        if let Some(raw_path) = path_filter.as_deref() {
            match validate_rel_path(raw_path) {
                Ok(valid) => {
                    git_args.push("--".to_string());
                    git_args.push(valid);
                }
                Err(err) => return tool_error(&err.to_string(), "Use a repo-relative path."),
            }
        }

        let refs: Vec<&str> = git_args.iter().map(String::as_str).collect();
        match run_git(&ctx.workspace_root, &refs) {
            Ok(out) if out.success => {
                let matches: Vec<&str> = out.stdout.lines().collect();
                tool_ok(json!({
                    "mode": input.mode,
                    "query": query,
                    "count": matches.len(),
                    "matches": matches,
                }))
            }
            Ok(out) => tool_error(out.stderr.trim(), "Verify search syntax and path filter."),
            Err(err) => tool_error(
                &err.to_string(),
                "Ensure workspace is a valid Git repository.",
            ),
        }
    }
}
