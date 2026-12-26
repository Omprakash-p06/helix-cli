//! Tool-calling loop repetition guard, step cap, and canonical argument hashing.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::ServerFlavor;
use crate::context::prompt;
use crate::model_hub::OrchestrationProfile;
use crate::runtime::client::ExecutionMode;

/// Default maximum tool-calling steps per user turn.
pub const DEFAULT_MAX_TOOL_STEPS: usize = 8;

/// Outcome of checking a model-emitted tool call before execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopDecision {
    Proceed { step: usize },
    DuplicateConsecutive { corrective_message: String },
    MaxStepsReached { corrective_message: String },
}

/// Per-turn tool-loop guard preventing identical consecutive loops and runaway step counts.
#[derive(Debug, Clone)]
pub struct ToolLoopGuard {
    max_steps: usize,
    steps_taken: usize,
    last_call_hash: Option<String>,
}

impl Default for ToolLoopGuard {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_TOOL_STEPS)
    }
}

impl ToolLoopGuard {
    /// Create a guard with a custom maximum step budget (clamped to `1..=32`).
    pub fn new(max_steps: usize) -> Self {
        Self {
            max_steps: max_steps.clamp(1, 32),
            steps_taken: 0,
            last_call_hash: None,
        }
    }

    /// Number of tool steps executed so far in this turn.
    pub fn steps_taken(&self) -> usize {
        self.steps_taken
    }

    /// Maximum configured tool steps.
    pub fn max_steps(&self) -> usize {
        self.max_steps
    }

    /// Validate a `(tool_name, args)` call before executing it.
    pub fn check_call(&mut self, tool_name: &str, args: &Value) -> LoopDecision {
        if self.steps_taken >= self.max_steps {
            return LoopDecision::MaxStepsReached {
                corrective_message: json!({
                    "is_error": true,
                    "error": format!("Tool step limit ({}) reached for this turn.", self.max_steps),
                    "hint": "Stop calling tools and synthesize a final answer from the results already gathered."
                })
                .to_string(),
            };
        }

        let sig = hash_tool_call(tool_name, args);
        if self.last_call_hash.as_deref() == Some(sig.as_str()) {
            return LoopDecision::DuplicateConsecutive {
                corrective_message: json!({
                    "is_error": true,
                    "error": format!("Duplicate consecutive call to '{tool_name}' with identical arguments was skipped."),
                    "hint": "Use the result returned on the previous step, or call with different arguments."
                })
                .to_string(),
            };
        }

        self.last_call_hash = Some(sig);
        self.steps_taken += 1;
        LoopDecision::Proceed {
            step: self.steps_taken,
        }
    }
}

/// Produce a deterministic canonical JSON representation with recursively sorted object keys.
pub fn canonical_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut sorted = Map::with_capacity(map.len());
            for k in keys {
                if let Some(v) = map.get(k) {
                    sorted.insert(k.clone(), canonical_json(v));
                }
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical_json).collect()),
        other => other.clone(),
    }
}

/// Compute a deterministic SHA-256 signature for `(tool_name, canonical_json(args))`.
pub fn hash_tool_call(tool_name: &str, args: &Value) -> String {
    let canonical = canonical_json(args).to_string();
    let mut hasher = Sha256::new();
    hasher.update(tool_name.as_bytes());
    hasher.update(b"::");
    hasher.update(canonical.as_bytes());
    hex::encode(hasher.finalize())
}

/// Constrain tool schemas and compute optional GBNF grammar for the active backend profile.
pub fn prepare_constrained_tools(
    tools: &mut Value,
    mode: ExecutionMode,
    flavor: ServerFlavor,
    profile: Option<&OrchestrationProfile>,
) -> String {
    prompt::constrain_tools(tools, profile);
    prompt::tool_grammar(mode, flavor, tools, profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_consecutive_call_with_reordered_keys_is_blocked() {
        let mut guard = ToolLoopGuard::new(8);
        let first = guard.check_call("git_diff", &json!({ "scope": "unstaged", "max_lines": 50 }));
        assert_eq!(first, LoopDecision::Proceed { step: 1 });

        let second = guard.check_call("git_diff", &json!({ "max_lines": 50, "scope": "unstaged" }));
        assert!(matches!(second, LoopDecision::DuplicateConsecutive { .. }));

        let third = guard.check_call("git_diff", &json!({ "scope": "staged", "max_lines": 50 }));
        assert_eq!(third, LoopDecision::Proceed { step: 2 });
    }

    #[test]
    fn enforces_max_tool_steps() {
        let mut guard = ToolLoopGuard::new(2);
        assert!(matches!(
            guard.check_call("git_inspect", &json!({ "action": "status" })),
            LoopDecision::Proceed { step: 1 }
        ));
        assert!(matches!(
            guard.check_call("git_inspect", &json!({ "action": "branches" })),
            LoopDecision::Proceed { step: 2 }
        ));
        assert!(matches!(
            guard.check_call("git_inspect", &json!({ "action": "log" })),
            LoopDecision::MaxStepsReached { .. }
        ));
    }
}
