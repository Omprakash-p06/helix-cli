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
