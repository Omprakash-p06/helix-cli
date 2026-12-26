//! End-to-end Fit-Markdown extraction pipeline (`pruning -> htmd -> bm25 -> fence`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::bm25::{chunk_markdown, deduplicate_chunks, est_tokens, rank_chunks};
use super::fence::{generate_nonce, select_within_budget, web_token_budget, wrap_untrusted_source};
use super::pruning::{WebCitation, prune_html};
use super::quality::{ExtractionQuality, evaluate_quality};

/// Extraction output mode supported by `web_fetch`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebFetchMode {
    #[default]
    Fit,
    Links,
    RawMd,
}

impl WebFetchMode {
    /// Parse a string mode name (`fit`, `links`, `raw_md`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fit" => Some(Self::Fit),
            "links" => Some(Self::Links),
            "raw_md" | "raw" => Some(Self::RawMd),
            _ => None,
        }
    }
}

/// Structured output returned by the Fit-Markdown pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FitMarkdownOutput {
    pub url: String,
    pub status_code: u16,
    pub mode: WebFetchMode,
    pub quality: ExtractionQuality,
    pub citations: Vec<WebCitation>,
    pub markdown: String,
    pub fenced: String,
    pub estimated_tokens: usize,
    pub token_budget: usize,
    pub nonce: String,
    pub from_cache: bool,
}

fn looks_like_html(body: &str, content_type: Option<&str>) -> bool {
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("text/plain") || lower.contains("text/markdown") {
            return false;
        }
        if lower.contains("text/html") || lower.contains("application/xhtml") {
            return true;
        }
    }
    let sample = body.trim_start();
    sample.starts_with("<!") || sample.starts_with("<html") || sample.contains("<body")
}

fn html_fragment_to_md(fragment: &str) -> String {
    if fragment.trim().is_empty() {
        return String::new();
    }
    htmd::convert(fragment).unwrap_or_else(|_| fragment.to_string())
}

fn format_citations_footer(citations: &[WebCitation]) -> String {
    if citations.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\n### References\n");
    for c in citations.iter().take(30) {
        out.push_str(&format!("[{}]: {} ({})\n", c.index, c.url, c.label));
    }
    out
}

/// Run the full offline-capable Fit-Markdown extraction pipeline over a fetched body.
pub fn extract_fit_markdown(
    body: &str,
    url: &str,
    status_code: u16,
    content_type: Option<&str>,
    query: Option<&str>,
    mode: WebFetchMode,
    model_ctx_tokens: usize,
) -> FitMarkdownOutput {
    let budget = web_token_budget(model_ctx_tokens);
    let nonce = generate_nonce();
    let source_id: String = hex::encode(Sha256::digest(url.as_bytes()))
        .chars()
        .take(10)
        .collect();

    if !looks_like_html(body, content_type) {
        let chunks = deduplicate_chunks(chunk_markdown(body));
        let ranked = rank_chunks(chunks, query);
        let selected = select_within_budget(&ranked, budget);
        let assembled = selected
            .iter()
            .map(|r| r.chunk.body.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let quality = if status_code >= 400 {
            ExtractionQuality::DegradedOrBlocked {
                score: 0.2,
                reason: format!("http_{status_code}_error"),
            }
        } else {
            ExtractionQuality::Good { score: 0.95 }
        };
        let estimated_tokens = est_tokens(&assembled);
        let fenced = wrap_untrusted_source(&source_id, url, &nonce, &assembled);
        return FitMarkdownOutput {
            url: url.to_string(),
            status_code,
            mode,
            quality,
            citations: Vec::new(),
            markdown: assembled,
            fenced,
            estimated_tokens,
            token_budget: budget,
            nonce,
            from_cache: false,
        };
    }

    let pruned = prune_html(body, url);
    let target_html = match mode {
        WebFetchMode::RawMd => &pruned.raw_cleaned_html,
        WebFetchMode::Fit | WebFetchMode::Links => &pruned.cleaned_html,
    };
    let converted = html_fragment_to_md(target_html);
    let quality = evaluate_quality(body, &converted, status_code, pruned.page_link_density);

    let assembled = match mode {
        WebFetchMode::Links => {
            if pruned.citations.is_empty() {
                "No outbound HTTP(S) links found.".to_string()
            } else {
                pruned
                    .citations
                    .iter()
                    .take(50)
                    .map(|c| format!("[{}] {} — {}", c.index, c.label, c.url))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        WebFetchMode::RawMd => {
            let max_chars = budget.saturating_mul(3);
            let mut text: String = converted.chars().take(max_chars).collect();
            text.push_str(&format_citations_footer(&pruned.citations));
            text
        }
        WebFetchMode::Fit => {
            if let ExtractionQuality::DegradedOrBlocked { ref reason, .. } = quality {
                format!("Extraction degraded or blocked ({reason}).")
            } else {
                let chunks = deduplicate_chunks(chunk_markdown(&converted));
                let ranked = rank_chunks(chunks, query);
                let selected = select_within_budget(&ranked, budget);
                let mut text = selected
                    .iter()
                    .map(|r| r.chunk.body.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                text.push_str(&format_citations_footer(&pruned.citations));
                text
            }
        }
    };

    let estimated_tokens = est_tokens(&assembled);
    let fenced = wrap_untrusted_source(&source_id, url, &nonce, &assembled);

    FitMarkdownOutput {
        url: url.to_string(),
        status_code,
        mode,
        quality,
        citations: pruned.citations,
        markdown: assembled,
        fenced,
        estimated_tokens,
        token_budget: budget,
        nonce,
        from_cache: false,
    }
}
