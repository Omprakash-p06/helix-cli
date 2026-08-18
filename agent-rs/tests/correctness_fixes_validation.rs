use agent_rs::audit::AuditStore;
use agent_rs::config::{probe_backend_capabilities, AppConfig};
use agent_rs::context::compaction::compact_conversation_if_needed;
use agent_rs::context::memory::MemoryEngine;
use agent_rs::ChatMessage;
use rusqlite::Connection;
use std::sync::Arc;
use std::thread;

#[tokio::test]
async fn test_compaction_empty_choices_handled_gracefully() {
    // Spin up a mock HTTP server returning empty choices
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{}", addr);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let response = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 16\r\n\r\n{\"choices\": []}";
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });

    let client = reqwest::Client::new();
    let messages = vec![
        ChatMessage {
            role: "system".to_string(),
            content: Some("You are a helpful assistant".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ChatMessage {
            role: "user".to_string(),
            content: Some("Hello 1".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ChatMessage {
            role: "assistant".to_string(),
            content: Some("Hi 1".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ChatMessage {
            role: "user".to_string(),
            content: Some("Hello 2".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ChatMessage {
            role: "assistant".to_string(),
            content: Some("Hi 2".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
        ChatMessage {
            role: "user".to_string(),
            content: Some("Hello 3".to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        },
    ];

    // Current tokens (1000) exceeds threshold (700) and messages.len() = 6 > 5
    let result = compact_conversation_if_needed(
        &messages,
        &client,
        &url,
        "test-model",
        1000,
        900,
    )
    .await;

    // Should return None without panicking on empty choices
    assert!(result.is_none());
}

#[tokio::test]
async fn test_probe_backend_url_resolution() {
    let client = reqwest::Client::new();

    // 1. With /v1 suffix
    let mut config_with_v1 = AppConfig::default();
    config_with_v1.base_url = "http://127.0.0.1:9999/v1".to_string();
    let caps1 = probe_backend_capabilities(&config_with_v1, &client).await;
    assert_eq!(caps1.streaming, true);
    assert_eq!(caps1.grammar_sampling, true);

    // 2. Without /v1 suffix
    let mut config_without_v1 = AppConfig::default();
    config_without_v1.base_url = "http://127.0.0.1:9999".to_string();
    let caps2 = probe_backend_capabilities(&config_without_v1, &client).await;
    assert_eq!(caps2.streaming, true);
    assert_eq!(caps2.grammar_sampling, true);
}

#[test]
fn test_audit_concurrent_appends_preserve_chain() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("test_audit.db");
    let store = Arc::new(AuditStore::new(&db_path).unwrap());

    let mut handles = Vec::new();
    for i in 0..10 {
        let store_clone = Arc::clone(&store);
        let handle = thread::spawn(move || {
            for j in 0..10 {
                let actor = format!("thread_{}", i);
                let tool = format!("tool_{}", j);
                store_clone
                    .append_event(
                        &actor,
                        "/path/to/file",
                        "TOOL_EXEC",
                        &tool,
                        Some("ALLOW"),
                        Some("SUCCESS"),
                        None,
                        None,
                        "args_hash_123",
                        Some("out_hash_456"),
                        Some(10),
                    )
                    .unwrap();
            }
        });
        handles.push(handle);
    }

    for handle in handles {
        handle.join().unwrap();
    }

    // Verify all 100 events were appended with valid hash chain
    let events = store.query_events(None, None, None, None, None, None).unwrap();
    assert_eq!(events.len(), 100);

    // Validate the hash chain has zero forks or invalid hashes
    assert!(store.verify_chain().unwrap());
}

#[test]
fn test_memory_resume_session_does_not_panic_on_corrupt_table() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("test_memory.db");
    let conn = Connection::open(&db_path).unwrap();
    let engine = MemoryEngine::new(conn).unwrap();

    let session_id = engine.new_session("Refactor code").unwrap();

    // Drop edit_ledger table to simulate schema drift / missing table
    let conn_raw = Connection::open(&db_path).unwrap();
    conn_raw.execute("DROP TABLE edit_ledger", []).unwrap();

    // Calling resume_session against engine — must not panic!
    let resumed = engine.resume_session(&session_id);

    assert!(resumed.contains("=== SESSION CONTEXT (RESUMED AFTER COMPACTION) ==="));
    assert!(resumed.contains("Goal: Refactor code"));
}
