//! Iterative Git diff reviewer.
//!
//! `gix` (gitoxide) resolves the base/head trees and enumerates changed
//! blobs; added lines are then scanned for unsafe patterns and enriched with
//! the enclosing symbol from [`crate::context::indexer`], so every finding
//! points at a file, a line, and the function that owns it.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::context::indexer::parse_rust_file;

/// How serious a review finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    /// Short lowercase label used in CLI output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// A single line-level review finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub file: String,
    pub line: u32,
    pub severity: Severity,
    pub message: String,
    /// Enclosing symbol (function/impl) the line belongs to, when detectable.
    pub symbol: Option<String>,
    /// A replacement suggestion for the offending line.
    pub suggested_patch: Option<String>,
}

impl ReviewComment {
    /// Render the finding as a GitHub-flavoured review body line.
    pub fn render(&self) -> String {
        let symbol = self
            .symbol
            .as_deref()
            .map(|name| format!(" in `{name}`"))
            .unwrap_or_default();
        format!(
            "[{}] {}:{}{}: {}",
            self.severity.as_str(),
            self.file,
            self.line,
            symbol,
            self.message
        )
    }
}

/// Review the diff between `base_ref` and `head_ref` in `repo_path`.
pub fn review_diff(
    repo_path: &Path,
    base_ref: &str,
    head_ref: &str,
) -> anyhow::Result<Vec<ReviewComment>> {
    let repo = gix::open(repo_path)
        .map_err(|err| anyhow::anyhow!("failed to open git repository: {err}"))?;

    let base_tree = repo
        .rev_parse_single(base_ref)
        .map_err(|err| anyhow::anyhow!("cannot resolve base ref `{base_ref}`: {err}"))?
        .object()
        .map_err(|err| anyhow::anyhow!("cannot load base object: {err}"))?
        .peel_to_tree()
        .map_err(|err| anyhow::anyhow!("base ref `{base_ref}` is not a tree-ish: {err}"))?;

    let head_tree = repo
        .rev_parse_single(head_ref)
        .map_err(|err| anyhow::anyhow!("cannot resolve head ref `{head_ref}`: {err}"))?
        .object()
        .map_err(|err| anyhow::anyhow!("cannot load head object: {err}"))?
        .peel_to_tree()
        .map_err(|err| anyhow::anyhow!("head ref `{head_ref}` is not a tree-ish: {err}"))?;

    let changes = repo
        .diff_tree_to_tree(Some(&base_tree), Some(&head_tree), None)
        .map_err(|err| anyhow::anyhow!("failed to diff trees: {err}"))?;

    let mut comments = Vec::new();
    for change in changes {
        let file = change.location().to_string();
        let (before, after) = match &change {
            gix::object::tree::diff::ChangeDetached::Addition { id, .. } => {
                let Some(after) = blob_text(&repo, *id)? else {
                    continue;
                };
                (String::new(), after)
            }
            gix::object::tree::diff::ChangeDetached::Modification {
                previous_id, id, ..
            } => {
                let (Some(before), Some(after)) =
                    (blob_text(&repo, *previous_id)?, blob_text(&repo, *id)?)
                else {
                    continue;
                };
                (before, after)
            }
            _ => continue,
        };

        if before == after || !is_reviewable(&file) {
            continue;
        }

        let symbols = parse_rust_file(&after, &file);
        for (line, text) in added_lines(&before, &after) {
            let symbol = symbols
                .iter()
                .find(|sym| line >= sym.line_start && line <= sym.line_end)
                .map(|sym| sym.symbol_name.clone());
            comments.extend(classify_line(&file, line, &text, symbol));
        }
    }

    comments.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    Ok(comments)
}

/// Read a git object as text, returning `None` for trees and submodules.
fn blob_text(repo: &gix::Repository, id: gix::ObjectId) -> anyhow::Result<Option<String>> {
    let object = repo
        .find_object(id)
        .map_err(|err| anyhow::anyhow!("cannot read object {id}: {err}"))?;
    match object.try_into_blob() {
        Ok(blob) => Ok(Some(String::from_utf8_lossy(&blob.data).to_string())),
        Err(_) => Ok(None),
    }
}

/// Review only human-authored source files.
fn is_reviewable(file: &str) -> bool {
    const EXTS: &[&str] = &[
        "rs", "toml", "yaml", "yml", "json", "md", "sh", "py", "ts", "tsx", "js", "jsx", "go", "c",
        "h", "cpp", "hpp",
    ];
    let extension = Path::new(file)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    EXTS.contains(&extension)
}

/// Scan one added line and produce findings for known unsafe patterns.
fn classify_line(file: &str, line: u32, text: &str, symbol: Option<String>) -> Vec<ReviewComment> {
    let mut findings = Vec::new();

    if text.contains(".unwrap()") || text.contains(".expect(") {
        findings.push(ReviewComment {
            file: file.to_string(),
            line,
            severity: Severity::Error,
            message: "Panic on error path; propagate with `?` instead.".to_string(),
            symbol: symbol.clone(),
            suggested_patch: Some(
                text.replace(".unwrap()", "?")
                    .replace(".expect(", "?/* ")
                    .trim_end()
                    .to_string(),
            ),
        });
    }

    if let Some(kind) = hardcoded_secret(text) {
        findings.push(ReviewComment {
            file: file.to_string(),
            line,
            severity: Severity::Error,
            message: format!(
                "Hardcoded {kind} detected; load it from the environment or OS keyring."
            ),
            symbol,
            suggested_patch: Some("let value = std::env::var(\"SECRET_NAME\")?;".to_string()),
        });
    }

    findings
}

/// Detect obviously committed credentials.
fn hardcoded_secret(text: &str) -> Option<&'static str> {
    const MARKERS: &[(&str, &str)] = &[
        ("ghp_", "GitHub token"),
        ("gho_", "GitHub OAuth token"),
        ("sk-", "API key"),
        ("AKIA", "AWS access key"),
        ("BEGIN RSA PRIVATE KEY", "private key"),
        ("BEGIN OPENSSH PRIVATE KEY", "private key"),
    ];
    for (marker, kind) in MARKERS {
        if text.contains(marker) {
            return Some(kind);
        }
    }

    let lowered = text.to_ascii_lowercase();
    if (lowered.contains("password") || lowered.contains("secret") || lowered.contains("api_key"))
        && lowered.contains('=')
        && lowered.contains('"')
    {
        return Some("credential");
    }
    None
}

/// Compute the one-based line numbers present in `new` but absent from `old`.
///
/// Uses an LCS table for a line-accurate diff and falls back to "every line is
/// new" when the files are too large for the quadratic table.
pub fn added_lines(old: &str, new: &str) -> Vec<(u32, String)> {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();

    if old_lines.is_empty() {
        return numbered(&new_lines, 0);
    }
    if old_lines.len().saturating_mul(new_lines.len()) > 4_000_000 {
        return numbered(&new_lines, 0);
    }

    let rows = old_lines.len() + 1;
    let cols = new_lines.len() + 1;
    let mut table = vec![0_u32; rows * cols];
    for i in (0..old_lines.len()).rev() {
        for j in (0..new_lines.len()).rev() {
            let value = if old_lines[i] == new_lines[j] {
                table[(i + 1) * cols + (j + 1)] + 1
            } else {
                table[(i + 1) * cols + j].max(table[i * cols + (j + 1)])
            };
            table[i * cols + j] = value;
        }
    }

    let mut added = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old_lines.len() && j < new_lines.len() {
        if old_lines[i] == new_lines[j] {
            i += 1;
            j += 1;
        } else if table[(i + 1) * cols + j] >= table[i * cols + (j + 1)] {
            // The old line was deleted; it cannot be an addition.
            i += 1;
        } else {
            added.push((
                u32::try_from(j + 1).unwrap_or(u32::MAX),
                new_lines[j].to_string(),
            ));
            j += 1;
        }
    }
    while j < new_lines.len() {
        added.push((
            u32::try_from(j + 1).unwrap_or(u32::MAX),
            new_lines[j].to_string(),
        ));
        j += 1;
    }
    added
}

fn numbered(lines: &[&str], offset: usize) -> Vec<(u32, String)> {
    lines
        .iter()
        .enumerate()
        .map(|(idx, line)| {
            (
                u32::try_from(idx + 1 + offset).unwrap_or(u32::MAX),
                (*line).to_string(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_lines_reports_only_new_lines() {
        let old = "a\nb\nc\n";
        let new = "a\nB\nc\nd\n";
        let added = added_lines(old, new);
        assert_eq!(added.len(), 2);
        assert_eq!(added[0], (2, "B".to_string()));
        assert_eq!(added[1], (4, "d".to_string()));
    }

    #[test]
    fn hardcoded_secret_flags_tokens_and_assignments() {
        assert!(hardcoded_secret("let token = \"ghp_abc\";").is_some());
        assert!(hardcoded_secret("api_key = \"abc\"").is_some());
        assert!(hardcoded_secret("let x = 1;").is_none());
    }

    #[test]
    fn classify_line_flags_unwrap_with_suggestion() {
        let findings = classify_line("src/a.rs", 7, "    let x = foo().unwrap();", None);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].severity, Severity::Error);
        assert_eq!(findings[0].line, 7);
        assert!(findings[0].message.contains("propagate"));
    }
}
