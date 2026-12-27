//! `helix-agent mcp-serve` stdio JSON-RPC 2.0 server command.

use anyhow::Result;
use helix_core::mcp::{AllowMutating, McpServer, McpServerConfig, serve_stdio};
use helix_core::model_hub::catalog::data_dir;
use tokio::io::BufReader;

use crate::cli_parity_args::McpServeArgs;

/// Run the stdio MCP server, writing strictly valid JSON-RPC frames to stdout
/// and all diagnostics to stderr.
pub async fn run(args: McpServeArgs) -> Result<()> {
    let allow_mutating = if args.allow_mutating {
        AllowMutating::Allowed
    } else {
        AllowMutating::Denied
    };
    let server = McpServer::new(McpServerConfig {
        allow_mutating,
        audit_db_path: Some(data_dir().join("mcp_audit.db")),
    });
    eprintln!(
        "[helix-mcp] stdio server ready (mutating_git={})",
        if args.allow_mutating {
            "allowed"
        } else {
            "denied"
        }
    );
    let reader = BufReader::new(tokio::io::stdin());
    let writer = tokio::io::stdout();
    serve_stdio(&server, reader, writer).await
}
