use crate::ChatMessage;
use crate::ChatResponse;
use crate::network::CheckedRequest;
use reqwest::Client as HttpClient;
use serde_json::json;

/// Checks if conversation messages exceed the context compaction threshold (70%),
/// and if so, sends a summarization request to condense the early conversation history.
///
/// `context_size` is sourced from `app_config.context_size` (updated via `probe_backend_capabilities`).
///
/// Returns `Some(new_messages)` if compaction succeeded, or `None` if compaction was
/// not needed or the summarization request failed.
pub async fn compact_conversation_if_needed(
    messages: &[ChatMessage],
    client: &HttpClient,
    endpoint_url: &str,
    model_name: &str,
    context_size: usize,
    current_tokens: usize,
) -> Option<Vec<ChatMessage>> {
    let threshold = context_size.saturating_mul(70) / 100;

    if current_tokens <= threshold || messages.len() <= 5 {
        return None;
    }

    let mid_point = 1 + ((messages.len() - 1).saturating_mul(60) / 100);
    let mut compaction_messages = vec![messages[0].clone()];
    compaction_messages.extend_from_slice(&messages[1..mid_point]);
    compaction_messages.push(ChatMessage {
        role: "user".to_string(),
        content: Some(
            "SYSTEM DIRECTIVE: Summarize the previous conversation compactly, preserving all factual data, file paths, logic, and decisions. Reply ONLY with the summary paragraph. Do not use tools."
                .to_string(),
        ),
        tool_calls: None,
        tool_call_id: None,
        name: None,
    });

    let compaction_body = json!({
        "model": model_name,
        "messages": compaction_messages,
        "temperature": 0.1
    });

    let res = client
        .post(endpoint_url)
        .json(&compaction_body)
        .send_checked()
        .await
        .ok()?;
    let text = res.text().await.ok()?;
    let parsed = serde_json::from_str::<ChatResponse>(&text).ok()?;

    // SAFE GUARD: Never panic if choices is empty
    let summary = parsed
        .choices
        .first()
        .and_then(|c| c.message.content.as_ref())?;

    let mut new_messages = vec![messages[0].clone()];
    new_messages.push(ChatMessage {
        role: "assistant".to_string(),
        content: Some(format!("[Internal Working Memory Summary]\n{}", summary)),
        tool_calls: None,
        tool_call_id: None,
        name: None,
    });
    new_messages.extend_from_slice(&messages[mid_point..]);

    Some(new_messages)
}
