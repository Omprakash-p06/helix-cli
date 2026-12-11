//! FR-3 / §9: parse HF orchestration specs without downloading weights.
//!
//! These tests use captured JSON fixtures, so no network access is required.

use helix_core::model_hub::spec_reader::{
    ToolCallFormat, detect_tool_format, parse_orchestration_profile,
};
use serde_json::json;

const HERMES_TEMPLATE: &str = "{% if tools %}{% for tool in tools %}{{ tool.function.name }}{% endfor %}\
<tool_call>\n{\"name\": \"{{ tool_name }}\"}\n</tool_call>{% endif %}";

#[test]
fn hermes_tool_template_is_detected_from_tokenizer_config() {
    let tokenizer_config = json!({ "chat_template": HERMES_TEMPLATE });
    let config = json!({
        "max_position_embeddings": 32768,
        "num_local_experts": 8,
    });
    let generation_config = json!({ "temperature": 0.2, "top_p": 0.8 });

    let profile = parse_orchestration_profile(
        "Qwen/Qwen2.5-Coder-7B-Instruct",
        &config,
        &tokenizer_config,
        &generation_config,
    );

    assert_eq!(profile.max_context, 32768);
    assert!(profile.is_moe);
    assert_eq!(profile.tool_format, ToolCallFormat::HermesXml);
    assert!((profile.temperature - 0.2).abs() < f32::EPSILON);
    assert!((profile.top_p - 0.8).abs() < f32::EPSILON);
}

#[test]
fn qwen_template_is_told_apart_from_generic_hermes() {
    let template = format!("qwen tools {HERMES_TEMPLATE}");
    assert_eq!(detect_tool_format(&template), ToolCallFormat::QwenXml);
}

#[test]
fn dense_model_without_tool_template_reports_none() {
    let profile = parse_orchestration_profile(
        "meta-llama/Llama-3.1-8B-Instruct",
        &json!({ "max_position_embeddings": 131072 }),
        &json!({ "chat_template": "{{ messages[0]['content'] }}" }),
        &json!({}),
    );

    assert!(!profile.is_moe);
    assert_eq!(profile.tool_format, ToolCallFormat::None);
    assert_eq!(profile.max_context, 131072);
    // Sampling defaults apply when generation_config.json is absent.
    assert!((profile.temperature - 0.6).abs() < f32::EPSILON);
    assert!((profile.top_p - 0.95).abs() < f32::EPSILON);
}
