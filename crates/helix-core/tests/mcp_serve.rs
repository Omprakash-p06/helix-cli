//! Pipe integration test for `helix mcp-serve` stdio JSON-RPC 2.0 protocol and fail-closed safety.

use helix_core::mcp::{AllowMutating, McpServer, McpServerConfig, serve_stdio};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};

#[tokio::test]
async fn mcp_stdio_initialize_list_git_inspect_and_fail_closed_mutation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = McpServer::new(McpServerConfig {
        allow_mutating: AllowMutating::Denied,
        audit_db_path: Some(dir.path().join("mcp_audit.db")),
    });

    let (mut client_in, server_in) = tokio::io::duplex(16 * 1024);
    let (server_out, mut client_out) = tokio::io::duplex(32 * 1024);

    let srv_task =
        tokio::spawn(
            async move { serve_stdio(&server, BufReader::new(server_in), server_out).await },
        );

    let frames = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "git_inspect", "arguments": { "action": "status" } }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "git_commit_flow",
                "arguments": { "action": "commit", "message": "should be denied" }
            }
        }),
    ];

    for frame in &frames {
        let mut line = serde_json::to_string(frame).expect("serialize");
        line.push('\n');
        client_in.write_all(line.as_bytes()).await.expect("write");
    }
    drop(client_in);

    let mut raw_out = String::new();
    client_out.read_to_string(&mut raw_out).await.expect("read");
    srv_task.await.expect("join").expect("serve_stdio");

    let responses: Vec<Value> = raw_out
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("stdout must be strictly valid JSON-RPC"))
        .collect();
    // Notification produces no frame -> 5 responses for ids 1..=5.
    assert_eq!(responses.len(), 5);
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "helix-mcp");

    assert_eq!(responses[1]["id"], 2);
    assert_eq!(responses[1]["result"], json!({}));

    assert_eq!(responses[2]["id"], 3);
    let tools = responses[2]["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert!(tools.iter().any(|t| t["name"] == "git_inspect"));
    assert!(tools.iter().any(|t| t["name"] == "web_search"));
    assert!(tools.iter().any(|t| t["name"] == "read_file"));

    assert_eq!(responses[3]["id"], 4);
    assert_eq!(responses[3]["result"]["isError"], false);

    assert_eq!(responses[4]["id"], 5);
    assert_eq!(responses[4]["result"]["isError"], true);
    let err_text = responses[4]["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(err_text.contains("--allow-mutating"));
}

#[tokio::test]
async fn mcp_stdio_strips_utf8_bom_and_skips_blank_lines() {
    let server = McpServer::new(McpServerConfig::default());
    let (mut client_in, server_in) = tokio::io::duplex(4096);
    let (server_out, mut client_out) = tokio::io::duplex(8192);

    let srv_task =
        tokio::spawn(
            async move { serve_stdio(&server, BufReader::new(server_in), server_out).await },
        );

    // Simulate PowerShell UTF-8 BOM + CRLF + keepalive blank lines.
    let raw = "\u{FEFF}{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\r\n\r\n   \r\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\r\n";
    client_in.write_all(raw.as_bytes()).await.expect("write");
    drop(client_in);

    let mut raw_out = String::new();
    client_out.read_to_string(&mut raw_out).await.expect("read");
    srv_task.await.expect("join").expect("serve_stdio");

    let responses: Vec<Value> = raw_out
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("valid json-rpc"))
        .collect();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0]["id"], 1);
    assert!(responses[0].get("error").is_none());
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "helix-mcp");
    assert_eq!(responses[1]["id"], 2);
    assert_eq!(responses[1]["result"], json!({}));
}
