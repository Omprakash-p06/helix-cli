mod support;
use helix_core::runtime::{ToolCalling, verify_tool_calling};

#[tokio::test]
async fn malformed_tool_arguments_degrade() -> anyhow::Result<()> {
    let mut tasks = tokio::task::JoinSet::new();
    let base=support::serve(&mut tasks,b"POST /v1/chat/completions",r#"{"choices":[{"message":{"tool_calls":[{"function":{"name":"get_disk_usage","arguments":"{"}}]}}]}"#).await?;
    let report = verify_tool_calling(&base, "local").await?;
    assert_eq!(report.tool_calling, ToolCalling::Degraded);
    while let Some(result) = tasks.join_next().await {
        result??;
    }
    Ok(())
}

#[tokio::test]
async fn oktin_requires_identified_loopback_gateway() -> anyhow::Result<()> {
    use helix_core::runtime::oktin::healthy;
    let mut tasks = tokio::task::JoinSet::new();
    for (body, expected) in [
        (r#"{"service":"oktin-edge","status":"ok"}"#, true),
        (r#"{"status":"ok"}"#, false),
    ] {
        let url = support::serve(&mut tasks, b"GET /health", body).await?;
        assert_eq!(
            healthy(url.trim_start_matches("http://").parse()?).await,
            expected
        );
    }
    assert!(!healthy("192.0.2.1:80".parse()?).await);
    while let Some(result) = tasks.join_next().await {
        result??;
    }
    Ok(())
}

#[test]
fn captures_streaming_and_non_streaming_reasoning_content() {
    use helix_core::runtime::magnitude::{ChatStreamEvent, parse_chat_payload};

    let mut streamed = Vec::new();
    parse_chat_payload(
        r#"{"choices":[{"delta":{"reasoning_content":"step 1","content":"answer"}}]}"#,
        &mut streamed,
    );
    assert_eq!(
        streamed,
        vec![
            ChatStreamEvent::Reasoning("step 1".to_string()),
            ChatStreamEvent::Content("answer".to_string()),
        ]
    );

    let mut non_streamed = Vec::new();
    parse_chat_payload(
        r#"{"choices":[{"message":{"reasoning_content":"deep thought","content":"final"}}]}"#,
        &mut non_streamed,
    );
    assert_eq!(
        non_streamed,
        vec![
            ChatStreamEvent::Reasoning("deep thought".to_string()),
            ChatStreamEvent::Content("final".to_string()),
        ]
    );
}
