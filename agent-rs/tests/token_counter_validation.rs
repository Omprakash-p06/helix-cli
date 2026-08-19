use agent_rs::tokens::TokenCounter;
use agent_rs::types::ChatMessage;

#[tokio::test]
async fn test_token_counter_fallback_on_offline_server() {
    // Port 9999 should not have a running llama-server
    let counter = TokenCounter::new("http://127.0.0.1:9999");
    let text = "fn compute_something_useful() -> Result<(), Box<dyn std::error::Error>> { Ok(()) }";
    
    let initial_fallback = counter.fallback_invocations();
    let tokens = counter.count_tokens(text).await;
    
    assert!(tokens > 0, "Token count must be > 0 via fallback");
    assert!(
        counter.fallback_invocations() > initial_fallback,
        "Fallback invocation count must increment on unreachable server"
    );
}

#[tokio::test]
async fn test_token_counter_lru_cache_hit() {
    let counter = TokenCounter::new("http://127.0.0.1:9999");
    let text = "fn repeated_function_name() { let x = 42; }";

    let count1 = counter.count_tokens(text).await;
    let fallback_after_first = counter.fallback_invocations();

    // Second call should hit the LRU cache and not trigger another network attempt / fallback increment
    let count2 = counter.count_tokens(text).await;
    let fallback_after_second = counter.fallback_invocations();

    assert_eq!(count1, count2, "Cached count must match original count");
    assert_eq!(
        fallback_after_first, fallback_after_second,
        "Cache hit must not increment fallback count"
    );
}

#[tokio::test]
async fn test_token_counter_empty_string_is_zero() {
    let counter = TokenCounter::new("http://127.0.0.1:9999");
    let count = counter.count_tokens("").await;
    assert_eq!(count, 0, "Empty string must count as 0 tokens");

    let count_sync = counter.count_tokens_sync("");
    assert_eq!(count_sync, 0, "Sync empty string must count as 0 tokens");
}

#[tokio::test]
async fn test_token_counter_message_tokens_computation() {
    let counter = TokenCounter::new("http://127.0.0.1:9999");
    let messages = vec![
        ChatMessage {
            role: "system".to_string(),
            content: Some("You are Helix, an autonomous system administrator.".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ChatMessage {
            role: "user".to_string(),
            content: Some("Check system status and disk usage.".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
    ];

    let total = counter.count_message_tokens(&messages).await;
    // Each message adds role + content + 5 framing tokens, plus 10 base overhead
    assert!(
        total >= 30,
        "Total message tokens ({}) must include role, content, and metadata padding",
        total
    );
}
