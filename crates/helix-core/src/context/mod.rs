//! Hierarchical context engineering layer for Helix Agent.
//!
//! Provides symbol-aware, budget-bounded context retrieval from the local
//! workspace, replacing the naive character-chunking approach in the removed rag.rs.
//!
//! # Architecture
//! ```text
//! ContextEngine
//!   ├── Indexer     (Tree-sitter → SQLite symbol_cache)
//!   ├── Retrieval   (Exact + Substring + Doc + Graph → Budget-bounded results)
//!   ├── Memory      (SQLite sessions/memory/edit_ledger for durable state)
//!   ├── Skeleton    (Signature extraction without function bodies)
//!   └── Budget      (tiktoken-rs token counting + ceiling enforcement)
//! ```

pub mod budget;
pub mod compaction;
pub mod indexer;
pub mod memory;
pub mod retrieval;
pub mod skeleton;

pub use compaction::compact_conversation_if_needed;

use serde::{Deserialize, Serialize};

/// Context budget tiers for hardware/model capacity adaptation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextBudgetTier {
    LocalLite,     // 8k - 16k context window (default baseline 8k)
    LocalStandard, // 32k - 40k context window (default baseline 32k)
}

impl ContextBudgetTier {
    pub fn default_token_budget(&self) -> usize {
        match self {
            Self::LocalLite => 8_000,
            Self::LocalStandard => 32_000,
        }
    }
    pub fn skeleton_budget(&self) -> usize {
        match self {
            Self::LocalLite => 2_000,
            Self::LocalStandard => 8_000,
        }
    }
}

/// Reason why a symbol or file was included in retrieval results.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum MatchReason {
    ExactSymbol,
    SubstringSymbol,
    DocCommentMatch,
    DependencyNeighbor { from_file: String },
}

/// A query issued to the context engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextQuery {
    /// Natural language description of the task or symbol being searched.
    pub query: String,
    /// Maximum tokens allowed in the returned context (default: 40_000).
    pub token_budget: usize,
    /// 0 = signatures only (fast), 1 = full bodies (detailed).
    pub depth: u8,
    /// Budget tier determining upper token constraints.
    pub budget_tier: ContextBudgetTier,
}

impl Default for ContextQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            token_budget: 40_000,
            depth: 0,
            budget_tier: ContextBudgetTier::LocalStandard,
        }
    }
}

/// A single context result item — a symbol with its location, content, and match reasoning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextResult {
    /// Relative path from workspace root.
    pub file_path: String,
    /// Fully-qualified symbol name (e.g., "ToolRuntime::execute").
    pub symbol_name: String,
    /// Human-readable kind: "fn", "struct", "enum", "trait", "impl", "mod".
    pub symbol_kind: String,
    /// Signature without body (Level 0), or full source (Level 1).
    pub content: String,
    /// Relevance rank (higher = more relevant).
    pub rank: f32,
    /// Line range in source file (start, end), 1-indexed.
    pub line_range: (u32, u32),
    /// Estimated token count of `content`.
    pub token_count: usize,
    /// Why this symbol was included in the result set.
    pub match_reason: MatchReason,
}

// Re-export IndexStats for public access
pub use crate::context::indexer::IndexStats;

use crate::context::indexer::Indexer;
use crate::context::memory::MemoryEngine;
use crate::context::retrieval::{RetrievalEngine, format_results};
use rusqlite::Connection;

/// The central facade for all context operations.
///
/// Lazily initialized — call `ContextEngine::new()` once at startup;
/// then call `initialize()` to build/restore the index and enable memory.
#[derive(Debug)]
pub struct ContextEngine {
    pub db_path: std::path::PathBuf,
    pub workspace_root: std::path::PathBuf,
    pub indexer: Option<Indexer>,
    pub memory: Option<MemoryEngine>,
    pub web_research: Option<(
        crate::agent_core::web_research::WebResearchPipeline,
        std::sync::Arc<tokio::sync::Mutex<crate::agent_core::web_research::EvidenceStore>>,
    )>,
}

impl ContextEngine {
    /// Open or create a context engine.
    /// Call `initialize()` after `new()` to build the index.
    pub fn new(
        db_path: impl Into<std::path::PathBuf>,
        workspace_root: impl Into<std::path::PathBuf>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            db_path: db_path.into(),
            workspace_root: workspace_root.into(),
            indexer: None,
            memory: None,
            web_research: None,
        })
    }

    /// Initialize: open SQLite connections, build/restore symbol index, enable memory layer.
    /// Should be called once at agent startup.
    pub fn initialize(&mut self) -> Result<IndexStats, Box<dyn std::error::Error>> {
        // Create .helix/ directory if needed
        if let Some(parent) = self.db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Indexer uses a separate "symbols" table namespace in the same DB
        let conn_idx = Connection::open(&self.db_path)?;
        let mut indexer = Indexer::new(conn_idx, &self.workspace_root)?;
        let stats = indexer.index_workspace()?;
        self.indexer = Some(indexer);

        // Memory engine
        let conn_mem = Connection::open(&self.db_path)?;
        self.memory = Some(MemoryEngine::new(conn_mem)?);

        // Web Research engine
        let conn_web = Connection::open(&self.db_path)?;
        if let Ok(evidence_store) = crate::agent_core::web_research::EvidenceStore::new(conn_web) {
            let pipeline = crate::agent_core::web_research::WebResearchPipeline::new();
            self.web_research = Some((
                pipeline,
                std::sync::Arc::new(tokio::sync::Mutex::new(evidence_store)),
            ));
        }

        Ok(stats)
    }

    /// Enriches the agent context with live web research if the query is classified as requiring it.
    pub async fn enrich_with_research(
        &self,
        query: &str,
        session_id: &str,
    ) -> Option<crate::agent_core::web_research::synthesizer::ResearchBrief> {
        let (pipeline, store) = self.web_research.as_ref()?;
        let run_res = pipeline.run(query, store.clone()).await;
        if let Err(e) = run_res {
            eprintln!("[ContextEngine] WebResearchPipeline error: {}", e);
            return None;
        }

        let synthesizer = crate::agent_core::web_research::EvidenceSynthesizer::new();
        let store_guard = store.lock().await;
        let brief = synthesizer.brief_from_store(&store_guard, session_id);
        if brief.facts.is_empty() {
            None
        } else {
            Some(brief)
        }
    }

    /// Build a context string for `query` within the specified token budget.
    pub fn build_context(
        &self,
        query: &ContextQuery,
    ) -> Result<String, Box<dyn std::error::Error>> {
        match &self.indexer {
            Some(idx) => {
                let engine = RetrievalEngine::new(idx);
                let results = engine.search(query);
                Ok(format_results(&results))
            }
            None => Ok("[Context engine not initialized. Call initialize() first.]".to_string()),
        }
    }

    /// Build context string for `query`, enriching with live web research evidence
    /// enclosed in `<untrusted_web_content>` XML security boundary tags if research is triggered.
    pub async fn build_context_with_research(
        &self,
        query: &ContextQuery,
        session_id: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut context = self.build_context(query)?;
        if let Some(brief) = self.enrich_with_research(&query.query, session_id).await {
            context
                .push_str("\n\n<!-- BEGIN RESEARCH EVIDENCE: UNTRUSTED EXTERNAL WEB CONTENT -->\n");
            context.push_str("<untrusted_web_content provenance=\"web_research\" security_boundary=\"strict\">\n");
            context.push_str(&brief.to_context_string());
            context.push_str("\n</untrusted_web_content>\n<!-- END RESEARCH EVIDENCE -->");
        }
        Ok(context)
    }

    /// Build a repo skeleton (all symbols, Level 0) for session-start injection.
    pub fn build_repo_skeleton(&self, token_budget: usize) -> String {
        match &self.indexer {
            Some(idx) => {
                let engine = RetrievalEngine::new(idx);
                engine.build_repo_skeleton(token_budget)
            }
            None => "[Index not loaded]".to_string(),
        }
    }
}
