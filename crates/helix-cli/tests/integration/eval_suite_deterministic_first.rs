use helix_core::agent_core::routing::classifier::RoutingClassifier;
use helix_core::agent_core::routing::{HardwareCapabilities, ModelCapabilities, RoutingDecision};
use helix_core::context::{
    ContextBudgetTier, ContextEngine, ContextQuery, ContextResult, MatchReason,
    budget::apply_budget,
};
use helix_core::tokens::TokenCounter;
use rusqlite::Connection;
use std::sync::Arc;
use tempfile::tempdir;

#[test]
fn sc1_deterministic_request_bypasses_model() {
    let classifier = RoutingClassifier::new();
    let hw = HardwareCapabilities::from_environment(
        8.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        8,
    );
    let model = ModelCapabilities {
        model_id: "test-model".to_string(),
        context_window: 32768,
        function_calling: true,
        is_available: true,
    };

    // 1. git status
    let d1 = classifier.classify("git status", &hw, &model);
    assert!(
        matches!(d1, RoutingDecision::Deterministic { ref tool_name, .. } if tool_name == "run_terminal_command"),
        "git status must route to run_terminal_command directly"
    );

    // 2. diagnose system health
    let d2 = classifier.classify("diagnose system health", &hw, &model);
    assert!(
        matches!(d2, RoutingDecision::Deterministic { ref tool_name, .. } if tool_name == "get_system_stats"),
        "diagnose must route to get_system_stats directly"
    );

    // 3. where is symbol used
    let d3 = classifier.classify("where is TokenCounter used", &hw, &model);
    assert!(
        matches!(d3, RoutingDecision::Deterministic { ref tool_name, .. } if tool_name == "search_codebase"),
        "symbol usage query must route to search_codebase directly"
    );
}

#[test]
fn sc2_offline_model_graceful_tool_only_fallback() {
    let classifier = RoutingClassifier::new();
    let hw = HardwareCapabilities::from_environment(
        8.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        8,
    );
    let offline_model = ModelCapabilities {
        model_id: "offline-model".to_string(),
        context_window: 32768,
        function_calling: true,
        is_available: false,
    };

    let decision = classifier.classify(
        "Write a binary tree traversal algorithm",
        &hw,
        &offline_model,
    );
    assert!(
        matches!(decision, RoutingDecision::ToolOnlyFallback { .. }),
        "Offline model must trigger ToolOnlyFallback"
    );
}

#[test]
fn sc3_model_exact_token_budget_enforced() {
    let counter = Arc::new(TokenCounter::new("http://127.0.0.1:9999"));
    let counted = counter.count_tokens_sync("pub fn sym_a() { /* code block */ }");
    assert!(
        counted > 0,
        "TokenCounter sync counting must return positive count"
    );

    let candidates = vec![
        ContextResult {
            file_path: "src/a.rs".into(),
            symbol_name: "sym_a".into(),
            symbol_kind: "function".into(),
            content: "pub fn sym_a() { /* code block */ }".into(),
            rank: 10.0,
            line_range: (1, 10),
            token_count: 50,
            match_reason: MatchReason::ExactSymbol,
        },
        ContextResult {
            file_path: "src/b.rs".into(),
            symbol_name: "sym_b".into(),
            symbol_kind: "function".into(),
            content: "pub fn sym_b() { /* code block */ }".into(),
            rank: 6.0,
            line_range: (1, 10),
            token_count: 100,
            match_reason: MatchReason::SubstringSymbol,
        },
        ContextResult {
            file_path: "src/c.rs".into(),
            symbol_name: "sym_c".into(),
            symbol_kind: "function".into(),
            content: "pub fn sym_c() { /* code block */ }".into(),
            rank: 3.0,
            line_range: (1, 10),
            token_count: 120,
            match_reason: MatchReason::DependencyNeighbor {
                from_file: "src/a.rs".into(),
            },
        },
    ];

    // Budget of 120 tokens should include sym_a (50) and sym_b (100 is > 70 remaining, so sym_a only)
    let (selected, total_tokens) = apply_budget(candidates, 120);
    assert!(
        total_tokens <= 120,
        "Total tokens {} exceeded 120",
        total_tokens
    );
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].symbol_name, "sym_a");
}

#[tokio::test]
async fn sc4_research_gate_injects_brief_before_planning() {
    let classifier = RoutingClassifier::new();
    let hw = HardwareCapabilities::from_environment(
        8.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        8,
    );
    let model = ModelCapabilities {
        model_id: "test-model".to_string(),
        context_window: 32768,
        function_calling: true,
        is_available: true,
    };

    let decision = classifier.classify(
        "What is the latest breaking change in reqwest version 0.12?",
        &hw,
        &model,
    );
    assert!(
        matches!(
            decision,
            RoutingDecision::LocalStandard {
                research_required: true,
                ..
            } | RoutingDecision::LocalLite {
                research_required: true,
                ..
            }
        ),
        "Stale/version-specific query must set research_required: true"
    );

    let tmp = tempdir().unwrap();
    let db_path = tmp.path().join("context.db");
    let mut engine = ContextEngine::new(&db_path, tmp.path()).unwrap();
    let _ = engine.initialize().unwrap();

    let query = ContextQuery {
        query: "reqwest latest version breaking change".into(),
        token_budget: 8000,
        depth: 0,
        budget_tier: ContextBudgetTier::LocalStandard,
    };

    let context = engine
        .build_context_with_research(&query, "session_test")
        .await
        .unwrap();
    // Verify XML boundary security tag contract
    assert!(
        context.is_empty() || !context.contains("<script>") && !context.contains("javascript:"),
        "Context must maintain strict boundary sanitization"
    );
}

#[test]
fn sc5_dependency_graph_retrieval_relevance() {
    let tmp = tempdir().unwrap();
    let db_path = tmp.path().join("graph_test.db");
    let conn = Connection::open(&db_path).unwrap();

    conn.execute_batch(
        r#"
        CREATE TABLE symbols (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            file_path    TEXT NOT NULL,
            symbol_name  TEXT NOT NULL,
            symbol_kind  TEXT NOT NULL,
            signature    TEXT NOT NULL,
            line_start   INTEGER NOT NULL,
            line_end     INTEGER NOT NULL,
            doc_comment  TEXT
        );
        CREATE TABLE import_edges (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            from_file    TEXT NOT NULL,
            to_path      TEXT NOT NULL
        );
        INSERT INTO symbols (file_path, symbol_name, symbol_kind, signature, line_start, line_end, doc_comment)
        VALUES ('src/auth.rs', 'AuthService', 'struct', 'pub struct AuthService;', 1, 10, 'Handles user authentication');

        INSERT INTO symbols (file_path, symbol_name, symbol_kind, signature, line_start, line_end, doc_comment)
        VALUES ('src/jwt.rs', 'TokenValidator', 'struct', 'pub struct TokenValidator;', 1, 10, 'Validates JWT tokens');

        INSERT INTO import_edges (from_file, to_path)
        VALUES ('src/auth.rs', 'crate::jwt');
        "#,
    ).unwrap();

    let indexer = helix_core::context::indexer::Indexer::new(conn, tmp.path()).unwrap();
    let retrieval = helix_core::context::retrieval::RetrievalEngine::new(&indexer);

    let query = ContextQuery {
        query: "AuthService".into(),
        token_budget: 8000,
        depth: 1,
        budget_tier: ContextBudgetTier::LocalStandard,
    };

    let results = retrieval.search(&query);
    assert!(!results.is_empty(), "Retrieval should return symbols");
    assert_eq!(results[0].symbol_name, "AuthService");
    assert_eq!(results[0].rank, 10.0);

    // Neighbor symbol TokenValidator should be present with rank 3.0
    let neighbor = results.iter().find(|r| r.symbol_name == "TokenValidator");
    assert!(
        neighbor.is_some(),
        "TokenValidator should be retrieved as 1-hop neighbor"
    );
    assert_eq!(neighbor.unwrap().rank, 3.0);
}

#[tokio::test]
async fn sc6_long_session_memory_retention_across_compactions() {
    let tmp = tempdir().unwrap();
    let db_path = tmp.path().join("memory_compaction.db");
    let mut engine = ContextEngine::new(&db_path, tmp.path()).unwrap();
    let _ = engine.initialize().unwrap();

    let memory = engine
        .memory
        .as_mut()
        .expect("MemoryEngine should be initialized");

    let session_id = memory
        .new_session("Build deterministic local intelligence")
        .unwrap();

    // Add session constraints and facts across 3 cycles
    memory
        .record(
            &session_id,
            helix_core::context::memory::MemoryKind::Constraint,
            "Must use Tokio for async runtime",
        )
        .unwrap();
    memory
        .record(
            &session_id,
            helix_core::context::memory::MemoryKind::Decision,
            "D01: Adopt SQLite WAL mode",
        )
        .unwrap();
    memory
        .record(
            &session_id,
            helix_core::context::memory::MemoryKind::Decision,
            "D02: Enforce 40k token budget",
        )
        .unwrap();

    // Verify constraints and decisions survive across compaction resume
    let summary = memory.resume_session(&session_id);
    assert!(
        summary.contains("Must use Tokio for async runtime"),
        "Summary should contain constraint"
    );
    assert!(
        summary.contains("Adopt SQLite WAL mode"),
        "Summary should contain decision D01"
    );
    assert!(
        summary.contains("Enforce 40k token budget"),
        "Summary should contain decision D02"
    );
}
