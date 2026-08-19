use regex::Regex;
use crate::agent_core::routing::*;
use crate::context::ContextBudgetTier;

pub struct RoutingClassifier {
    git_pattern: Regex,
    cargo_pattern: Regex,
    diagnose_pattern: Regex,
    find_caller_pattern: Regex,
    research_pattern: Regex,
}

impl Default for RoutingClassifier {
    fn default() -> Self {
        Self::new()
    }
}

impl RoutingClassifier {
    pub fn new() -> Self {
        Self {
            git_pattern: Regex::new(r"(?i)^git\s+(status|log|diff|branch)").unwrap(),
            cargo_pattern: Regex::new(r"(?i)^(cargo\s+(test|check|clippy)|pytest)").unwrap(),
            diagnose_pattern: Regex::new(r"(?i)^(diagnose|system\s+info|specs|health)").unwrap(),
            find_caller_pattern: Regex::new(r"(?i)^(find\s+caller|where\s+is\s+(\w+)\s+used)").unwrap(),
            research_pattern: Regex::new(r"(?i)\b(latest|new release|migration|deprecated|breaking change|rust 2024|MSRV|cve|security advisory|yanked|crates\.io|version|docs|documentation)\b").unwrap(),
        }
    }

    pub fn classify(
        &self,
        user_input: &str,
        hardware: &HardwareCapabilities,
        model: &ModelCapabilities,
    ) -> RoutingDecision {
        let input = user_input.trim();

        // 1. Check deterministic patterns
        if self.git_pattern.is_match(input) || self.cargo_pattern.is_match(input) {
            return RoutingDecision::Deterministic {
                tool_name: "run_terminal_command".to_string(),
                args: serde_json::json!({ "command": input }),
            };
        }
        if self.diagnose_pattern.is_match(input) {
            return RoutingDecision::Deterministic {
                tool_name: "get_system_stats".to_string(),
                args: serde_json::json!({}),
            };
        }
        if let Some(caps) = self.find_caller_pattern.captures(input) {
            let symbol = caps.get(2).map(|m| m.as_str()).unwrap_or(input);
            return RoutingDecision::Deterministic {
                tool_name: "search_codebase".to_string(),
                args: serde_json::json!({ "query": symbol }),
            };
        }

        // 2. Check model availability
        if !model.is_available {
            return RoutingDecision::ToolOnlyFallback {
                reason: "Model backend is unreachable or offline".to_string(),
                suggested_tool: None,
            };
        }

        // 3. Select context tier from hardware capabilities and determine research need
        let research_required = self.research_pattern.is_match(input);
        let tier = hardware.recommended_context_tier();
        match tier {
            ContextBudgetTier::LocalLite => RoutingDecision::LocalLite {
                context_budget: 8_000,
                research_required,
            },
            ContextBudgetTier::LocalStandard => RoutingDecision::LocalStandard {
                context_budget: 32_000,
                research_required,
            },
        }
    }
}
