//! Structural symbol indexer with a SQLite symbol cache.
//!
//! File discovery uses `ignore` (so `.gitignore` is honoured), content scans
//! use `grep-searcher`, and symbol extraction walks the concrete syntax tree
//! through `ast-grep-core` with the `tree-sitter-rust` grammar. SHA-256-based
//! incremental invalidation avoids re-parsing unchanged files.

use std::path::{Path, PathBuf};

use ast_grep_core::matcher::PatternBuilder;
use ast_grep_core::tree_sitter::{LanguageExt, StrDoc, TSLanguage};
use ast_grep_core::{AstGrep, Doc, Language, Node, Pattern, PatternError};
use grep_regex::RegexMatcherBuilder;
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkMatch};
use rusqlite::{Connection, Result as SqlResult, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A single extracted symbol from the codebase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolNode {
    pub file_path: String,
    pub symbol_name: String,
    pub symbol_kind: String, // "fn" | "struct" | "enum" | "trait" | "impl" | "mod" | "use"
    pub signature: String,   // Body-elided source (Level 0 skeleton)
    pub line_start: u32,
    pub line_end: u32,
    pub doc_comment: Option<String>,
}

/// A raw text hit produced by `grep-searcher` content scans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentMatch {
    pub file_path: String,
    pub line: u64,
    pub text: String,
}

/// The main indexer — builds and queries the symbol cache.
pub struct Indexer {
    conn: Connection,
    workspace_root: PathBuf,
}

impl std::fmt::Debug for Indexer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Indexer")
            .field("workspace_root", &self.workspace_root)
            .finish_non_exhaustive()
    }
}

impl Indexer {
    /// SQL schema for the symbol cache and import edge tables.
    const SCHEMA: &'static str = r#"
        CREATE TABLE IF NOT EXISTS symbol_cache (
            file_path    TEXT NOT NULL,
            file_hash    TEXT NOT NULL,
            indexed_at   INTEGER NOT NULL,
            PRIMARY KEY  (file_path)
        );

        CREATE TABLE IF NOT EXISTS symbols (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            file_path    TEXT NOT NULL,
            symbol_name  TEXT NOT NULL,
            symbol_kind  TEXT NOT NULL,
            signature    TEXT NOT NULL,
            line_start   INTEGER NOT NULL,
            line_end     INTEGER NOT NULL,
            doc_comment  TEXT
        );

        CREATE INDEX IF NOT EXISTS idx_symbols_name ON symbols(symbol_name);
        CREATE INDEX IF NOT EXISTS idx_symbols_file ON symbols(file_path);

        CREATE TABLE IF NOT EXISTS import_edges (
            id           INTEGER PRIMARY KEY AUTOINCREMENT,
            from_file    TEXT NOT NULL,
            to_path      TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_import_edges_from ON import_edges(from_file);

        PRAGMA journal_mode=WAL;
        PRAGMA synchronous=NORMAL;
    "#;

    /// Open or create an indexer backed by the given SQLite connection.
    pub fn new(conn: Connection, workspace_root: impl Into<PathBuf>) -> SqlResult<Self> {
        conn.execute_batch(Self::SCHEMA)?;
        Ok(Self {
            conn,
            workspace_root: workspace_root.into(),
        })
    }

    /// Walk the workspace and index all `.rs` files, skipping unchanged files.
    pub fn index_workspace(&mut self) -> Result<IndexStats, Box<dyn std::error::Error>> {
        let mut stats = IndexStats::default();
        let walker = ignore::WalkBuilder::new(&self.workspace_root)
            .hidden(true)
            .git_ignore(true)
            .build();

        for entry in walker.flatten() {
            if !entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let path_str = path.to_string_lossy().to_string();
            let source = match std::fs::read_to_string(path) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let hash = sha256_hex(&source);
            if self.is_cached(&path_str, &hash)? {
                stats.skipped += 1;
                continue;
            }
            let symbols = parse_rust_file(&source, &path_str);
            let import_edges = extract_import_edges(&source, &path_str);
            self.store_file_symbols(&path_str, &hash, &symbols, &import_edges)?;
            stats.indexed += 1;
            stats.symbols_found += symbols.len();
        }
        Ok(stats)
    }

    /// Find symbols by name (exact match). Fast: uses SQLite index on `symbol_name`.
    pub fn find_symbol(&self, name: &str) -> Vec<SymbolNode> {
        let mut stmt = match self.conn.prepare(
            "SELECT file_path, symbol_name, symbol_kind, signature, line_start, line_end, doc_comment
             FROM symbols WHERE symbol_name = ?1"
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![name], |row| {
            Ok(SymbolNode {
                file_path: row.get(0)?,
                symbol_name: row.get(1)?,
                symbol_kind: row.get(2)?,
                signature: row.get(3)?,
                line_start: row.get(4)?,
                line_end: row.get(5)?,
                doc_comment: row.get(6)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// Find symbols where the name contains `substr` (case-insensitive LIKE query).
    pub fn search_symbols(&self, substr: &str) -> Vec<SymbolNode> {
        let pattern = format!("%{}%", substr);
        let mut stmt = match self.conn.prepare(
            "SELECT file_path, symbol_name, symbol_kind, signature, line_start, line_end, doc_comment
             FROM symbols WHERE symbol_name LIKE ?1 COLLATE NOCASE LIMIT 50"
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![pattern], |row| {
            Ok(SymbolNode {
                file_path: row.get(0)?,
                symbol_name: row.get(1)?,
                symbol_kind: row.get(2)?,
                signature: row.get(3)?,
                line_start: row.get(4)?,
                line_end: row.get(5)?,
                doc_comment: row.get(6)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// Find 1-hop dependency neighbor symbols of a file from `import_edges`.
    /// Bounded by per-target limit (15) and total limit (45) before budget enforcement.
    pub fn find_dependency_neighbors(&self, file_path: &str) -> Vec<SymbolNode> {
        let mut stmt = match self
            .conn
            .prepare("SELECT to_path FROM import_edges WHERE from_file = ?1 LIMIT 10")
        {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let target_imports: Vec<String> = stmt
            .query_map(params![file_path], |row| row.get::<_, String>(0))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default();

        let mut results = Vec::new();
        let total_limit = 45;

        for target in target_imports {
            if results.len() >= total_limit {
                break;
            }
            let module_fragment = target.replace("::", "/");
            let leaf = module_fragment.split('/').next_back().unwrap_or(&target);
            let pattern = format!("%{}%", leaf);

            let mut sym_stmt = match self.conn.prepare(
                "SELECT file_path, symbol_name, symbol_kind, signature, line_start, line_end, doc_comment
                 FROM symbols WHERE file_path LIKE ?1 COLLATE NOCASE LIMIT 15"
            ) {
                Ok(s) => s,
                Err(_) => continue,
            };

            let syms: Vec<SymbolNode> = sym_stmt
                .query_map(params![pattern], |row| {
                    Ok(SymbolNode {
                        file_path: row.get(0)?,
                        symbol_name: row.get(1)?,
                        symbol_kind: row.get(2)?,
                        signature: row.get(3)?,
                        line_start: row.get(4)?,
                        line_end: row.get(5)?,
                        doc_comment: row.get(6)?,
                    })
                })
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default();

            for s in syms {
                if !results.iter().any(|existing: &SymbolNode| {
                    existing.file_path == s.file_path && existing.symbol_name == s.symbol_name
                }) {
                    results.push(s);
                    if results.len() >= total_limit {
                        break;
                    }
                }
            }
        }

        results
    }

    /// Find symbols where doc comments contain `query_term` (case-insensitive LIKE query).
    pub fn search_doc_comments(&self, query_term: &str) -> Vec<SymbolNode> {
        let pattern = format!("%{}%", query_term);
        let mut stmt = match self.conn.prepare(
            "SELECT file_path, symbol_name, symbol_kind, signature, line_start, line_end, doc_comment
             FROM symbols WHERE doc_comment LIKE ?1 COLLATE NOCASE LIMIT 20"
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![pattern], |row| {
            Ok(SymbolNode {
                file_path: row.get(0)?,
                symbol_name: row.get(1)?,
                symbol_kind: row.get(2)?,
                signature: row.get(3)?,
                line_start: row.get(4)?,
                line_end: row.get(5)?,
                doc_comment: row.get(6)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// List all symbols (for PageRank computation). Returns file_path + symbol_name pairs.
    pub fn list_all_symbols(&self) -> Vec<(String, String)> {
        let mut stmt = match self
            .conn
            .prepare("SELECT file_path, symbol_name FROM symbols")
        {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// Fast `.gitignore`-respecting content search over the workspace root.
    ///
    /// Walks files with `ignore` and scans them with `grep-searcher`, so a
    /// pattern search never needs a full symbol re-index.
    pub fn search_content(
        &self,
        pattern: &str,
        max_results: usize,
    ) -> anyhow::Result<Vec<ContentMatch>> {
        let matcher = RegexMatcherBuilder::new()
            .case_insensitive(true)
            .build(pattern)
            .map_err(|err| anyhow::anyhow!("invalid search pattern: {err}"))?;
        let mut searcher = SearcherBuilder::new()
            .binary_detection(BinaryDetection::quit(b'\x00'))
            .build();
        let walker = ignore::WalkBuilder::new(&self.workspace_root)
            .hidden(true)
            .git_ignore(true)
            // Honour `.gitignore` even when the root is not itself a git repo.
            .require_git(false)
            .build();

        let mut matches = Vec::new();
        for entry in walker.flatten() {
            if matches.len() >= max_results {
                break;
            }
            let path = entry.path();
            let is_file = entry.file_type().map(|ft| ft.is_file()).unwrap_or(false);
            if !is_file || !is_searchable_file(path) {
                continue;
            }
            let mut sink = ContentSink {
                file_path: path.to_string_lossy().to_string(),
                limit: max_results,
                matches: &mut matches,
            };
            // One unreadable or binary file must not abort the whole scan.
            let _ = searcher.search_path(&matcher, path, &mut sink);
        }
        Ok(matches)
    }

    fn is_cached(&self, file_path: &str, hash: &str) -> SqlResult<bool> {
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT file_hash FROM symbol_cache WHERE file_path = ?1",
                params![file_path],
                |row| row.get(0),
            )
            .ok();
        Ok(existing.as_deref() == Some(hash))
    }

    /// Public wrapper for tests — same as `store_file_symbols` but pub.
    pub fn store_file_symbols_pub(
        &mut self,
        file_path: &str,
        hash: &str,
        symbols: &[SymbolNode],
        import_edges: &[(String, String)],
    ) -> SqlResult<()> {
        self.store_file_symbols(file_path, hash, symbols, import_edges)
    }

    fn store_file_symbols(
        &mut self,
        file_path: &str,
        hash: &str,
        symbols: &[SymbolNode],
        import_edges: &[(String, String)],
    ) -> SqlResult<()> {
        let tx = self.conn.transaction()?;
        // Remove stale data for this file
        tx.execute(
            "DELETE FROM symbols WHERE file_path = ?1",
            params![file_path],
        )?;
        tx.execute(
            "DELETE FROM import_edges WHERE from_file = ?1",
            params![file_path],
        )?;
        tx.execute(
            "DELETE FROM symbol_cache WHERE file_path = ?1",
            params![file_path],
        )?;

        // Insert new symbols
        for sym in symbols {
            tx.execute(
                "INSERT INTO symbols (file_path, symbol_name, symbol_kind, signature, line_start, line_end, doc_comment)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    sym.file_path, sym.symbol_name, sym.symbol_kind,
                    sym.signature, sym.line_start, sym.line_end, sym.doc_comment
                ],
            )?;
        }

        // Insert import edges for dependency graph
        for (from, to_path) in import_edges {
            tx.execute(
                "INSERT INTO import_edges (from_file, to_path) VALUES (?1, ?2)",
                params![from, to_path],
            )?;
        }

        // Update cache entry
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        tx.execute(
            "INSERT INTO symbol_cache (file_path, file_hash, indexed_at) VALUES (?1, ?2, ?3)",
            params![file_path, hash, now],
        )?;
        tx.commit()
    }

    /// Export the import graph as a Graphviz DOT string.
    /// The caller is responsible for writing to misc/architecture_YYYY-MM-DD.dot
    pub fn export_dot_graph(&self) -> String {
        // Minimal DOT representation from import_edges table
        let mut stmt = match self
            .conn
            .prepare("SELECT from_file, to_path FROM import_edges LIMIT 500")
        {
            Ok(s) => s,
            Err(_) => return "digraph G {}".to_string(),
        };
        let edges: Vec<(String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map(|r| r.flatten().collect())
            .unwrap_or_default();

        let mut dot = String::from("digraph helix_imports {\n  rankdir=LR;\n");
        for (from, to) in &edges {
            let from_short = from.split('/').next_back().unwrap_or(from);
            let to_short = to.split("::").last().unwrap_or(to);
            dot.push_str(&format!("  \"{}\" -> \"{}\";\n", from_short, to_short));
        }
        dot.push_str("}\n");
        dot
    }
}

/// Collects matched lines from a `grep-searcher` scan, stopping at `limit`.
struct ContentSink<'a> {
    file_path: String,
    limit: usize,
    matches: &'a mut Vec<ContentMatch>,
}

impl Sink for ContentSink<'_> {
    type Error = std::io::Error;

    fn matched(
        &mut self,
        _searcher: &Searcher,
        matched: &SinkMatch<'_>,
    ) -> Result<bool, Self::Error> {
        let text = String::from_utf8_lossy(matched.bytes())
            .trim_end()
            .to_string();
        self.matches.push(ContentMatch {
            file_path: self.file_path.clone(),
            line: matched.line_number().unwrap_or_default(),
            text,
        });
        Ok(self.matches.len() < self.limit)
    }
}

/// Skip files that are too large or obviously binary for a text scan.
fn is_searchable_file(path: &Path) -> bool {
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() <= MAX_BYTES)
        .unwrap_or(false)
}

/// Minimal `ast-grep` language binding for Rust, backed by `tree-sitter-rust`.
#[derive(Debug, Clone, Copy)]
pub struct RustLanguage;

impl RustLanguage {
    fn ts_language(self) -> TSLanguage {
        tree_sitter_rust::LANGUAGE.into()
    }
}

impl Language for RustLanguage {
    fn kind_to_id(&self, kind: &str) -> u16 {
        self.ts_language().id_for_node_kind(kind, true)
    }

    fn field_to_id(&self, field: &str) -> Option<u16> {
        self.ts_language()
            .field_id_for_name(field)
            .map(|id| id.get())
    }

    fn build_pattern(&self, builder: &PatternBuilder) -> Result<Pattern, PatternError> {
        builder.build(|src| StrDoc::try_new(src, *self))
    }
}

impl LanguageExt for RustLanguage {
    fn get_ts_language(&self) -> TSLanguage {
        self.ts_language()
    }
}

/// Parse a Rust source file and extract its symbols structurally.
///
/// Walks the concrete syntax tree via `ast-grep-core` rather than matching
/// text, so nested `impl` items and malformed files are handled the same way
/// the compiler sees them.
pub fn parse_rust_file(source: &str, file_path: &str) -> Vec<SymbolNode> {
    let root: AstGrep<StrDoc<RustLanguage>> = RustLanguage.ast_grep(source);

    let mut symbols = Vec::new();
    for node in root.root().dfs() {
        let symbol_kind = match node.kind().as_ref() {
            "function_item" => "fn",
            "struct_item" => "struct",
            "enum_item" => "enum",
            "trait_item" => "trait",
            "impl_item" => "impl",
            "mod_item" => "mod",
            "use_declaration" => "use",
            _ => continue,
        };

        let text = node.text().to_string();
        let symbol_name = match node.field("name") {
            Some(name) => name.text().to_string(),
            None => text.lines().next().unwrap_or("impl ?").trim().to_string(),
        };

        symbols.push(SymbolNode {
            file_path: file_path.to_string(),
            symbol_name,
            symbol_kind: symbol_kind.to_string(),
            signature: build_signature(&node, &text),
            line_start: one_based_line(node.start_pos().line()),
            line_end: one_based_line(node.end_pos().line()),
            doc_comment: None,
        });
    }

    symbols
}

/// Extract import edges for every `use` declaration in a Rust source file.
///
/// Returns `(from_file, to_path)` pairs where `to_path` is the literal import
/// path text (`std::collections::HashMap`, `crate::context::Indexer`, ...).
pub fn extract_import_edges(source: &str, file_path: &str) -> Vec<(String, String)> {
    let root: AstGrep<StrDoc<RustLanguage>> = RustLanguage.ast_grep(source);

    root.root()
        .dfs()
        .filter(|node| node.kind() == "use_declaration")
        .filter_map(|node| {
            let text = node.text();
            let clean = text
                .trim_start_matches("use ")
                .trim_end_matches(';')
                .trim()
                .to_string();
            (!clean.is_empty()).then(|| (file_path.to_string(), clean))
        })
        .collect()
}

/// Build a body-elided signature for a symbol node.
fn build_signature<D: Doc>(node: &Node<'_, D>, text: &str) -> String {
    let body = node.children().find(|child| {
        matches!(
            child.kind().as_ref(),
            "block" | "declaration_list" | "enum_variant_list" | "field_declaration_list"
        )
    });

    match body {
        Some(body) => {
            let node_start = node.range().start;
            let body_start = body.range().start.saturating_sub(node_start);
            let body_end = body.range().end.saturating_sub(node_start);
            crate::context::skeleton::elide_body(text, body_start, body_end)
        }
        None => text.to_string(),
    }
}

/// Convert a zero-based syntax-tree row to the one-based line users see.
fn one_based_line(row: usize) -> u32 {
    u32::try_from(row).unwrap_or(u32::MAX).saturating_add(1)
}

/// Compute SHA-256 hex digest of a string.
fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

/// Statistics from an indexing run.
#[derive(Debug, Default)]
pub struct IndexStats {
    pub indexed: usize,
    pub skipped: usize,
    pub symbols_found: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn in_memory_indexer() -> Indexer {
        let conn = Connection::open_in_memory().unwrap();
        Indexer::new(conn, ".").unwrap()
    }

    #[test]
    fn test_parse_rust_file_finds_functions() {
        let source = r#"
pub fn hello_world(name: &str) -> String {
    format!("Hello, {}!", name)
}

pub struct Greeter {
    pub name: String,
}
"#;
        let symbols = parse_rust_file(source, "test.rs");
        assert!(
            symbols
                .iter()
                .any(|s| s.symbol_name == "hello_world" && s.symbol_kind == "fn"),
            "Must find function hello_world"
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.symbol_name == "Greeter" && s.symbol_kind == "struct"),
            "Must find struct Greeter"
        );
    }

    #[test]
    fn test_parse_partial_code_no_panic() {
        // Tree-sitter must tolerate broken/incomplete code
        let broken = "fn foo(x: i32) -> { let y =";
        let symbols = parse_rust_file(broken, "broken.rs");
        // Should not panic — result may be empty or partial
        let _ = symbols; // just verify no panic
    }

    #[test]
    fn test_find_symbol_round_trip() {
        let mut indexer = in_memory_indexer();
        let source = "pub fn my_target_fn(x: u32) -> u32 { x + 1 }";
        let symbols = parse_rust_file(source, "src/test.rs");
        indexer
            .store_file_symbols("src/test.rs", "abc123", &symbols, &[])
            .unwrap();
        let found = indexer.find_symbol("my_target_fn");
        assert!(!found.is_empty(), "Must find my_target_fn after storing");
        assert_eq!(found[0].symbol_kind, "fn");
    }

    #[test]
    fn test_incremental_skip_unchanged() {
        let source = "pub fn stable_fn() {}";
        let hash = "fixed_hash_abc";
        let mut indexer = in_memory_indexer();
        let symbols = parse_rust_file(source, "src/stable.rs");
        indexer
            .store_file_symbols("src/stable.rs", hash, &symbols, &[])
            .unwrap();
        // Second call with same hash should say "cached"
        assert!(
            indexer.is_cached("src/stable.rs", hash).unwrap(),
            "Same-hash file must be detected as cached"
        );
        assert!(
            !indexer
                .is_cached("src/stable.rs", "different_hash")
                .unwrap(),
            "Different hash must not be cached"
        );
    }

    #[test]
    fn benchmark_symbol_lookup_under_3s() {
        // Validates the <3s SLA from Phase 08 success metrics
        let mut indexer = in_memory_indexer();
        let source = "pub fn target_function(x: u32, y: u32) -> u32 { x + y }";
        let symbols = parse_rust_file(source, "src/benchmark_target.rs");
        indexer
            .store_file_symbols("src/benchmark_target.rs", "bench_hash", &symbols, &[])
            .unwrap();

        let start = std::time::Instant::now();
        let found = indexer.find_symbol("target_function");
        let elapsed = start.elapsed();

        assert!(!found.is_empty(), "Symbol must be found");
        assert!(
            elapsed.as_secs() < 3,
            "Symbol lookup must complete in <3s, got {:?}",
            elapsed
        );
    }

    #[test]
    fn test_search_content_respects_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".gitignore"), "ignored.rs\n").unwrap();
        std::fs::write(dir.path().join("kept.rs"), "fn needle_here() {}\n").unwrap();
        std::fs::write(dir.path().join("ignored.rs"), "fn needle_here() {}\n").unwrap();

        let conn = Connection::open_in_memory().unwrap();
        let indexer = Indexer::new(conn, dir.path()).unwrap();
        let hits = indexer.search_content("needle_here", 10).unwrap();

        assert_eq!(hits.len(), 1, "gitignored files must be skipped");
        assert!(hits[0].file_path.ends_with("kept.rs"));
        assert_eq!(hits[0].line, 1);
        assert!(hits[0].text.contains("needle_here"));
    }

    #[test]
    fn test_search_content_honours_result_limit() {
        let dir = tempfile::tempdir().unwrap();
        let body: String = (0..10)
            .map(|i| format!("fn repeated_{i}() {{}}\n"))
            .collect();
        std::fs::write(dir.path().join("many.rs"), body).unwrap();

        let conn = Connection::open_in_memory().unwrap();
        let indexer = Indexer::new(conn, dir.path()).unwrap();
        let hits = indexer.search_content("repeated_", 3).unwrap();

        assert_eq!(hits.len(), 3, "search must stop at max_results");
    }

    #[test]
    fn test_parse_rust_file_extracts_impl_and_use_symbols() {
        let source = r#"
use std::fmt;

impl Greeter {
    pub fn greet(&self) -> String {
        "hi".to_string()
    }
}
"#;
        let symbols = parse_rust_file(source, "src/nested.rs");
        assert!(
            symbols
                .iter()
                .any(|s| s.symbol_kind == "impl" && s.symbol_name.starts_with("impl")),
            "impl blocks must be captured: {symbols:?}"
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.symbol_kind == "fn" && s.symbol_name == "greet"),
            "nested functions inside impl blocks must be captured"
        );
        assert!(
            symbols.iter().any(|s| s.symbol_kind == "use"),
            "use declarations must be captured"
        );
    }

    #[test]
    fn test_parse_rust_file_elides_bodies_and_sets_lines() {
        let source = "pub fn alpha() {\n    let x = 1;\n}\n";
        let symbols = parse_rust_file(source, "src/alpha.rs");
        let alpha = symbols
            .iter()
            .find(|s| s.symbol_name == "alpha")
            .expect("alpha must be indexed");
        assert_eq!(alpha.line_start, 1);
        assert_eq!(alpha.line_end, 3);
        assert!(
            !alpha.signature.contains("let x = 1;"),
            "signature must elide the body: {}",
            alpha.signature
        );
    }

    #[test]
    fn test_extract_import_edges_basic() {
        let source = r#"
use std::collections::HashMap;
use crate::context::Indexer;
use tokio::runtime::Runtime;
"#;
        let edges = extract_import_edges(source, "src/main.rs");
        assert_eq!(edges.len(), 3, "Must extract all 3 use declarations");
        assert!(
            edges
                .iter()
                .any(|(f, p)| f == "src/main.rs" && p == "std::collections::HashMap"),
            "Must find std::collections::HashMap import"
        );
        assert!(
            edges
                .iter()
                .any(|(f, p)| f == "src/main.rs" && p == "crate::context::Indexer"),
            "Must find crate::context::Indexer import"
        );
        assert!(
            edges
                .iter()
                .any(|(f, p)| f == "src/main.rs" && p == "tokio::runtime::Runtime"),
            "Must find tokio::runtime::Runtime import"
        );
    }

    #[test]
    fn test_extract_import_edges_no_imports() {
        let source = "fn no_imports() -> i32 { 42 }";
        let edges = extract_import_edges(source, "src/standalone.rs");
        assert!(
            edges.is_empty(),
            "File with no use declarations must produce zero edges"
        );
    }

    #[test]
    fn test_import_edges_stored_and_queried() {
        let source = r#"
use std::sync::Arc;
use crate::tool::ToolRuntime;
"#;
        let conn = Connection::open_in_memory().unwrap();
        let mut indexer = Indexer::new(conn, ".").unwrap();
        let symbols = parse_rust_file(source, "src/test_imports.rs");
        let edges = extract_import_edges(source, "src/test_imports.rs");
        indexer
            .store_file_symbols("src/test_imports.rs", "hash123", &symbols, &edges)
            .unwrap();

        let dot = indexer.export_dot_graph();
        assert!(
            dot.contains("digraph helix_imports"),
            "DOT graph must have header"
        );
        assert!(
            dot.contains("Arc"),
            "DOT graph must contain imported symbol 'Arc'"
        );
        assert!(
            dot.contains("ToolRuntime"),
            "DOT graph must contain imported symbol 'ToolRuntime'"
        );
        assert!(
            dot.contains("->"),
            "DOT graph must contain at least one arrow (edge)"
        );
    }
}
