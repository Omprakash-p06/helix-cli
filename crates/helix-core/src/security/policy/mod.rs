//! Security policy: permission tiers, command validation, and risk gates.

mod commands;
mod evaluation;

use commands::*;
pub use commands::{blocked_command_reason, command_matches_block_pattern};
pub use evaluation::{
    evaluate_command_risk, evaluate_tool_call, tier_allows_tool, tool_risk_level,
};

use std::fmt;
use std::path::{Path, PathBuf};

use path_security::validate_path;
use serde::{Deserialize, Serialize};
use shell_sanitize::{Sanitizer, ShellArg};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum PermissionTier {
    ReadOnly,
    #[default]
    WorkspaceWrite,
    FullExec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustLevel {
    Safe,
    Auto,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

impl PermissionTier {
    pub fn from_config_value(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "read_only" => Some(Self::ReadOnly),
            "workspace_write" => Some(Self::WorkspaceWrite),
            "full_exec" => Some(Self::FullExec),
            _ => None,
        }
    }
}

impl TrustLevel {
    pub fn from_permission_tier(tier: PermissionTier) -> Self {
        match tier {
            PermissionTier::ReadOnly => Self::Safe,
            PermissionTier::WorkspaceWrite => Self::Auto,
            PermissionTier::FullExec => Self::Full,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Safe => "Safe",
            Self::Auto => "Auto",
            Self::Full => "Full",
        }
    }

    pub fn requires_approval(&self, risk_level: &RiskLevel) -> bool {
        match (self, risk_level) {
            (Self::Safe, RiskLevel::Low) => false,
            (Self::Safe, _) => true,
            (Self::Auto, RiskLevel::High | RiskLevel::Critical) => true,
            (Self::Auto, RiskLevel::Low | RiskLevel::Medium) => false,
            (Self::Full, _) => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PolicyContext {
    pub permission_tier: PermissionTier,
    pub trust_level: TrustLevel,
    pub exec_mode: String,
    pub workspace_root: PathBuf,
    pub sandbox_interpreters: bool,
}

impl PolicyContext {
    /// True only when policy explicitly enables protected-branch force-push override.
    pub fn allows_protected_force_push(&self) -> bool {
        self.permission_tier == PermissionTier::FullExec
            && self.exec_mode == "allow_protected_force_push"
    }
}

impl Default for PolicyContext {
    fn default() -> Self {
        Self {
            permission_tier: PermissionTier::WorkspaceWrite,
            trust_level: TrustLevel::Auto,
            exec_mode: "agentic".to_string(),
            workspace_root: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            sandbox_interpreters: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow,
    RequireApproval {
        reason_code: String,
        message: String,
    },
    Deny {
        reason_code: String,
        message: String,
        remediation: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityError {
    EmptyCommand,
    ParseError(String),
    MetacharacterBlocked(String),
    DangerousCommand(String),
    CommandNotAllowlisted(String),
    PathTraversal {
        original: String,
        normalized: String,
    },
    Sanitization(String),
}

impl fmt::Display for SecurityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyCommand => write!(f, "command is empty"),
            Self::ParseError(err) => write!(f, "failed to parse command: {err}"),
            Self::MetacharacterBlocked(token) => {
                write!(f, "shell metacharacter blocked by policy: {token}")
            }
            Self::DangerousCommand(cmd) => write!(f, "dangerous command blocked: {cmd}"),
            Self::CommandNotAllowlisted(cmd) => write!(f, "command not allowlisted: {cmd}"),
            Self::PathTraversal {
                original,
                normalized,
            } => write!(
                f,
                "path escapes workspace: original={original}, normalized={normalized}"
            ),
            Self::Sanitization(err) => write!(f, "argument sanitization failed: {err}"),
        }
    }
}

impl std::error::Error for SecurityError {}

pub struct PolicyEngine {
    workspace_root: PathBuf,
    sanitizer: Sanitizer<ShellArg>,
}

impl std::fmt::Debug for PolicyEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PolicyEngine")
            .field("workspace_root", &self.workspace_root)
            .finish_non_exhaustive()
    }
}

impl PolicyEngine {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            workspace_root,
            sanitizer: Sanitizer::builder().build(),
        }
    }

    pub fn validate_command(&self, input: &str) -> Result<Vec<String>, SecurityError> {
        let raw = input.trim();
        if raw.is_empty() {
            return Err(SecurityError::EmptyCommand);
        }

        block_metacharacters(raw)?;

        let tokens =
            shell_words::split(raw).map_err(|err| SecurityError::ParseError(err.to_string()))?;

        let Some(command) = tokens.first() else {
            return Err(SecurityError::EmptyCommand);
        };

        let command = command.to_lowercase();
        if let Some(reason) = blocked_command_reason(raw) {
            return Err(SecurityError::DangerousCommand(reason.to_string()));
        }

        if !ALLOWLIST.contains(&command.as_str()) && !DANGEROUS_COMMANDS.contains(&command.as_str())
        {
            return Err(SecurityError::CommandNotAllowlisted(command));
        }

        let mut normalized = Vec::with_capacity(tokens.len());
        normalized.push(tokens[0].clone());

        for token in tokens.iter().skip(1) {
            let sanitized = sanitize_arg(&self.sanitizer, token)?;
            let normalized_token = self.normalize_token(token, sanitized.as_ref())?;
            normalized.push(normalized_token);
        }

        Ok(normalized)
    }

    fn normalize_token(&self, original: &str, sanitized: &str) -> Result<String, SecurityError> {
        if !looks_like_path(sanitized) {
            return Ok(sanitized.to_string());
        }

        let workspace_root = soft_canonicalize::soft_canonicalize(&self.workspace_root)
            .map_err(|err| SecurityError::Sanitization(err.to_string()))?;

        let candidate = if Path::new(sanitized).is_absolute() {
            PathBuf::from(sanitized)
        } else {
            workspace_root.join(sanitized)
        };

        let candidate = soft_canonicalize::soft_canonicalize(&candidate)
            .map_err(|err| SecurityError::Sanitization(err.to_string()))?;

        if candidate.starts_with(&workspace_root) {
            return Ok(candidate.display().to_string());
        }

        // Check against diagnostic allowlist
        for allowed_prefix in DIAGNOSTIC_PATH_ALLOWLIST {
            let allowed_path = Path::new(allowed_prefix);
            if candidate.starts_with(allowed_path) {
                return Ok(candidate.display().to_string());
            }
        }

        let relative_input = candidate
            .strip_prefix(&workspace_root)
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(sanitized));

        let validated = validate_path(&relative_input, &workspace_root).map_err(|_| {
            SecurityError::PathTraversal {
                original: original.to_string(),
                normalized: candidate.display().to_string(),
            }
        })?;

        Ok(validated.display().to_string())
    }
}

pub fn validate_command(input: &str, workspace_root: &Path) -> Result<Vec<String>, SecurityError> {
    PolicyEngine::new(workspace_root.to_path_buf()).validate_command(input)
}

#[cfg(test)]
mod tests;
