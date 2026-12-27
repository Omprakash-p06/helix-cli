//! Minimal stdio JSON-RPC 2.0 MCP server exposing Helix repo, web, and Git tools.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::agent_core::tool_runtime::{ToolRequest, ToolRuntime};
use crate::audit::AuditStore;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, ToolRegistry, create_default_registry};

/// Whether mutating Git tools are permitted by the stdio MCP server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowMutating {
    Denied,
    Allowed,
}

/// Configuration for [`McpServer`].
#[derive(Debug, Clone)]
pub struct McpServerConfig {
    pub allow_mutating: AllowMutating,
    pub audit_db_path: Option<PathBuf>,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            allow_mutating: AllowMutating::Denied,
            audit_db_path: None,
        }
    }
}

/// Exact set of existing `helix-core` tools exposed via `helix-agent mcp-serve`.
pub const MCP_EXPOSED_TOOLS: &[&str] = &[
    "read_file",
    "list_directory",
    "web_search",
    "web_fetch",
    "git_inspect",
    "git_diff",
    "git_search",
    "git_commit_flow",
    "git_branch_flow",
    "git_remote_and_reset",
];

const MUTATING_TOOLS: &[&str] = &["git_commit_flow", "git_branch_flow", "git_remote_and_reset"];

/// Headless stdio MCP JSON-RPC 2.0 server backed by `helix-core`'s [`ToolRuntime`].
#[derive(Debug)]
pub struct McpServer {
    registry: Arc<ToolRegistry>,
    tool_runtime: ToolRuntime,
    audit_store: Option<Arc<AuditStore>>,
    allow_mutating: AllowMutating,
}

impl McpServer {
    /// Construct a new [`McpServer`] wired to the default tool registry and optional audit log.
    pub fn new(cfg: McpServerConfig) -> Self {
        let audit_store = cfg.audit_db_path.as_deref().and_then(|p| {
            match AuditStore::new(p.display().to_string()) {
                Ok(store) => Some(Arc::new(store)),
                Err(err) => {
                    eprintln!("[mcp-serve] Audit store unavailable: {err}");
                    None
                }
            }
        });
        Self {
            registry: Arc::new(create_default_registry()),
            tool_runtime: ToolRuntime::new(None, None),
            audit_store,
            allow_mutating: cfg.allow_mutating,
        }
    }

    /// Process one line-delimited JSON-RPC 2.0 request frame. Returns `None` for notifications.
    pub async fn handle_line(&self, line: &str) -> Option<Value> {
        let without_bom = line.strip_prefix('\u{FEFF}').unwrap_or(line);
        let trimmed = without_bom.trim();
        if trimmed.is_empty() {
            return None;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                return Some(jsonrpc_error(
                    Value::Null,
                    -32700,
                    &format!("Parse error: {err}"),
                ));
            }
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        if method == "notifications/initialized" || id.is_none() {
            return None;
        }
        let req_id = id.unwrap_or(Value::Null);

        match method {
            "initialize" => Some(jsonrpc_ok(
                req_id,
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "helix-mcp",
                        "version": env!("CARGO_PKG_VERSION"),
                    }
                }),
            )),
            "ping" => Some(jsonrpc_ok(req_id, json!({}))),
            "tools/list" => Some(jsonrpc_ok(req_id, json!({ "tools": self.list_tools() }))),
            "tools/call" => Some(self.call_tool(req_id, &params).await),
            other => Some(jsonrpc_error(
                req_id,
                -32601,
                &format!("Method not found: {other}"),
            )),
        }
    }

    fn list_tools(&self) -> Vec<Value> {
        let mut out = Vec::with_capacity(MCP_EXPOSED_TOOLS.len());
        for &name in MCP_EXPOSED_TOOLS {
            if let Some(tool) = self.registry.get(name) {
                let mut desc = tool.description();
                if MUTATING_TOOLS.contains(&name) && self.allow_mutating == AllowMutating::Denied {
                    desc.push_str(" [policy-denied without --allow-mutating]");
                }
                out.push(json!({
                    "name": tool.name(),
                    "description": desc,
                    "inputSchema": tool.schema(),
                }));
            }
        }
        out
    }

    async fn call_tool(&self, req_id: Value, params: &Value) -> Value {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return jsonrpc_error(req_id, -32602, "Missing required param `name`");
        };
        if !MCP_EXPOSED_TOOLS.contains(&name) {
            return jsonrpc_error(req_id, -32602, &format!("Tool not exposed by MCP: {name}"));
        }
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        if MUTATING_TOOLS.contains(&name) && self.allow_mutating == AllowMutating::Denied {
            let msg = format!(
                "Policy denied: mutating tool '{name}' is blocked by default in MCP server mode; restart `helix-agent mcp-serve --allow-mutating` to enable."
            );
            return jsonrpc_ok(
                req_id,
                json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": msg }],
                }),
            );
        }

        let tool_req = ToolRequest {
            call_id: format!("mcp-{req_id}"),
            name: name.to_string(),
            arguments,
            confidence: 1.0,
        };
        let (_, result, _) = self
            .tool_runtime
            .execute(
                tool_req,
                Vec::new(),
                ConfirmationPolicy::Bypassed,
                PolicyContext::default(),
                self.audit_store.clone(),
                "mcp-serve".to_string(),
                Arc::clone(&self.registry),
                None,
            )
            .await;

        jsonrpc_ok(
            req_id,
            json!({
                "isError": !result.success,
                "content": [{ "type": "text", "text": result.output }],
            }),
        )
    }
}

/// Serve line-delimited JSON-RPC 2.0 frames over any async `reader`/`writer` pair.
pub async fn serve_stdio<R, W>(server: &McpServer, mut reader: R, mut writer: W) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        if let Some(resp) = server.handle_line(&line).await {
            let mut frame = serde_json::to_string(&resp)?;
            frame.push('\n');
            writer.write_all(frame.as_bytes()).await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}
