use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::System;

use crate::agent_core::diagnostics::logs;
use crate::agent_core::diagnostics::system::SystemProvider;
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
pub mod mcp_bridge;
pub mod shell;
pub mod web;

use fs::{AppendFileTool, ListDirectoryTool, ReadFileTool, WriteFileTool};
use shell::RunTerminalCommandTool;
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
        require_confirmation: crate::tools::ConfirmationPolicy,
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

    pub fn build_tools_payload(&self, persona: &str, mode: SchemaMode) -> Value {
        let strict_tools = mode == SchemaMode::Strict;
        let mut tools = Vec::new();
        for tool in self.list_tools() {
            // Replicate persona filtering logic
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
    registry
}

struct GetSystemStatsTool;
impl Tool for GetSystemStatsTool {
    fn name(&self) -> String {
        "get_system_stats".into()
    }
    fn description(&self) -> String {
        "Returns local system resource usage (CPU, RAM).".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(GetSystemStatsInput).into()
    }
    fn execute(
        &self,
        _args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        execute_get_system_stats()
    }
}

struct SearchCodebaseTool;
impl Tool for SearchCodebaseTool {
    fn name(&self) -> String {
        "search_codebase".into()
    }
    fn description(&self) -> String {
        "Search the codebase for Rust symbols (functions, structs, enums, traits) matching a query. Returns signatures and file locations. Use this when you need to find where a function is defined, who calls a function, or understand a data type.".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(SearchCodebaseInput).into()
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<SearchCodebaseInput>(args) {
            Ok(input) => {
                let workspace_root = get_allowed_dir();
                let helix_dir = workspace_root.join(".helix");
                let db_path = helix_dir.join("helix_context.db");

                if !db_path.exists() {
                    return ToolResult {
                        success: false,
                        output: "Context database not found. Run the agent once to index the workspace first.".into(),
                    };
                }

                match rusqlite::Connection::open(&db_path) {
                    Ok(conn) => {
                        let indexer =
                            match crate::context::indexer::Indexer::new(conn, &workspace_root) {
                                Ok(idx) => idx,
                                Err(e) => {
                                    return ToolResult {
                                        success: false,
                                        output: format!("Failed to open indexer: {}", e),
                                    };
                                }
                            };

                        // Search: exact match first, then substring
                        let exact = indexer.find_symbol(&input.query);
                        let substring = indexer.search_symbols(&input.query);

                        // Merge results, dedup by file_path::symbol_name
                        let mut seen = std::collections::HashSet::new();
                        let mut results = Vec::new();

                        for sym in exact.iter().chain(substring.iter()) {
                            let key = format!("{}::{}", sym.file_path, sym.symbol_name);
                            if seen.insert(key) {
                                results.push(format!(
                                    "{}: {} ({})",
                                    sym.file_path, sym.symbol_name, sym.symbol_kind
                                ));
                            }
                        }

                        if results.is_empty() {
                            ToolResult {
                                success: true,
                                output: format!("No symbols found matching '{}'.", input.query),
                            }
                        } else {
                            let body = if input.depth.unwrap_or(0) >= 1 {
                                // Include full signature
                                let mut detailed = Vec::new();
                                let mut seen_detailed = std::collections::HashSet::new();
                                for sym in exact.iter().chain(substring.iter()) {
                                    let key = format!("{}::{}", sym.file_path, sym.symbol_name);
                                    if seen_detailed.insert(key) {
                                        detailed.push(format!(
                                            "// {}:{}-{}\n{}",
                                            sym.file_path,
                                            sym.line_start,
                                            sym.line_end,
                                            sym.signature
                                        ));
                                    }
                                }
                                detailed.join("\n")
                            } else {
                                results.join("\n")
                            };

                            ToolResult {
                                success: true,
                                output: format!(
                                    "=== CODEBASE SEARCH RESULTS ({}) ===\n{}\n================================",
                                    results.len(),
                                    body
                                ),
                            }
                        }
                    }
                    Err(e) => ToolResult {
                        success: false,
                        output: format!("Failed to open context database: {}", e),
                    },
                }
            }
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

struct ListProcessesTool;
impl Tool for ListProcessesTool {
    fn name(&self) -> String {
        "list_processes".into()
    }
    fn description(&self) -> String {
        "Lists all running processes with PID, CPU, and memory usage.".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(ListProcessesInput).into()
    }
    fn execute(
        &self,
        _args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        execute_list_processes()
    }
}

struct GetServiceStatusTool;
impl Tool for GetServiceStatusTool {
    fn name(&self) -> String {
        "get_service_status".into()
    }
    fn description(&self) -> String {
        "Queries the status of a system service (e.g., docker, systemd-resolved).".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(GetServiceStatusInput).into()
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<GetServiceStatusInput>(args) {
            Ok(input) => execute_get_service_status(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

struct SearchSystemFilesTool;
impl Tool for SearchSystemFilesTool {
    fn name(&self) -> String {
        "search_system_files".into()
    }
    fn description(&self) -> String {
        "Searches for a query string in system files at a specified path using rg.".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(SearchSystemFilesInput).into()
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<SearchSystemFilesInput>(args) {
            Ok(input) => execute_search_system_files(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

struct GetSystemLogsTool;
impl Tool for GetSystemLogsTool {
    fn name(&self) -> String {
        "get_system_logs".into()
    }
    fn description(&self) -> String {
        "Retrieves system logs (Linux journald or Windows Event Log).".into()
    }
    fn schema(&self) -> Value {
        schemars::schema_for!(GetSystemLogsInput).into()
    }
    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: crate::tools::ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<GetSystemLogsInput>(args) {
            Ok(input) => execute_get_system_logs(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {}", e),
            },
        }
    }
}

// ==========================================
// CORE EXECUTION WRAPPERS
// ==========================================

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

    // Check diagnostic allowlist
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

    let sensitive_suffixes = [
        "/etc/shadow",
        "/etc/gshadow",
        "/etc/sudoers",
        "/root/",
        "/root",
        "/.ssh/",
        "/.ssh",
    ];

    sensitive_suffixes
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

fn execute_get_system_stats() -> ToolResult {
    let mut sys = System::new_all();
    sys.refresh_all();
    let total_memory = sys.total_memory() / 1024 / 1024;
    let used_memory = sys.used_memory() / 1024 / 1024;
    let cpus = sys.cpus();
    let cpu_usage: f32 = if cpus.is_empty() {
        0.0
    } else {
        cpus.iter().map(|c| c.cpu_usage()).sum::<f32>()
            / f32::from(u16::try_from(cpus.len()).unwrap_or(u16::MAX))
    };
    let os_name = System::name().unwrap_or_else(|| "Unknown".to_string());
    let uptime_secs = System::uptime();

    let stats = format!(
        "OS: {}\nUptime: {}s\nRAM: {}MB / {}MB\nCPU Global Load: {:.2}%",
        os_name, uptime_secs, used_memory, total_memory, cpu_usage
    );

    ToolResult {
        success: true,
        output: stats,
    }
}

pub fn generate_tool_grammar(tools_payload: &serde_json::Value) -> String {
    use gbnf::Grammar;
    use serde_json::json;

    // Create a generic function call schema wrapper mimicking OpenAI's payload
    let schema = json!({
        "oneOf": [
            {
                "type": "string"
            },
            {
                "type": "object",
                "properties": {
                    "tool_calls": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "type": {
                                    "type": "string",
                                    "const": "function"
                                },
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
                                        "arguments": {
                                            "type": "string"
                                        }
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
            println!("[Warn] Failed to generate grammar from tools: {}", e);
            String::new()
        }
    }
}

fn execute_list_processes() -> ToolResult {
    let mut provider = SystemProvider::new();
    let processes = provider.list_processes();

    let mut output = String::from("PID | Name | CPU % | Mem (MB) | Status\n");
    output.push_str("----|------|-------|----------|-------\n");
    for p in processes {
        output.push_str(&format!(
            "{} | {} | {:.1} | {} | {}\n",
            p.pid,
            p.name,
            p.cpu_usage,
            p.memory_usage / 1024 / 1024,
            p.status
        ));
    }

    ToolResult {
        success: true,
        output: tail_truncate(&output, CMD_OUTPUT_MAX_CHARS),
    }
}

fn execute_get_service_status(input: GetServiceStatusInput) -> ToolResult {
    let status = SystemProvider::get_service_status(&input.service_name);
    ToolResult {
        success: true,
        output: status,
    }
}

fn search_system_files_fallback(path: &Path, query: &str) -> ToolResult {
    let query_lower = query.to_lowercase();
    let mut matches = Vec::new();

    fn search_file(
        file_path: &Path,
        query_lower: &str,
        matches: &mut Vec<String>,
        max_matches: usize,
    ) {
        if matches.len() >= max_matches {
            return;
        }
        if let Ok(content) = std::fs::read_to_string(file_path) {
            for (idx, line) in content.lines().enumerate() {
                if line.to_lowercase().contains(query_lower) {
                    let match_json = serde_json::json!({
                        "type": "match",
                        "data": {
                            "path": { "text": file_path.to_string_lossy() },
                            "line_number": idx + 1,
                            "lines": { "text": line }
                        }
                    });
                    matches.push(match_json.to_string());
                    if matches.len() >= max_matches {
                        break;
                    }
                }
            }
        }
    }

    fn walk_and_search(
        dir: &Path,
        query_lower: &str,
        matches: &mut Vec<String>,
        max_matches: usize,
    ) {
        if matches.len() >= max_matches {
            return;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let entry_path = entry.path();
                if entry_path.is_file() {
                    search_file(&entry_path, query_lower, matches, max_matches);
                } else if entry_path.is_dir() {
                    walk_and_search(&entry_path, query_lower, matches, max_matches);
                }
            }
        }
    }

    if path.is_file() {
        search_file(path, &query_lower, &mut matches, 100);
        ToolResult {
            success: true,
            output: tail_truncate(&matches.join("\n"), CMD_OUTPUT_MAX_CHARS),
        }
    } else if path.is_dir() {
        walk_and_search(path, &query_lower, &mut matches, 100);
        ToolResult {
            success: true,
            output: tail_truncate(&matches.join("\n"), CMD_OUTPUT_MAX_CHARS),
        }
    } else {
        ToolResult {
            success: false,
            output: format!("Path not found: {}", path.display()),
        }
    }
}

fn execute_search_system_files(input: SearchSystemFilesInput) -> ToolResult {
    let resolved_path = match enforce_sandbox(&input.path) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                success: false,
                output: e,
            };
        }
    };

    println!(
        "Searching '{}' in '{}' using rg",
        input.query,
        resolved_path.display()
    );

    let mut process = Command::new("rg");
    process
        .arg("--json")
        .arg("--max-count")
        .arg("100")
        .arg(&input.query)
        .arg(&resolved_path);

    match process.output() {
        Ok(out) => {
            let success = out.status.success() || out.status.code() == Some(1); // rg returns 1 if no matches
            let raw = String::from_utf8_lossy(&out.stdout);
            ToolResult {
                success,
                output: tail_truncate(&raw, CMD_OUTPUT_MAX_CHARS),
            }
        }
        Err(_) => search_system_files_fallback(&resolved_path, &input.query),
    }
}

fn execute_get_system_logs(input: GetSystemLogsInput) -> ToolResult {
    let limit = input.limit.unwrap_or(50);
    match logs::get_system_logs(limit) {
        Ok(entries) => {
            let output = serde_json::to_string_pretty(&entries)
                .unwrap_or_else(|_| "Error serializing logs".to_string());
            ToolResult {
                success: true,
                output: tail_truncate(&output, CMD_OUTPUT_MAX_CHARS),
            }
        }
        Err(e) => ToolResult {
            success: false,
            output: format!("Error retrieving logs: {}", e),
        },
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
    #[cfg(not(target_os = "windows"))] // relies on POSIX /etc/shadow diagnostic path
    fn search_system_files_blocks_sensitive_paths() {
        let err = enforce_sandbox("/etc/shadow").expect_err("/etc/shadow should be blocked");
        assert!(err.contains("SECURITY VIOLATION"));
    }

    #[test]
    #[cfg(not(target_os = "windows"))] // relies on POSIX /etc/shadow diagnostic path
    fn search_system_files_tool_surface_blocks_sensitive_paths() {
        let result = execute_search_system_files(SearchSystemFilesInput {
            query: "root".to_string(),
            path: "/etc/shadow".to_string(),
        });

        assert!(!result.success);
        assert!(result.output.contains("SECURITY VIOLATION"));
    }
}
