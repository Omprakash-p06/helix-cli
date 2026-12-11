//! Token budget management using TokenCounter and tiktoken fallback.
//!
//! Enforces the 40k active token ceiling defined in Phase 08 success metrics.

use crate::tokens::TokenCounter;

/// Default token ceiling for a single context payload.
pub const DEFAULT_TOKEN_BUDGET: usize = 40_000;

/// Estimates token count for an arbitrary string using cached cl100k_base encoding.
///
/// Falls back to `text.len() / 4` if the encoder cannot be loaded (defensive fallback).
pub fn count_tokens(text: &str) -> usize {
    TokenCounter::count_tokens_fallback(text)
}

/// Selects items from `candidates` in priority order (highest rank first)
/// until the running token total would exceed `budget`.
///
/// Synchronous budget enforcement utilizes local calculation/cache hits (0ms overhead)
/// without making per-candidate network roundtrips.
///
/// Returns the selected items and the final token total.
pub fn apply_budget<T: HasTokenCount + HasRank>(
    candidates: Vec<T>,
    budget: usize,
) -> (Vec<T>, usize) {
    apply_budget_with_counter(candidates, budget, None)
}

/// Selects items from `candidates` in priority order with an optional `TokenCounter` reference.
pub fn apply_budget_with_counter<T: HasTokenCount + HasRank>(
    mut candidates: Vec<T>,
    budget: usize,
    _counter: Option<&TokenCounter>,
) -> (Vec<T>, usize) {
    candidates.sort_by(|a, b| {
        b.rank()
            .partial_cmp(&a.rank())
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut selected = Vec::new();
    let mut total_tokens = 0usize;

    for item in candidates {
        let item_tokens = item.token_count();
        if total_tokens + item_tokens <= budget {
            total_tokens += item_tokens;
            selected.push(item);
        }
        // If a single item exceeds budget, skip it
    }

    (selected, total_tokens)
}

/// Trait for items that carry a token count.
pub trait HasTokenCount {
    fn token_count(&self) -> usize;
}

/// Trait for items that carry a relevance rank.
pub trait HasRank {
    fn rank(&self) -> f32;
}

// Implement for ContextResult
impl HasTokenCount for crate::context::ContextResult {
    fn token_count(&self) -> usize {
        self.token_count
    }
}

impl HasRank for crate::context::ContextResult {
    fn rank(&self) -> f32 {
        self.rank
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_count_tokens_non_empty() {
        let count = count_tokens("fn main() { println!(\"hello\"); }");
        assert!(count > 0, "Token count must be >0 for non-empty input");
    }

    #[test]
    fn test_count_tokens_empty() {
        assert_eq!(count_tokens(""), 0, "Empty string must be 0 tokens");
    }

    #[test]
    fn test_budget_enforced_ceiling() {
        use crate::context::ContextResult;
        // Create a result that would be 100 tokens; budget is 50 tokens → should be excluded
        let large = ContextResult {
            file_path: "src/main.rs".into(),
            symbol_name: "main".into(),
            symbol_kind: "fn".into(),
            content: "a".repeat(400), // ~100 tokens
            rank: 1.0,
            line_range: (1, 5),
            token_count: 100,
            match_reason: crate::context::MatchReason::ExactSymbol,
        };
        let (selected, total) = apply_budget(vec![large], 50);
        assert_eq!(selected.len(), 0, "Item exceeding budget must be excluded");
        assert_eq!(total, 0);
    }
}
