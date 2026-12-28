//! Local-first web scraping and Fit-Markdown extraction pipeline.

pub mod bm25;
pub mod cache;
pub mod extract;
pub mod fence;
pub mod fetch;
pub mod pruning;
pub mod quality;
pub mod robots;
mod table;

pub use cache::WebCache;
pub use extract::{FitMarkdownOutput, WebFetchMode, extract_fit_markdown};
pub use fetch::{FetchedDocument, llms_txt_candidate, rewrite_raw_friendly_url, safe_fetch};
pub use pruning::WebCitation;
pub use quality::ExtractionQuality;

/// Fetch a URL safely and run the full Fit-Markdown pipeline.
pub async fn fetch_and_extract(
    url: &str,
    query: Option<&str>,
    mode: WebFetchMode,
    model_ctx_tokens: usize,
) -> anyhow::Result<FitMarkdownOutput> {
    let cache = WebCache::open_default();
    let doc = safe_fetch(url, &cache).await?;
    let mut output = extract_fit_markdown(
        &doc.body,
        &doc.final_url,
        doc.status_code,
        doc.content_type.as_deref(),
        query,
        mode,
        model_ctx_tokens,
    );
    output.from_cache = doc.from_cache;
    Ok(output)
}
