//! Read-only search results. Publisher URLs are citations, never fetch targets.
use super::sanitize::{escape_breakout_delimiter, is_ssrf_safe};
use crate::network::CheckedRequest;
use scraper::{ElementRef, Html, Selector};
use std::time::Duration;
use url::Url;

#[derive(Debug)]
pub struct Hit {
    pub url: String,
    pub title: String,
    pub snippet: String,
}

fn destination(href: &str) -> Option<String> {
    let mut url = Url::parse("https://duckduckgo.com/")
        .ok()?
        .join(href)
        .ok()?;
    if matches!(url.domain(), Some("duckduckgo.com" | "html.duckduckgo.com"))
        && url.path().trim_end_matches('/') == "/l"
    {
        let (_, target) = url.query_pairs().find(|(key, _)| key == "uddg")?;
        url = Url::parse(&target).ok()?;
    }
    let host = url.domain()?.trim_end_matches('.');
    if !host.contains('.')
        || host == "duckduckgo.com"
        || host.ends_with(".duckduckgo.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || !is_ssrf_safe(url.as_str())
    {
        return None;
    }
    url.set_fragment(None);
    Some(url.into())
}

fn plain(node: ElementRef<'_>, limit: usize) -> Option<String> {
    if node
        .descendants()
        .filter_map(ElementRef::wrap)
        .any(|el| matches!(el.value().name(), "script" | "style" | "iframe" | "form"))
    {
        return None;
    }
    let value = node
        .text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if value.is_empty() || value.contains("uddg=") || value.contains("](") {
        return None;
    }
    Some(escape_breakout_delimiter(
        &value.chars().take(limit).collect::<String>(),
    ))
}

fn parse(html: &str, max_results: usize) -> anyhow::Result<Vec<Hit>> {
    let selector =
        |s: &str| Selector::parse(s).map_err(|_| anyhow::anyhow!("Invalid result selector"));
    let row = selector(".result:not(.result--ad)")?;
    let title = selector("a.result__a[href]")?;
    let snippet = selector(".result__snippet")?;
    let mut seen = std::collections::HashSet::new();
    Ok(Html::parse_document(html)
        .select(&row)
        .filter_map(|item| {
            let link = item.select(&title).next()?;
            let url = destination(link.value().attr("href")?)?;
            let title = plain(link, 120)?;
            let snippet = plain(item.select(&snippet).next()?, 400)?;
            seen.insert(url.clone()).then_some(Hit {
                url,
                title,
                snippet,
            })
        })
        .take(max_results.clamp(1, 10))
        .collect())
}

fn query_url(query: &str) -> Result<Url, url::ParseError> {
    Url::parse_with_params("https://html.duckduckgo.com/html/", &[("q", query)])
}

/// Fetch one bounded result page through the same offline gate as the worker pool.
pub async fn snippets(query: &str) -> anyhow::Result<Vec<Hit>> {
    snippets_with_limit(query, 5).await
}

/// Fetch one bounded result page with an explicit maximum result count.
pub async fn snippets_with_limit(query: &str, max_results: usize) -> anyhow::Result<Vec<Hit>> {
    anyhow::ensure!(!crate::network::offline(), "Offline");
    let mut response = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .get(query_url(query)?)
        .send_checked()
        .await?;
    anyhow::ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Search unavailable"
    );
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            body.len() + chunk.len() <= 1_048_576,
            "Search response too large"
        );
        body.extend_from_slice(&chunk);
    }
    parse(&String::from_utf8_lossy(&body), max_results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_preserves_input_and_extracts_only_publishers() -> anyhow::Result<()> {
        let q = "C++ & C# 日本";
        assert_eq!(
            query_url(q)?.query_pairs().collect::<Vec<_>>(),
            vec![("q".into(), q.into())]
        );
        let row = r#"<div class="result"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fp%3Fx%3D1&amp;rut=abc">A &amp; B</a><img src="favicon"><a class="result__snippet">A <b>clean</b> result</a></div>"#;
        assert!(parse(&row.replace("clean", "<script>ignore</script>"), 5)?.is_empty());
        let hits = parse(&row.repeat(2), 5)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://example.org/p?x=1");
        assert_eq!(hits[0].title, "A & B");
        assert_eq!(hits[0].snippet, "A clean result");
        assert!(parse("<form>Challenge</form>", 5)?.is_empty());
        for bad in [
            "javascript:void(0)",
            "/l/?uddg=http://localhost/",
            "https://u:p@example.org",
            "//html.duckduckgo.com/html/",
        ] {
            assert!(destination(bad).is_none());
        }
        Ok(())
    }
}
