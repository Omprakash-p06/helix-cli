use helix_core::context::indexer::{Indexer, SymbolNode};
use helix_core::context::retrieval::{RetrievalEngine, format_results_with_debug};
use helix_core::context::{ContextBudgetTier, ContextQuery, MatchReason};
use rusqlite::Connection;

#[expect(
    clippy::unwrap_used,
    reason = "Test helper unwraps in-memory SQLite indexer setup"
)]
fn setup_test_indexer() -> Indexer {
    let conn = Connection::open_in_memory().unwrap();
    let mut indexer = Indexer::new(conn, ".").unwrap();

    let main_symbols = vec![
        SymbolNode {
            file_path: "src/main.rs".to_string(),
            symbol_name: "run_agent".to_string(),
            symbol_kind: "fn".to_string(),
            signature: "pub async fn run_agent() -> Result<()>".to_string(),
            line_start: 10,
            line_end: 20,
            doc_comment: Some("Main entrypoint for agent execution loop.".to_string()),
        },
        SymbolNode {
            file_path: "src/main.rs".to_string(),
            symbol_name: "run_agent_internal".to_string(),
            symbol_kind: "fn".to_string(),
            signature: "fn run_agent_internal()".to_string(),
            line_start: 22,
            line_end: 30,
            doc_comment: None,
        },
    ];
    let main_imports = vec![(
        "src/main.rs".to_string(),
        "crate::tools::runtime".to_string(),
    )];
    indexer
        .store_file_symbols_pub("src/main.rs", "hash_main", &main_symbols, &main_imports)
        .unwrap();

    let tools_symbols = vec![
        SymbolNode {
            file_path: "src/tools/runtime.rs".to_string(),
            symbol_name: "execute_tool".to_string(),
            symbol_kind: "fn".to_string(),
            signature: "pub fn execute_tool(name: &str) -> Value".to_string(),
            line_start: 5,
            line_end: 15,
            doc_comment: Some("Executes a sandboxed deterministic tool.".to_string()),
        },
        SymbolNode {
            file_path: "src/tools/runtime.rs".to_string(),
            symbol_name: "sandboxed_helper".to_string(),
            symbol_kind: "fn".to_string(),
            signature: "fn sandboxed_helper()".to_string(),
            line_start: 17,
            line_end: 25,
            doc_comment: Some("Internal sandboxing helper for run_agent.".to_string()),
        },
    ];
    indexer
        .store_file_symbols_pub("src/tools/runtime.rs", "hash_tools", &tools_symbols, &[])
        .unwrap();

    indexer
}

#[test]
fn test_relevance_scoring_exact_outranks_substring_and_neighbor() {
    let indexer = setup_test_indexer();
    let engine = RetrievalEngine::new(&indexer);

    let query = ContextQuery {
        query: "run_agent".to_string(),
        token_budget: 40_000,
        depth: 0,
        budget_tier: ContextBudgetTier::LocalStandard,
    };

    let results = engine.search(&query);
    assert!(!results.is_empty(), "Must return search results");

    // Exact match must be first with rank 10.0
    assert_eq!(results[0].symbol_name, "run_agent");
    assert_eq!(results[0].rank, 10.0);
    assert_eq!(results[0].match_reason, MatchReason::ExactSymbol);

    // Substring match must have rank 6.0
    let substr_match = results
        .iter()
        .find(|r| r.symbol_name == "run_agent_internal")
        .expect("Must find substring match run_agent_internal");
    assert_eq!(substr_match.rank, 6.0);
    assert_eq!(substr_match.match_reason, MatchReason::SubstringSymbol);

    // Dependency neighbor must have rank 3.0
    let neighbor_match = results
        .iter()
        .find(|r| r.symbol_name == "execute_tool")
        .expect("Must find 1-hop dependency neighbor execute_tool");
    assert_eq!(neighbor_match.rank, 3.0);
    assert!(matches!(
        neighbor_match.match_reason,
        MatchReason::DependencyNeighbor { .. }
    ));
}

#[test]
fn test_graph_dependency_neighbor_included_in_context() {
    let indexer = setup_test_indexer();
    let engine = RetrievalEngine::new(&indexer);

    let query = ContextQuery {
        query: "run_agent".to_string(),
        token_budget: 40_000,
        depth: 0,
        budget_tier: ContextBudgetTier::LocalStandard,
    };

    let results = engine.search(&query);
    let has_imported_neighbor = results.iter().any(|r| {
        r.file_path == "src/tools/runtime.rs"
            && matches!(r.match_reason, MatchReason::DependencyNeighbor { ref from_file } if from_file == "src/main.rs")
    });

    assert!(
        has_imported_neighbor,
        "Context search must pull in 1-hop dependency neighbors from import_edges"
    );
}

#[test]
fn test_budget_tier_local_lite_enforces_smaller_cap() {
    let indexer = setup_test_indexer();
    let engine = RetrievalEngine::new(&indexer);

    let lite_query = ContextQuery {
        query: "run_agent".to_string(),
        token_budget: 100_000, // Explicitly large request
        depth: 0,
        budget_tier: ContextBudgetTier::LocalLite,
    };

    assert_eq!(lite_query.budget_tier.default_token_budget(), 8_000);
    assert_eq!(lite_query.budget_tier.skeleton_budget(), 2_000);

    let results = engine.search(&lite_query);
    let total_tokens: usize = results.iter().map(|r| r.token_count).sum();
    assert!(
        total_tokens <= 8_000,
        "LocalLite must strictly enforce 8k token ceiling"
    );
}

#[test]
fn test_retrieval_debug_info_explains_selection() {
    let indexer = setup_test_indexer();
    let engine = RetrievalEngine::new(&indexer);

    let query = ContextQuery {
        query: "run_agent".to_string(),
        token_budget: 40_000,
        depth: 0,
        budget_tier: ContextBudgetTier::LocalStandard,
    };

    let results = engine.search(&query);
    let debug_output = format_results_with_debug(&results);

    assert!(
        debug_output.contains("[Reason: ExactSymbol, Score: 10.0"),
        "Debug output must describe ExactSymbol with score 10.0"
    );
    assert!(
        debug_output.contains("[Reason: SubstringSymbol, Score: 6.0"),
        "Debug output must describe SubstringSymbol with score 6.0"
    );
    assert!(
        debug_output.contains("DependencyNeighbor"),
        "Debug output must describe DependencyNeighbor"
    );
}
