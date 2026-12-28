use super::SymbolNode;
use ast_grep_core::matcher::PatternBuilder;
use ast_grep_core::tree_sitter::{LanguageExt, StrDoc, TSLanguage};
use ast_grep_core::{AstGrep, Doc, Language, Node, Pattern, PatternError};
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
