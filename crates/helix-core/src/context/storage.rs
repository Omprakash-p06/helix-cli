use super::{ContextEngine, IndexStats, Indexer, MemoryEngine};
use rusqlite::Connection;
impl ContextEngine {
    /// Initialize: open SQLite connections, build/restore symbol index, enable memory layer.
    /// Should be called once at agent startup.
    pub fn initialize(&mut self) -> anyhow::Result<IndexStats> {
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

        if crate::network::offline() {
            self.web_research = None;
            return Ok(stats);
        }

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
}
