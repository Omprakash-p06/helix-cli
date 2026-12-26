//! Safe argument coercion and actionable JSON validation errors for local LLMs.

use serde_json::{Map, Value, json};

use crate::agent_core::tool_runtime::ToolResult;

/// Coerce common small-model type slips against a flat JSON Schema and validate
/// required fields and enum values. Returns an actionable JSON error `ToolResult`
/// so the model can self-correct on its next turn instead of aborting.
pub fn coerce_and_validate_args(
    tool_name: &str,
    schema: &Value,
    raw_args: Value,
) -> Result<Value, ToolResult> {
    let mut obj = match raw_args {
        Value::Object(map) => map,
        Value::Null => Map::new(),
        Value::String(s) => match serde_json::from_str::<Value>(s.trim()) {
            Ok(Value::Object(map)) => map,
            _ => {
                return Err(actionable_error(
                    tool_name,
                    "Tool arguments must be a JSON object",
                    "Send a JSON object matching the tool parameter schema.",
                ));
            }
        },
        _ => {
            return Err(actionable_error(
                tool_name,
                "Tool arguments must be a JSON object",
                "Send a JSON object matching the tool parameter schema.",
            ));
        }
    };

    let props = schema.get("properties").and_then(Value::as_object);

    if let Some(properties) = props {
        for (key, prop_schema) in properties {
            if let Some(val) = obj.get_mut(key) {
                coerce_value(val, prop_schema);
            }
        }
    }

    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for req in required {
            if let Some(field) = req.as_str() {
                let missing = match obj.get(field) {
                    None | Some(Value::Null) => true,
                    Some(Value::String(s)) => s.trim().is_empty(),
                    _ => false,
                };
                if missing {
                    return Err(actionable_error(
                        tool_name,
                        &format!("Missing required parameter '{field}'"),
                        &format!("Re-call '{tool_name}' and include a valid '{field}' value."),
                    ));
                }
            }
        }
    }

    if let Some(properties) = props {
        for (key, prop_schema) in properties {
            let Some(val) = obj.get(key) else {
                continue;
            };
            if val.is_null() {
                continue;
            }
            if let Some(allowed) = prop_schema.get("enum").and_then(Value::as_array) {
                let matches = allowed.iter().any(|candidate| candidate == val);
                if !matches {
                    let valid_list: Vec<String> = allowed
                        .iter()
                        .map(|v| {
                            v.as_str()
                                .map_or_else(|| v.to_string(), ToString::to_string)
                        })
                        .collect();
                    return Err(actionable_error(
                        tool_name,
                        &format!("Invalid value {val} for parameter '{key}'"),
                        &format!("Use one of: {}", valid_list.join(", ")),
                    ));
                }
            }

            if let Some(expected_type) = prop_schema.get("type").and_then(Value::as_str)
                && !matches_json_type(val, expected_type)
            {
                return Err(actionable_error(
                    tool_name,
                    &format!("Parameter '{key}' expected type '{expected_type}'"),
                    &format!("Pass '{key}' as a JSON {expected_type}."),
                ));
            }
        }
    }

    Ok(Value::Object(obj))
}

fn coerce_value(val: &mut Value, prop_schema: &Value) {
    let expected = prop_schema.get("type").and_then(Value::as_str);
    match expected {
        Some("integer") => {
            if let Value::String(s) = val {
                if let Ok(n) = s.trim().parse::<i64>() {
                    *val = Value::from(n);
                }
            } else if let Value::Number(num) = val
                && !num.is_i64()
                && !num.is_u64()
                && let Some(f) = num.as_f64()
                && f.fract() == 0.0
            {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "Verified integral float value before integer coercion"
                )]
                {
                    *val = Value::from(f as i64);
                }
            }
        }
        Some("number") => {
            if let Value::String(s) = val
                && let Ok(f) = s.trim().parse::<f64>()
                && let Some(num) = serde_json::Number::from_f64(f)
            {
                *val = Value::Number(num);
            }
        }
        Some("boolean") => {
            if let Value::String(s) = val {
                match s.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" => *val = Value::Bool(true),
                    "false" | "0" | "no" => *val = Value::Bool(false),
                    _ => {}
                }
            }
        }
        Some("array") => {
            if let Value::String(s) = val {
                let trimmed = s.trim();
                if trimmed.starts_with('[')
                    && let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed)
                {
                    *val = Value::Array(arr);
                    return;
                }
                if !trimmed.is_empty() {
                    *val = Value::Array(vec![Value::String(trimmed.to_string())]);
                }
            }
        }
        Some("string") => {
            if let Value::String(s) = val
                && prop_schema.get("enum").is_some()
            {
                *s = s.trim().to_string();
            }
        }
        _ => {}
    }
}

fn matches_json_type(val: &Value, expected: &str) -> bool {
    match expected {
        "string" => val.is_string(),
        "integer" => val.is_i64() || val.is_u64(),
        "number" => val.is_number(),
        "boolean" => val.is_boolean(),
        "array" => val.is_array(),
        "object" => val.is_object(),
        _ => true,
    }
}

fn actionable_error(tool_name: &str, error: &str, hint: &str) -> ToolResult {
    ToolResult {
        success: false,
        output: json!({
            "is_error": true,
            "tool": tool_name,
            "error": error,
            "hint": hint,
        })
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coerces_integer_bool_and_single_string_to_array() {
        let schema = json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["stage", "commit"] },
                "limit": { "type": "integer" },
                "stat_only": { "type": "boolean" },
                "paths": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["action"]
        });

        let raw = json!({
            "action": " stage ",
            "limit": "20",
            "stat_only": "true",
            "paths": "src/lib.rs"
        });

        let coerced = coerce_and_validate_args("git_commit_flow", &schema, raw).unwrap();
        assert_eq!(coerced["action"], "stage");
        assert_eq!(coerced["limit"], 20);
        assert_eq!(coerced["stat_only"], true);
        assert_eq!(coerced["paths"], json!(["src/lib.rs"]));
    }

    #[test]
    fn returns_actionable_error_json_for_invalid_enum() {
        let schema = json!({
            "type": "object",
            "properties": {
                "scope": { "type": "string", "enum": ["unstaged", "staged"] }
            },
            "required": ["scope"]
        });

        let err =
            coerce_and_validate_args("git_diff", &schema, json!({ "scope": "all" })).unwrap_err();
        assert!(!err.success);
        let parsed: Value = serde_json::from_str(&err.output).unwrap();
        assert_eq!(parsed["is_error"], true);
        assert!(parsed["hint"].as_str().unwrap().contains("unstaged"));
    }

    #[test]
    fn compact_local_tools_budget_and_flat_schemas() {
        let registry = crate::tools::create_default_registry();
        let payload = registry.build_compact_local_tools_payload(crate::tools::SchemaMode::Strict);
        let tools = payload.as_array().unwrap();
        assert!(
            tools.len() <= 10,
            "expected <= 10 tools, got {}",
            tools.len()
        );
        assert_eq!(tools.len(), 10);
        for tool in tools {
            let desc = tool["function"]["description"].as_str().unwrap();
            assert!(
                desc.starts_with("Call when"),
                "description missing trigger phrasing: {desc}"
            );
            assert!(
                desc.contains("Example:"),
                "description missing concrete example: {desc}"
            );
            let params_str = tool["function"]["parameters"].to_string();
            assert!(
                !params_str.contains("\"anyOf\"") && !params_str.contains("\"oneOf\""),
                "schema not flat: {params_str}"
            );
        }
    }
}
