//! §9: the runtime probe must flag malformed tool-call JSON as `Degraded`.
//!
//! A loopback mock server stands in for `:10100/v1/chat/completions`, so this
//! test never touches the network or a real model.

use helix_core::runtime::probe::{ToolCalling, verify_tool_calling};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[expect(
    clippy::expect_used,
    reason = "Loopback mock server setup cannot proceed without a bound socket"
)]
async fn spawn_mock(body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock runtime");
    let addr = listener.local_addr().expect("mock address");

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = [0_u8; 8192];
            let _ = socket.read(&mut buffer).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });

    format!("http://{addr}")
}

#[tokio::test]
async fn malformed_tool_json_is_degraded() {
    let body = r#"{"choices":[{"message":{"tool_calls":[{"function":{"name":"get_disk_usage","arguments":"{not-json"}}]}}],"usage":{"prompt_tokens":12,"completion_tokens":6}}"#;
    let endpoint = spawn_mock(body).await;

    let report = verify_tool_calling(&endpoint, "mock-model")
        .await
        .expect("probe completes");

    assert_eq!(report.tool_calling, ToolCalling::Degraded);
    assert!(
        report
            .detail
            .unwrap_or_default()
            .contains("malformed tool arguments"),
        "detail should explain the parse failure"
    );
}

#[tokio::test]
async fn valid_tool_json_is_verified() {
    let body = r#"{"choices":[{"message":{"tool_calls":[{"function":{"name":"get_disk_usage","arguments":"{\"path\":\"/\"}"}}]}}],"usage":{"prompt_tokens":12,"completion_tokens":9}}"#;
    let endpoint = spawn_mock(body).await;

    let report = verify_tool_calling(&endpoint, "mock-model")
        .await
        .expect("probe completes");

    assert_eq!(report.tool_calling, ToolCalling::Verified);
    assert!(report.detail.is_none());
}
