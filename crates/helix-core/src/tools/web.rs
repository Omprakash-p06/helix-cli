//! Compact LLM web tools: `web_search` and `web_fetch`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_core::tool_runtime::ToolResult;
use crate::agent_core::web_research::search;
use crate::security::policy::PolicyContext;
use crate::tools::{ConfirmationPolicy, Tool};
use crate::web_research::{WebFetchMode, fetch_and_extract};

const DEFAULT_MAX_RESULTS: usize = 5;
const DEFAULT_MODEL_CTX_TOKENS: usize = 16_384;

/// Input payload for `web_search`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchInput {
    pub query: String,
    #[serde(default)]
    pub max_results: Option<usize>,
    #[serde(default)]
    pub site: Option<String>,
}

/// Input payload for `web_fetch`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebFetchInput {
    pub url: String,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
}

fn run_async<F, T>(fut: F) -> anyhow::Result<T>
where
    F: std::future::Future<Output = anyhow::Result<T>>,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.block_on(fut)
    } else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(fut)
    }
}

fn tool_error_json(error: &str, hint: &str) -> ToolResult {
    ToolResult {
        success: false,
        output: json!({
            "is_error": true,
            "error": error,
            "hint": hint,
        })
        .to_string(),
    }
}

/// Compact web search tool returning clean titles, direct URLs, and snippets.
#[derive(Debug, Default)]
pub struct WebSearchTool;

impl Tool for WebSearchTool {
    fn name(&self) -> String {
        "web_search".to_string()
    }

    fn description(&self) -> String {
        "Call when the user asks for current information, external documentation, or web lookup. Returns clean publisher titles, URLs, and snippets. Example: {\"query\": \"rust gix diff\", \"max_results\": 5, \"site\": \"docs.rs\"}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Search query string."
                },
                "max_results": {
                    "type": "integer",
                    "description": "Maximum results to return (1-10, default 5)."
                },
                "site": {
                    "type": "string",
                    "description": "Optional domain filter such as docs.rs or github.com."
                }
            },
            "required": ["query"],
            "additionalProperties": false
        })
    }

    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        let input: WebSearchInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error_json(
                    &format!("Invalid web_search arguments: {err}"),
                    "Pass {\"query\": \"...\", \"max_results\": 5, \"site\": \"optional.domain\"}",
                );
            }
        };
        let query = input.query.trim();
        if query.is_empty() {
            return tool_error_json(
                "query must not be empty",
                "Provide a non-empty search query.",
            );
        }
        let max_results = input
            .max_results
            .unwrap_or(DEFAULT_MAX_RESULTS)
            .clamp(1, 10);
        let full_query = match input
            .site
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(site) => format!("site:{site} {query}"),
            None => query.to_string(),
        };

        match run_async(search::snippets_with_limit(&full_query, max_results)) {
            Ok(hits) => {
                let results: Vec<Value> = hits
                    .into_iter()
                    .map(|h| {
                        json!({
                            "title": h.title,
                            "url": h.url,
                            "snippet": h.snippet,
                        })
                    })
                    .collect();
                ToolResult {
                    success: true,
                    output: json!({
                        "query": full_query,
                        "count": results.len(),
                        "results": results,
                    })
                    .to_string(),
                }
            }
            Err(err) => tool_error_json(
                &format!("web_search failed: {err}"),
                "Check offline status or retry with a simpler query.",
            ),
        }
    }
}

/// Compact web fetch tool running SSRF/robots guard + Fit-Markdown + BM25 + nonce fence.
#[derive(Debug, Default)]
pub struct WebFetchTool;

impl Tool for WebFetchTool {
    fn name(&self) -> String {
        "web_fetch".to_string()
    }

    fn description(&self) -> String {
        "Call when you need to read a specific web page or documentation URL. Extracts Fit Markdown with BM25 query ranking, citations, and prompt-injection fencing. Example: {\"url\": \"https://docs.rs/reqwest\", \"query\": \"redirect policy\", \"mode\": \"fit\"}.".to_string()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "Public HTTP(S) URL to fetch."
                },
                "query": {
                    "type": "string",
                    "description": "Optional focus query for BM25 Fit-Markdown chunk ranking."
                },
                "mode": {
                    "type": "string",
                    "enum": ["fit", "links", "raw_md"],
                    "description": "Extraction mode: fit (default), links, or raw_md."
                }
            },
            "required": ["url"],
            "additionalProperties": false
        })
    }

    fn execute(
        &self,
        args: Value,
        _dc: &[String],
        _rc: ConfirmationPolicy,
        _ctx: &PolicyContext,
    ) -> ToolResult {
        let input: WebFetchInput = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(err) => {
                return tool_error_json(
                    &format!("Invalid web_fetch arguments: {err}"),
                    "Pass {\"url\": \"https://...\", \"query\": \"optional\", \"mode\": \"fit\"}",
                );
            }
        };

        let mode = match input.mode.as_deref() {
            None => WebFetchMode::Fit,
            Some(raw) => match WebFetchMode::parse(raw) {
                Some(m) => m,
                None => {
                    return tool_error_json(
                        &format!("Unsupported mode '{raw}'"),
                        "Use mode: \"fit\", \"links\", or \"raw_md\".",
                    );
                }
            },
        };

        match run_async(fetch_and_extract(
            &input.url,
            input.query.as_deref(),
            mode,
            DEFAULT_MODEL_CTX_TOKENS,
        )) {
            Ok(out) => ToolResult {
                success: true,
                output: json!({
                    "url": out.url,
                    "status_code": out.status_code,
                    "mode": out.mode,
                    "quality": out.quality,
                    "estimated_tokens": out.estimated_tokens,
                    "from_cache": out.from_cache,
                    "citations": out.citations,
                    "content": out.fenced,
                })
                .to_string(),
            },
            Err(err) => tool_error_json(
                &format!("web_fetch failed: {err}"),
                "Verify the URL is public HTTP(S), allowed by robots.txt, and network is online.",
            ),
        }
    }
}
