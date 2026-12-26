use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};

use crate::agent_core::repair::tools::{
    PackageRepairTool, PermissionRepairTool, ServiceRepairTool,
};
pub use crate::agent_core::tool_runtime::ToolResult;
use crate::security::policy::{
    PolicyContext, blocked_command_reason, command_matches_block_pattern,
};

// ==========================================
// TOOL SCHEMAS & TYPES
// ==========================================

const CMD_OUTPUT_MAX_CHARS: usize = 8_000;

pub mod fs;
pub mod git;
pub mod mcp_bridge;
pub mod shell;
mod system;
pub mod validator;
pub mod web;

use fs::{AppendFileTool, ListDirectoryTool, ReadFileTool, WriteFileTool};
use git::{
    GitBranchFlowTool, GitCommitFlowTool, GitDiffTool, GitInspectTool, GitRemoteAndResetTool,
    GitSearchTool,
};
use shell::RunTerminalCommandTool;
use system::{
    GetServiceStatusTool, GetSystemLogsTool, GetSystemStatsTool, ListProcessesTool,
    SearchCodebaseTool, SearchSystemFilesTool,
};
use web::{WebFetchTool, WebSearchTool};

pub use fs::{AppendFileInput, ListDirectoryInput, ReadFileInput, WriteFileInput};
pub use shell::{ConfirmationPolicy, RunTerminalCommandInput};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaMode {
    Strict,
    Standard,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
pub struct GetSystemStatsInput {
    pub dummy: Option<String>,
}

/// Input schema for the `search_codebase` symbol lookup tool.
#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
pub struct SearchCodebaseInput {
    pub query: String,
    #[serde(default)]
    pub depth: Option<u8>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
pub struct ListProcessesInput {
    pub dummy: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GetServiceStatusInput {
    pub service_name: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
pub struct GetSystemLogsInput {
    pub limit: Option<usize>,
}

#[derive(Serialize, Deserialize, JsonSchema, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SearchSystemFilesInput {
    pub query: String,
    pub path: String,
}

// ==========================================

pub trait Tool: Send + Sync {
    fn name(&self) -> String;
    fn description(&self) -> String;
    fn schema(&self) -> Value;
    fn execute(
        &self,
        args: Value,
        dangerous_commands: &[String],
        require_confirmation: ConfirmationPolicy,
        policy_context: &PolicyContext,
    ) -> ToolResult;
    fn is_transactional(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub struct ToolRegistry {
    tools: HashMap<String, Box<dyn Tool>>,
}

impl std::fmt::Debug for ToolRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolRegistry")
            .field("tool_count", &self.tools.len())
            .finish()
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: HashMap::new(),
        }
    }

    pub fn register(&mut self, tool: Box<dyn Tool>) {
        self.tools.insert(tool.name(), tool);
    }

    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.tools.get(name).map(|b| b.as_ref())
    }

    pub fn list_tools(&self) -> Vec<&dyn Tool> {
        self.tools.values().map(|b| b.as_ref()).collect()
    }

    /// Build the compact `<= 10` local-LLM active tool payload:
    /// core file read/write (`read_file`, `write_file`) + 6 Git tools + 2 Web tools.
    pub fn build_compact_local_tools_payload(&self, mode: SchemaMode) -> Value {
        const ACTIVE_LOCAL_TOOLS: &[&str] = &[
            "read_file",
            "write_file",
            "git_inspect",
            "git_diff",
            "git_search",
            "git_commit_flow",
            "git_branch_flow",
            "git_remote_and_reset",
            "web_search",
            "web_fetch",
        ];
        let strict_tools = mode == SchemaMode::Strict;
        let mut tools = Vec::with_capacity(ACTIVE_LOCAL_TOOLS.len());
        for name in ACTIVE_LOCAL_TOOLS {
            if let Some(tool) = self.get(name) {
                tools.push(json!({
                    "type": "function",
                    "function": {
                        "name": tool.name(),
                        "description": tool.description(),
                        "strict": if strict_tools { Some(true) } else { None },
                        "parameters": tool.schema(),
                    }
                }));
            }
        }
        json!(tools)
    }

    pub fn build_tools_payload(&self, persona: &str, mode: SchemaMode) -> Value {
        let strict_tools = mode == SchemaMode::Strict;
        let mut tools = Vec::new();
        for tool in self.list_tools() {
            let name = tool.name();
            if (name == "write_file" || name == "append_file")
                && !(persona == "os_assistant" || persona == "coder")
            {
                continue;
            }
            if (name == "run_terminal_command"
                || name == "service_repair"
                || name == "package_repair"
                || name == "permission_repair")
                && persona != "os_assistant"
            {
                continue;
            }
            tools.push(json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": tool.description(),
                    "strict": if strict_tools { Some(true) } else { None },
                    "parameters": tool.schema(),
                }
            }));
        }
        json!(tools)
    }
}

pub fn create_default_registry() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    registry.register(Box::new(RunTerminalCommandTool));
    registry.register(Box::new(ReadFileTool));
    registry.register(Box::new(WriteFileTool));
    registry.register(Box::new(AppendFileTool));
    registry.register(Box::new(ListDirectoryTool));
    registry.register(Box::new(GetSystemStatsTool));
    registry.register(Box::new(SearchCodebaseTool));
    registry.register(Box::new(ListProcessesTool));
    registry.register(Box::new(GetServiceStatusTool));
    registry.register(Box::new(SearchSystemFilesTool));
    registry.register(Box::new(GetSystemLogsTool));
    registry.register(Box::new(ServiceRepairTool));
    registry.register(Box::new(PackageRepairTool));
    registry.register(Box::new(PermissionRepairTool));
    registry.register(Box::new(WebSearchTool));
    registry.register(Box::new(WebFetchTool));
    registry.register(Box::new(GitInspectTool));
    registry.register(Box::new(GitDiffTool));
    registry.register(Box::new(GitSearchTool));
    registry.register(Box::new(GitCommitFlowTool));
    registry.register(Box::new(GitBranchFlowTool));
    registry.register(Box::new(GitRemoteAndResetTool));
    registry
}

pub fn get_allowed_dir() -> PathBuf {
    let current_dir = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if current_dir.file_name().and_then(|n| n.to_str()) == Some("agent-rs") {
        current_dir.parent().unwrap_or(&current_dir).to_path_buf()
    } else {
        current_dir
    }
}

const DIAGNOSTIC_PATH_ALLOWLIST: &[&str] = &[
    "/etc",
    "/var/log",
    "/proc",
    "/sys",
    "/run",
    "/Library/Logs",
    "/var/db/diagnostics",
];

fn enforce_sandbox(target_path: &str) -> Result<PathBuf, String> {
    let allowed_dir = std::fs::canonicalize(get_allowed_dir())
        .map_err(|_| "Could not canonicalize allowed directory".to_string())?;
    let path = Path::new(target_path);

    let resolved = if path.exists() {
        std::fs::canonicalize(path).map_err(|e| e.to_string())?
    } else {
        let parent = path.parent().unwrap_or(Path::new(""));
        let resolved_parent = if parent.as_os_str().is_empty() {
            std::fs::canonicalize(Path::new(".")).map_err(|e| e.to_string())?
        } else {
            std::fs::canonicalize(parent).map_err(|e| e.to_string())?
        };
        resolved_parent.join(path.file_name().unwrap_or_default())
    };

    if resolved.starts_with(&allowed_dir) {
        return Ok(resolved);
    }

    for allowed_prefix in DIAGNOSTIC_PATH_ALLOWLIST {
        let allowed_path = Path::new(allowed_prefix);
        if resolved.starts_with(allowed_path) {
            if is_sensitive_diagnostic_path(&resolved) {
                break;
            }
            return Ok(resolved);
        }
    }

    Err(format!(
        "SECURITY VIOLATION: Path '{}' is outside the strictly allowed directory '{}' and diagnostic allowlist. Refusing to execute.",
        resolved.display(),
        allowed_dir.display()
    ))
}

fn is_sensitive_diagnostic_path(path: &Path) -> bool {
    let Some(path_str) = path.to_str() else {
        return false;
    };
    const SENSITIVE: &[&str] = &[
        "/etc/shadow",
        "/etc/gshadow",
        "/etc/sudoers",
        "/root/",
        "/root",
        "/.ssh/",
        "/.ssh",
    ];
    SENSITIVE
        .iter()
        .any(|needle| path_str == *needle || path_str.contains(needle))
}

fn tail_truncate(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    let start = chars.len() - max_chars;
    format!(
        "[Rust Orchestrator] Output truncated — showing last {max_chars} chars of {} total.\n...\n{}",
        chars.len(),
        chars[start..].iter().collect::<String>()
    )
}

pub fn generate_tool_grammar(tools_payload: &Value) -> String {
    use gbnf::Grammar;

    let schema = json!({
        "oneOf": [
            { "type": "string" },
            {
                "type": "object",
                "properties": {
                    "tool_calls": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "type": { "type": "string", "const": "function" },
                                "function": {
                                    "type": "object",
                                    "properties": {
                                        "name": {
                                            "type": "string",
                                            "enum": tools_payload.as_array()
                                                .unwrap_or(&vec![])
                                                .iter()
                                                .filter_map(|t| t.pointer("/function/name").and_then(|n| n.as_str()))
                                                .collect::<Vec<&str>>()
                                        },
                                        "arguments": { "type": "string" }
                                    },
                                    "required": ["name", "arguments"]
                                }
                            },
                            "required": ["type", "function"]
                        }
                    }
                },
                "required": ["tool_calls"]
            }
        ]
    });

    match Grammar::from_json_schema_value(&schema) {
        Ok(grammar) => grammar.to_string(),
        Err(e) => {
            println!("[Warn] Failed to generate grammar from tools: {e}");
            String::new()
        }
    }
}

#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    use super::*;

    #[test]
    fn search_system_files_allows_benign_diagnostic_paths() {
        let resolved = enforce_sandbox("/etc/hostname").expect("/etc/hostname should be allowed");
        assert!(resolved.starts_with("/etc"));
    }

    #[test]
    fn search_system_files_blocks_sensitive_paths() {
        let err = enforce_sandbox("/etc/shadow").expect_err("/etc/shadow should be blocked");
        assert!(err.contains("SECURITY VIOLATION"));
    }

    #[test]
    fn search_system_files_tool_surface_blocks_sensitive_paths() {
        let result = system::execute_search_system_files(SearchSystemFilesInput {
            query: "root".to_string(),
            path: "/etc/shadow".to_string(),
        });
        assert!(!result.success);
        assert!(result.output.contains("SECURITY VIOLATION"));
    }
}
