//! Streaming and message-composition helpers shared by both chat front-ends.

use helix_core::network::CheckedRequest;
use std::collections::HashMap;

use helix_core::ChatMessage;
use reqwest::Client;
use serde_json::{Value, json};

use helix_core::runtime::client::{
    ExecutionMode, extract_stream_tool_calls, extract_visible_stream_choice_text,
    format_visible_output,
};

/// Placeholder entry used while a streamed tool call is still being assembled.
fn empty_tool_call() -> Value {
    json!({
        "id": "",
        "type": "function",
        "function": { "name": "", "arguments": "" }
    })
}

/// Merge one streamed `tool_calls[]` delta into the accumulating map.
pub(crate) fn merge_tool_call_delta(map: &mut HashMap<usize, Value>, tc: &Value) {
    let Some(index) = tc.get("index").and_then(Value::as_u64) else {
        return;
    };
    let Ok(idx) = usize::try_from(index) else {
        return;
    };

    let entry = map.entry(idx).or_insert_with(empty_tool_call);
    if let Some(id) = tc.get("id").and_then(Value::as_str) {
        entry["id"] = json!(id);
    }
    let Some(func) = tc.get("function") else {
        return;
    };
    if let Some(name) = func.get("name").and_then(Value::as_str) {
        let current = entry["function"]["name"].as_str().unwrap_or("");
        entry["function"]["name"] = json!(format!("{current}{name}"));
    }
    if let Some(args) = func.get("arguments").and_then(Value::as_str) {
        let current = entry["function"]["arguments"].as_str().unwrap_or("");
        entry["function"]["arguments"] = json!(format!("{current}{args}"));
    }
}

/// Return accumulated tool calls in stable call order.
pub(crate) fn finalize_tool_calls(map: &HashMap<usize, Value>) -> Vec<Value> {
    let mut indices: Vec<usize> = map.keys().copied().collect();
    indices.sort_unstable();
    indices
        .into_iter()
        .filter_map(|idx| map.get(&idx).cloned())
        .collect()
}

/// Parse a tool call's JSON argument string, tolerating already-parsed objects.
pub(crate) fn parse_tool_arguments(args_value: &Value) -> Value {
    if let Some(raw) = args_value.as_str() {
        serde_json::from_str::<Value>(raw).unwrap_or_else(|err| {
            eprintln!("[Tools] Dropping malformed tool arguments: {err}");
            json!({})
        })
    } else if args_value.is_object() {
        args_value.clone()
    } else {
        json!({})
    }
}

/// Which channel a streamed delta belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeltaKind {
    Content,
    Reasoning,
}

/// Whether a generation ended cleanly or hit a stream error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamStatus {
    Complete,
    Errored,
}

/// Tracks transitions into and out of a model reasoning block so callers can
/// render `thinking` delimiters inline.
#[derive(Debug, Default)]
pub(crate) struct ReasoningTracker {
    in_block: bool,
}

impl ReasoningTracker {
    /// Returns the marker text to emit when a reasoning boundary is crossed.
    pub(crate) fn observe(&mut self, kind: DeltaKind) -> Option<&'static str> {
        let is_reasoning = matches!(kind, DeltaKind::Reasoning);
        match (is_reasoning, self.in_block) {
            (true, false) => {
                self.in_block = true;
                Some(" thinking")
            }
            (false, true) => {
                self.in_block = false;
                Some("</think>\n\n")
            }
            _ => None,
        }
    }
}

/// The assistant turn derived from one streamed response.
pub(crate) struct AssistantTurn {
    pub content: Option<String>,
    pub tool_calls: Option<Vec<Value>>,
}

impl AssistantTurn {
    /// Build the history message, hiding raw tool-call payloads from the transcript.
    pub(crate) fn into_history_message(self) -> ChatMessage {
        let mut message = ChatMessage {
            role: "assistant".to_string(),
            content: self.content,
            tool_calls: self.tool_calls,
            tool_call_id: None,
            name: None,
        };
        if message.tool_calls.is_some() {
            message.tool_calls = None;
            if message.content.is_none() {
                message.content = Some("[assistant executed tool calls]".to_string());
            }
        }
        message
    }
}

/// Assemble the visible content and tool calls for one generation.
pub(crate) fn compose_assistant_turn(
    full_content: &str,
    status: StreamStatus,
    final_tool_calls: Vec<Value>,
    mode: ExecutionMode,
) -> AssistantTurn {
    let content = if full_content.is_empty() {
        if final_tool_calls.is_empty() {
            if status == StreamStatus::Errored {
                Some(
                    "I hit a stream decoding error and non-stream recovery returned no visible \
                     output. Please retry."
                        .to_string(),
                )
            } else {
                Some("I could not produce a visible response. Please retry.".to_string())
            }
        } else {
            None
        }
    } else {
        Some(format_visible_output(full_content, mode))
    };

    let tool_calls = if final_tool_calls.is_empty() {
        None
    } else {
        Some(final_tool_calls)
    };

    AssistantTurn {
        content,
        tool_calls,
    }
}

/// Retry a failed stream without streaming, recovering any visible output.
pub(crate) async fn recover_non_stream(
    client: &Client,
    url: &str,
    request_body: &Value,
) -> Option<(String, Vec<Value>)> {
    let mut fallback_body = request_body.clone();
    fallback_body["stream"] = json!(false);

    let response = match client.post(url).json(&fallback_body).send_checked().await {
        Ok(response) => response,
        Err(err) => {
            eprintln!("[Recovery] Non-stream retry failed: {err}");
            return None;
        }
    };
    let text = match response.text().await {
        Ok(text) => text,
        Err(err) => {
            eprintln!("[Recovery] Failed to read non-stream response: {err}");
            return None;
        }
    };

    let mut content = String::new();
    let mut tool_calls = Vec::new();
    let mut parsed_any = false;

    if let Ok(parsed) = serde_json::from_str::<Value>(&text)
        && let Some(choice) = parsed
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
    {
        if let Some(reasoning) = choice
            .get("message")
            .and_then(|m| m.get("reasoning_content").or_else(|| m.get("reasoning")))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            content.push_str("<think>");
            content.push_str(reasoning);
            content.push_str("</think>\n");
            parsed_any = true;
        }
        if let Some(message_content) = choice
            .get("message")
            .and_then(|message| message.get("content"))
            .and_then(Value::as_str)
        {
            content.push_str(message_content);
            parsed_any = true;
        } else if let Some(text_content) = choice.get("text").and_then(Value::as_str) {
            content.push_str(text_content);
            parsed_any = true;
        }
        if let Some(tcs) = choice
            .get("message")
            .and_then(|message| message.get("tool_calls"))
            .and_then(Value::as_array)
        {
            tool_calls.extend(tcs.iter().cloned());
            parsed_any = true;
        }
    }

    if !parsed_any {
        if text.trim().is_empty() {
            return None;
        }
        content.push_str(&text);
    }

    Some((content, tool_calls))
}

/// Extract the visible delta text and tool-call deltas from one SSE payload.
pub(crate) fn parse_sse_choice(
    data: &str,
    mode: ExecutionMode,
) -> Option<(String, DeltaKind, Vec<Value>)> {
    let json = serde_json::from_str::<Value>(data).ok()?;
    let choice = json
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())?;
    parse_choice(choice, mode)
}

/// Extract the visible delta text and tool-call deltas from one parsed choice.
pub(crate) fn parse_choice(
    choice: &Value,
    mode: ExecutionMode,
) -> Option<(String, DeltaKind, Vec<Value>)> {
    let visible = extract_visible_stream_choice_text(choice, mode);
    let tool_calls = extract_stream_tool_calls(choice)
        .cloned()
        .unwrap_or_default();
    let (text, is_reasoning) = visible.unwrap_or_default();
    let kind = if is_reasoning {
        DeltaKind::Reasoning
    } else {
        DeltaKind::Content
    };

    Some((text, kind, tool_calls))
}
