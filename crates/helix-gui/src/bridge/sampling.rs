//! Adaptive thinking budget, anti-repetition sampling parameters, and runaway-thought circuit breaker.

use std::collections::HashMap;

use serde_json::{Value, json};

/// Maximum thinking characters allowed on a client stream before tripping the circuit breaker.
const MAX_THINK_CHARS_WITHOUT_ANSWER: usize = 3_200;
/// Maximum times any normalized >=20-char line may repeat inside thinking before tripping.
const MAX_REPEATED_THINK_LINES: usize = 4;

/// Whether a turn should suppress thinking or allow a bounded reasoning budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ThinkingPolicy {
    Disabled,
    Bounded(u32),
}

/// Whether workspace/code tools are attached to this turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolScope {
    Attached,
    Detached,
}

impl ThinkingPolicy {
    /// Choose thinking policy from prompt intent:
    /// - Ordinary chat ("how's life?", "hey", general banter) disables thinking so small
    ///   local models answer immediately without looping.
    /// - Code, debugging, math, tool use, and analytical questions get a bounded 512-token
    ///   reasoning budget.
    pub(super) fn select(tools: ToolScope, prompt: &str) -> Self {
        if tools == ToolScope::Attached {
            return Self::Bounded(512);
        }
        let lower = prompt.to_ascii_lowercase();
        let reasoning_cues = [
            "explain ",
            "debug",
            "fix ",
            "implement",
            "refactor",
            "prove ",
            "solve ",
            "calculate",
            "compare ",
            "analyze",
            "analyse",
            "algorithm",
            "architecture",
            "step by step",
            "step-by-step",
            "think carefully",
            "why does",
            "how does",
            "write a ",
            "write code",
            "function ",
            "rust ",
            "python ",
            "typescript",
            "javascript",
            "sql ",
            "regex",
            "error:",
            "stack trace",
            "```",
        ];
        if prompt.len() >= 140 || reasoning_cues.iter().any(|cue| lower.contains(cue)) {
            Self::Bounded(512)
        } else {
            Self::Disabled
        }
    }

    /// Apply anti-repetition sampling defaults and thinking budget fields to a chat request.
    pub(super) fn apply_to_request(self, request: &mut Value) {
        let Some(obj) = request.as_object_mut() else {
            return;
        };
        obj.insert("top_k".into(), json!(20));
        obj.insert("repeat_penalty".into(), json!(1.1));
        match self {
            Self::Disabled => {
                obj.insert("temperature".into(), json!(0.7));
                obj.insert("top_p".into(), json!(0.8));
                obj.insert("presence_penalty".into(), json!(1.5));
                obj.insert("max_tokens".into(), json!(1024));
                obj.insert("reasoning_budget".into(), json!(0));
                obj.insert(
                    "chat_template_kwargs".into(),
                    json!({ "enable_thinking": false }),
                );
            }
            Self::Bounded(budget) => {
                obj.insert("temperature".into(), json!(0.6));
                obj.insert("top_p".into(), json!(0.95));
                obj.insert("presence_penalty".into(), json!(1.2));
                obj.insert("max_tokens".into(), json!(2048));
                obj.insert("reasoning_budget".into(), json!(budget));
                obj.insert(
                    "chat_template_kwargs".into(),
                    json!({ "enable_thinking": true }),
                );
            }
        }
    }
}

/// Client-side guard detecting infinite repetition or runaway token burn inside `<think>`.
#[derive(Debug, Default)]
pub(super) struct ThinkingGuard {
    total_chars: usize,
    pending_line: String,
    line_counts: HashMap<String, usize>,
    tripped: bool,
}

impl ThinkingGuard {
    /// Feed a reasoning delta. Returns `true` if a runaway thinking loop was detected.
    pub(super) fn observe(&mut self, delta: &str) -> bool {
        if self.tripped {
            return true;
        }
        self.total_chars = self.total_chars.saturating_add(delta.len());
        if self.total_chars > MAX_THINK_CHARS_WITHOUT_ANSWER {
            self.tripped = true;
            return true;
        }
        self.pending_line.push_str(delta);
        while let Some(pos) = self.pending_line.find('\n') {
            let line = self.pending_line[..pos].to_owned();
            self.pending_line.drain(..=pos);
            if self.record_line(&line) {
                self.tripped = true;
                return true;
            }
        }
        false
    }

    fn record_line(&mut self, raw: &str) -> bool {
        let normalized = normalize_for_loop_check(raw);
        if normalized.len() < 20 {
            return false;
        }
        let count = self.line_counts.entry(normalized).or_insert(0);
        *count += 1;
        *count >= MAX_REPEATED_THINK_LINES
    }
}

/// Strip leading ordinal/bullet prefixes (`* Third thought: ...`) so near-identical
/// repeated thoughts (`Third thought: X`, `Fourth thought: X`) hash to the same key.
fn normalize_for_loop_check(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches(['*', '-', '•', ' ']);
    let body = trimmed
        .split_once(':')
        .map_or(trimmed, |(_, rest)| rest.trim());
    body.chars()
        .filter(|c| !matches!(c, '*' | '`' | '"'))
        .collect::<String>()
        .trim()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casual_chat_disables_thinking_while_coding_uses_bounded_budget() {
        assert_eq!(
            ThinkingPolicy::select(ToolScope::Detached, "how's life?"),
            ThinkingPolicy::Disabled
        );
        assert_eq!(
            ThinkingPolicy::select(ToolScope::Detached, "yo"),
            ThinkingPolicy::Disabled
        );
        assert_eq!(
            ThinkingPolicy::select(ToolScope::Detached, "what's up?"),
            ThinkingPolicy::Disabled
        );
        assert_eq!(
            ThinkingPolicy::select(ToolScope::Detached, "explain Rust lifetimes"),
            ThinkingPolicy::Bounded(512)
        );
        assert_eq!(
            ThinkingPolicy::select(ToolScope::Attached, "check git diff"),
            ThinkingPolicy::Bounded(512)
        );

        let mut req = json!({ "model": "qwen3.5-0.8b" });
        ThinkingPolicy::Disabled.apply_to_request(&mut req);
        assert_eq!(req["reasoning_budget"], 0);
        assert_eq!(req["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(req["presence_penalty"], 1.5);
        assert_eq!(req["repeat_penalty"], 1.1);
    }

    #[test]
    fn thinking_guard_trips_on_repeated_ordinal_thoughts() {
        let mut guard = ThinkingGuard::default();
        let lines = [
            "* *Initial thought:* I am Helix, a helpful and concise local AI assistant. How is your life?\n",
            "* *Second thought:* I am Helix, a helpful and concise local AI assistant. How is your life?\n",
            "* *Third thought:* I am Helix, a helpful and concise local AI assistant. How is your life?\n",
            "* *Fourth thought:* I am Helix, a helpful and concise local AI assistant. How is your life?\n",
        ];
        assert!(!guard.observe(lines[0]));
        assert!(!guard.observe(lines[1]));
        assert!(!guard.observe(lines[2]));
        assert!(guard.observe(lines[3]));
        assert!(guard.observe("more text\n"));
    }
}
