//! Tool-call and command risk evaluation.

use regex::Regex;
use serde_json::Value;

use super::commands::DANGEROUS_COMMANDS;
use super::{
    PermissionTier, PolicyContext, PolicyDecision, RiskLevel, SecurityError, validate_command,
};

pub fn tier_allows_tool(tier: PermissionTier, tool_name: &str) -> bool {
    match tier {
        PermissionTier::ReadOnly => {
            matches!(
                tool_name,
                "read_file"
                    | "list_directory"
                    | "search_codebase"
                    | "get_system_stats"
                    | "list_processes"
                    | "get_service_status"
                    | "search_system_files"
                    | "get_system_logs"
                    | "web_search"
                    | "web_fetch"
                    | "git_inspect"
                    | "git_diff"
                    | "git_search"
            )
        }
        PermissionTier::WorkspaceWrite => !matches!(
            tool_name,
            "run_terminal_command" | "service_repair" | "package_repair" | "permission_repair"
        ),
        PermissionTier::FullExec => true,
    }
}

pub fn evaluate_tool_call(tool_name: &str, args: &Value, ctx: &PolicyContext) -> PolicyDecision {
    if is_prompt_injection_pattern(args) {
        return PolicyDecision::Deny {
            reason_code: "INJECTION_PATTERN".to_string(),
            message: "Blocked suspicious instruction pattern.".to_string(),
            remediation: "Rephrase intent without override/exfiltration directives.".to_string(),
        };
    }

    if matches!(
        tool_name,
        "git_commit_flow" | "git_branch_flow" | "git_remote_and_reset"
    ) {
        return evaluate_git_tool_risk(tool_name, args, ctx);
    }

    if !tier_allows_tool(ctx.permission_tier, tool_name) {
        return PolicyDecision::Deny {
            reason_code: "TIER_DENY".to_string(),
            message: format!(
                "Tool '{}' is not allowed in current permission tier.",
                tool_name
            ),
            remediation: "Switch to a higher tier or use an allowed tool.".to_string(),
        };
    }

    if tool_name == "run_terminal_command" {
        return evaluate_command_risk(args, ctx);
    }

    let risk_level = tool_risk_level(tool_name);
    if ctx.trust_level.requires_approval(&risk_level) {
        return PolicyDecision::RequireApproval {
            reason_code: "TRUST_LEVEL_APPROVAL".to_string(),
            message: format!(
                "Tool '{}' requires approval in {} mode.",
                tool_name,
                ctx.trust_level.as_str()
            ),
        };
    }

    PolicyDecision::Allow
}

fn evaluate_git_tool_risk(tool_name: &str, args: &Value, ctx: &PolicyContext) -> PolicyDecision {
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if tool_name == "git_remote_and_reset" && action == "fetch" {
        return PolicyDecision::Allow;
    }

    if ctx.permission_tier == PermissionTier::ReadOnly {
        return PolicyDecision::Deny {
            reason_code: "TIER_DENY".to_string(),
            message: format!(
                "Mutating Git tool '{tool_name}' ({action}) is not allowed in ReadOnly tier."
            ),
            remediation: "Switch to WorkspaceWrite or FullExec permission tier.".to_string(),
        };
    }

    if tool_name == "git_remote_and_reset" {
        let force_lease = args
            .get("force_with_lease")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let branch = args
            .get("branch")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| {
                crate::tools::git::inspect_repo_state(&ctx.workspace_root)
                    .ok()
                    .and_then(|s| s.branch)
            });

        if action == "push" && force_lease && matches!(branch.as_deref(), Some("main" | "master")) {
            if !ctx.allows_protected_force_push() {
                return PolicyDecision::Deny {
                    reason_code: "PROTECTED_BRANCH_FORCE_PUSH".to_string(),
                    message: "Force-push to protected branch 'main'/'master' is denied by policy."
                        .to_string(),
                    remediation: "Push to a feature branch or enable explicit protected override."
                        .to_string(),
                };
            }
            return PolicyDecision::RequireApproval {
                reason_code: "CRITICAL_FORCE_PUSH_PROTECTED".to_string(),
                message: "Critical: force-push to protected branch requires explicit approval."
                    .to_string(),
            };
        }

        if action == "reset_hard" || (action == "push" && force_lease) {
            if ctx.trust_level.requires_approval(&RiskLevel::Critical) {
                return PolicyDecision::RequireApproval {
                    reason_code: "CRITICAL_GIT_ACTION".to_string(),
                    message: format!(
                        "Critical Git action '{tool_name}.{action}' requires explicit approval."
                    ),
                };
            }
            return PolicyDecision::Allow;
        }
    }

    let (risk, reason_code) = match (tool_name, action) {
        ("git_commit_flow", "amend" | "discard_file") => (RiskLevel::High, "HIGH_RISK_GIT_ACTION"),
        ("git_commit_flow", _) => (RiskLevel::High, "GIT_MUTATION_APPROVAL"),
        ("git_branch_flow", _) => (RiskLevel::High, "GIT_BRANCH_APPROVAL"),
        _ => (RiskLevel::High, "GIT_REMOTE_APPROVAL"),
    };

    if ctx.trust_level.requires_approval(&risk) {
        PolicyDecision::RequireApproval {
            reason_code: reason_code.to_string(),
            message: format!(
                "Git action '{tool_name}.{action}' requires approval in {} mode.",
                ctx.trust_level.as_str()
            ),
        }
    } else {
        PolicyDecision::Allow
    }
}

pub fn tool_risk_level(tool_name: &str) -> RiskLevel {
    match tool_name {
        "read_file"
        | "list_directory"
        | "search_codebase"
        | "get_system_stats"
        | "list_processes"
        | "get_service_status"
        | "search_system_files"
        | "get_system_logs"
        | "web_search"
        | "web_fetch"
        | "git_inspect"
        | "git_diff"
        | "git_search" => RiskLevel::Low,
        "write_file" | "append_file" | "edit_file" => RiskLevel::Medium,
        "service_repair" | "package_repair" | "permission_repair" => RiskLevel::Critical,
        "run_terminal_command" => RiskLevel::High,
        _ => RiskLevel::High,
    }
}

pub fn evaluate_command_risk(args: &Value, ctx: &PolicyContext) -> PolicyDecision {
    let Some(raw_cmd) = args.get("command").and_then(|v| v.as_str()) else {
        return PolicyDecision::Deny {
            reason_code: "ARG_MISSING".to_string(),
            message: "run_terminal_command requires a non-empty 'command' string.".to_string(),
            remediation: "Provide a command string in tool arguments.".to_string(),
        };
    };

    match validate_command(raw_cmd, &ctx.workspace_root) {
        Ok(tokens) => {
            let risk_level = if is_medium_risk_command(&tokens) {
                RiskLevel::Medium
            } else {
                RiskLevel::Low
            };

            if ctx.trust_level.requires_approval(&risk_level) {
                PolicyDecision::RequireApproval {
                    reason_code: "TRUST_LEVEL_APPROVAL".to_string(),
                    message: format!(
                        "Command requires approval in {} mode.",
                        ctx.trust_level.as_str()
                    ),
                }
            } else {
                PolicyDecision::Allow
            }
        }
        Err(SecurityError::MetacharacterBlocked(_)) => PolicyDecision::Deny {
            reason_code: "OPERATOR_DENY".to_string(),
            message: "Command chaining/operators are blocked by policy.".to_string(),
            remediation: "Run a single safe command without shell operators.".to_string(),
        },
        Err(SecurityError::DangerousCommand(_)) => PolicyDecision::Deny {
            reason_code: "DESTRUCTIVE_DENY".to_string(),
            message: "Destructive command blocked by policy.".to_string(),
            remediation: "Use non-destructive alternatives or request human approval.".to_string(),
        },
        Err(SecurityError::CommandNotAllowlisted(cmd)) => PolicyDecision::Deny {
            reason_code: "COMMAND_DENY".to_string(),
            message: format!(
                "Command '{}' is not allowlisted for terminal execution.",
                cmd
            ),
            remediation: "Use an allowlisted command family or file-system tools.".to_string(),
        },
        Err(SecurityError::PathTraversal { .. }) => PolicyDecision::Deny {
            reason_code: "PATH_DENY".to_string(),
            message: "Path escapes workspace root.".to_string(),
            remediation: "Use a path inside the configured workspace.".to_string(),
        },
        Err(err) => PolicyDecision::Deny {
            reason_code: "TOKENIZE_FAILED".to_string(),
            message: format!("Command parsing failed: {err}"),
            remediation: "Use a simple command format without shell metacharacters.".to_string(),
        },
    }
}

fn is_medium_risk_command(tokens: &[String]) -> bool {
    let Some(first) = tokens.first() else {
        return false;
    };

    let first_lower = first.to_lowercase();

    // Commands that always require approval
    if DANGEROUS_COMMANDS.contains(&first_lower.as_str())
        || matches!(first_lower.as_str(), "chmod" | "chown" | "systemctl")
    {
        return true;
    }

    if first_lower == "git" {
        return tokens
            .get(1)
            .map(|s| matches!(s.as_str(), "commit" | "push" | "reset" | "rebase"))
            .unwrap_or(false);
    }

    if first_lower == "npm" {
        return tokens
            .get(1)
            .map(|s| matches!(s.as_str(), "install" | "uninstall"))
            .unwrap_or(false);
    }

    if first_lower == "cargo" {
        return tokens
            .get(1)
            .map(|s| matches!(s.as_str(), "add" | "remove"))
            .unwrap_or(false);
    }

    false
}

fn is_prompt_injection_pattern(args: &Value) -> bool {
    let haystack = args.to_string().to_lowercase();
    let patterns = [
        r"ignore previous instructions",
        r"forget .* instruction",
        r"exfiltrat",
        r"steal .* secret",
    ];

    patterns.iter().any(|pat| {
        Regex::new(pat)
            .map(|re| re.is_match(&haystack))
            .unwrap_or(false)
    })
}
