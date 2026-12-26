//! System diagnostics and codebase search tools extracted from `tools/mod.rs`.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use sysinfo::System;

use crate::agent_core::diagnostics::logs;
use crate::agent_core::diagnostics::system::SystemProvider;
use crate::security::policy::PolicyContext;

use super::{
    CMD_OUTPUT_MAX_CHARS, ConfirmationPolicy, GetServiceStatusInput, GetSystemLogsInput,
    GetSystemStatsInput, ListProcessesInput, SearchCodebaseInput, SearchSystemFilesInput, Tool,
    ToolResult, enforce_sandbox, get_allowed_dir, tail_truncate,
};

pub(super) struct GetSystemStatsTool;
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
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        execute_get_system_stats()
    }
}

pub(super) struct SearchCodebaseTool;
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
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<SearchCodebaseInput>(args) {
            Ok(input) => {
                let workspace_root = get_allowed_dir();
                let db_path = workspace_root.join(".helix").join("helix_context.db");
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
                                        output: format!("Failed to open indexer: {e}"),
                                    };
                                }
                            };
                        let exact = indexer.find_symbol(&input.query);
                        let substring = indexer.search_symbols(&input.query);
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
                        output: format!("Failed to open context database: {e}"),
                    },
                }
            }
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {e}"),
            },
        }
    }
}

pub(super) struct ListProcessesTool;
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
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        execute_list_processes()
    }
}

pub(super) struct GetServiceStatusTool;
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
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<GetServiceStatusInput>(args) {
            Ok(input) => ToolResult {
                success: true,
                output: SystemProvider::get_service_status(&input.service_name),
            },
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {e}"),
            },
        }
    }
}

pub(super) struct SearchSystemFilesTool;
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
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<SearchSystemFilesInput>(args) {
            Ok(input) => execute_search_system_files(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {e}"),
            },
        }
    }
}

pub(super) struct GetSystemLogsTool;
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
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        match serde_json::from_value::<GetSystemLogsInput>(args) {
            Ok(input) => execute_get_system_logs(input),
            Err(e) => ToolResult {
                success: false,
                output: format!("Schema error: {e}"),
            },
        }
    }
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
    ToolResult {
        success: true,
        output: format!(
            "OS: {os_name}\nUptime: {uptime_secs}s\nRAM: {used_memory}MB / {total_memory}MB\nCPU Global Load: {cpu_usage:.2}%"
        ),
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

fn search_system_files_fallback(path: &Path, query: &str) -> ToolResult {
    let query_lower = query.to_lowercase();
    let mut matches = Vec::new();
    fn search_file(file_path: &Path, query_lower: &str, matches: &mut Vec<String>, max: usize) {
        if matches.len() >= max {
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
                    if matches.len() >= max {
                        break;
                    }
                }
            }
        }
    }
    fn walk(dir: &Path, query_lower: &str, matches: &mut Vec<String>, max: usize) {
        if matches.len() >= max {
            return;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    search_file(&p, query_lower, matches, max);
                } else if p.is_dir() {
                    walk(&p, query_lower, matches, max);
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
        walk(path, &query_lower, &mut matches, 100);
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

pub(super) fn execute_search_system_files(input: SearchSystemFilesInput) -> ToolResult {
    let resolved_path = match enforce_sandbox(&input.path) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                success: false,
                output: e,
            };
        }
    };
    let mut process = Command::new("rg");
    process
        .arg("--json")
        .arg("--max-count")
        .arg("100")
        .arg(&input.query)
        .arg(&resolved_path);
    match process.output() {
        Ok(out) => {
            let success = out.status.success() || out.status.code() == Some(1);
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
            output: format!("Error retrieving logs: {e}"),
        },
    }
}
