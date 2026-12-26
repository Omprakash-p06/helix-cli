//! Safe HTTP fetcher with SSRF redirect guard, `robots.txt` enforcement, and caching.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, LOCATION};
use url::Url;

use crate::agent_core::web_research::sanitize::is_ssrf_safe;
use crate::network::CheckedRequest;

use super::cache::{CachedResponse, WebCache};
use super::robots::{RobotsRules, acquire_host_permit, cached_rules, store_rules};

/// Hard cap on downloaded HTTP response body size (2 MB).
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// Per-request HTTP timeout (10 seconds).
pub const REQUEST_TIMEOUT_SECS: u64 = 10;
const MAX_REDIRECT_HOPS: usize = 5;
const USER_AGENT: &str = "HelixBot/2.2 (+local-first; https://github.com/Omprakash-p06/helix-cli)";

/// Output of a safe web fetch.
#[derive(Debug, Clone)]
pub struct FetchedDocument {
    pub requested_url: String,
    pub final_url: String,
    pub status_code: u16,
    pub content_type: Option<String>,
    pub body: String,
    pub from_cache: bool,
}

/// Rewrite known HTML-heavy URLs into cleaner raw-text endpoints when lossless.
pub fn rewrite_raw_friendly_url(raw_url: &str) -> String {
    let Ok(parsed) = Url::parse(raw_url) else {
        return raw_url.to_string();
    };
    if matches!(parsed.domain(), Some("github.com" | "www.github.com")) {
        let segments: Vec<&str> = parsed.path().trim_matches('/').split('/').collect();
        if segments.len() >= 5 && segments[2] == "blob" {
            let owner = segments[0];
            let repo = segments[1];
            let rest = segments[3..].join("/");
            return format!("https://raw.githubusercontent.com/{owner}/{repo}/{rest}");
        }
    }
    raw_url.to_string()
}

/// Suggest an `/llms.txt` endpoint when crawling a documentation site root.
pub fn llms_txt_candidate(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    let host = parsed.domain()?;
    let path = parsed.path().trim_end_matches('/');
    let looks_like_docs_root = (host.starts_with("docs.") && (path.is_empty() || path == "/"))
        || matches!(path, "" | "/docs" | "/documentation");
    if looks_like_docs_root {
        Some(format!("{}://{}/llms.txt", parsed.scheme(), host))
    } else {
        None
    }
}

/// Validate a redirect hop target against SSRF rules.
pub fn validate_hop_url(base: &Url, location: &str) -> anyhow::Result<Url> {
    let next = base
        .join(location)
        .map_err(|err| anyhow::anyhow!("invalid redirect location '{location}': {err}"))?;
    if !is_ssrf_safe(next.as_str()) {
        anyhow::bail!("SSRF blocked redirect target: {}", next);
    }
    Ok(next)
}

fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_ipv4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() {
                return true;
            }
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_non_public_ipv4(v4);
            }
            let seg = v6.segments()[0];
            (seg & 0xfe00) == 0xfc00 || (seg & 0xffc0) == 0xfe80
        }
    }
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || ip.is_broadcast()
        || ip.is_multicast()
}

async fn verify_dns_ssrf(url: &Url) -> anyhow::Result<()> {
    if !is_ssrf_safe(url.as_str()) {
        anyhow::bail!("SSRF blocked URL: {url}");
    }
    let Some(host) = url.host_str() else {
        anyhow::bail!("URL missing host: {url}");
    };
    let port = url.port_or_known_default().unwrap_or(443);
    if let Ok(addrs) = tokio::net::lookup_host((host, port)).await {
        for addr in addrs {
            if is_non_public_ip(addr.ip()) {
                anyhow::bail!(
                    "SSRF blocked resolved private IP {} for {}",
                    addr.ip(),
                    host
                );
            }
        }
    }
    Ok(())
}

async fn check_robots_allowed(client: &reqwest::Client, url: &Url) -> anyhow::Result<()> {
    let Some(host) = url.host_str() else {
        return Ok(());
    };
    let origin = format!(
        "{}://{}{}",
        url.scheme(),
        host,
        url.port().map(|p| format!(":{p}")).unwrap_or_default()
    );
    let path_and_query = match url.query() {
        Some(q) => format!("{}?{}", url.path(), q),
        None => url.path().to_string(),
    };

    let rules = if let Some(cached) = cached_rules(&origin).await {
        cached
    } else {
        let robots_url = format!("{origin}/robots.txt");
        let parsed = match reqwest::Url::parse(&robots_url) {
            Ok(parsed_url) if is_ssrf_safe(parsed_url.as_str()) => {
                match client.get(parsed_url).send_checked().await {
                    Ok(resp) if resp.status().is_success() => {
                        let text = read_bounded_body(resp, 128 * 1024)
                            .await
                            .unwrap_or_default();
                        RobotsRules::parse(&text)
                    }
                    _ => RobotsRules::default(),
                }
            }
            _ => RobotsRules::default(),
        };
        store_rules(origin, parsed.clone()).await;
        parsed
    };

    if !rules.is_allowed(&path_and_query) {
        anyhow::bail!("Disallowed by robots.txt for {url}");
    }
    Ok(())
}

async fn read_bounded_body(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> anyhow::Result<String> {
    if let Some(len) = response.content_length()
        && usize::try_from(len).is_ok_and(|n| n > max_bytes)
    {
        anyhow::bail!("Response exceeds {max_bytes} byte safety cap");
    }
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            anyhow::bail!("Response stream exceeded {max_bytes} byte safety cap");
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Fetch a URL safely with SSRF checks on every hop, `robots.txt` gating,
/// per-host concurrency limiting, 2 MB cap, 10s timeout, and conditional disk cache.
pub async fn safe_fetch(url: &str, cache: &WebCache) -> anyhow::Result<FetchedDocument> {
    anyhow::ensure!(
        !crate::network::offline(),
        "HTTP disabled by Helix offline policy"
    );

    let rewritten = rewrite_raw_friendly_url(url);
    let mut current = Url::parse(&rewritten)
        .map_err(|err| anyhow::anyhow!("Invalid URL '{rewritten}': {err}"))?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(USER_AGENT)
        .build()?;

    let cached = cache.get(current.as_str());

    for hop in 0..=MAX_REDIRECT_HOPS {
        verify_dns_ssrf(&current).await?;
        check_robots_allowed(&client, &current).await?;

        let host = current.host_str().unwrap_or_default().to_string();
        let _permit = acquire_host_permit(&host).await?;

        let mut req = client.get(current.as_str());
        if hop == 0
            && let Some(entry) = &cached
        {
            if let Some(etag) = &entry.etag {
                req = req.header(IF_NONE_MATCH, etag);
            }
            if let Some(lm) = &entry.last_modified {
                req = req.header(IF_MODIFIED_SINCE, lm);
            }
        }

        let resp = req.send_checked().await?;
        let status = resp.status();

        if status == reqwest::StatusCode::NOT_MODIFIED
            && let Some(entry) = cached
        {
            return Ok(FetchedDocument {
                requested_url: url.to_string(),
                final_url: entry.final_url,
                status_code: entry.status_code,
                content_type: entry.content_type,
                body: entry.body,
                from_cache: true,
            });
        }

        if status.is_redirection() {
            if hop == MAX_REDIRECT_HOPS {
                anyhow::bail!("Too many redirects (>{MAX_REDIRECT_HOPS}) for {url}");
            }
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| anyhow::anyhow!("Redirect missing Location header"))?;
            current = validate_hop_url(&current, loc)?;
            continue;
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let last_modified = resp
            .headers()
            .get(LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let status_code = status.as_u16();
        let body = read_bounded_body(resp, MAX_BODY_BYTES).await?;

        if status.is_success() && (etag.is_some() || last_modified.is_some()) {
            let entry = CachedResponse {
                url: rewritten.clone(),
                final_url: current.to_string(),
                status_code,
                content_type: content_type.clone(),
                etag,
                last_modified,
                body: body.clone(),
                fetched_at_epoch_secs: WebCache::now_epoch_secs(),
            };
            let _ = cache.put(&entry);
        }

        return Ok(FetchedDocument {
            requested_url: url.to_string(),
            final_url: current.to_string(),
            status_code,
            content_type,
            body,
            from_cache: false,
        });
    }

    anyhow::bail!("Redirect loop aborted for {url}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_github_blob_to_raw_and_suggests_llms_txt() {
        assert_eq!(
            rewrite_raw_friendly_url("https://github.com/rust-lang/rust/blob/master/README.md"),
            "https://raw.githubusercontent.com/rust-lang/rust/master/README.md"
        );
        assert_eq!(
            llms_txt_candidate("https://docs.example.org/"),
            Some("https://docs.example.org/llms.txt".to_string())
        );
        assert_eq!(llms_txt_candidate("https://example.org/blog/post"), None);
    }

    #[test]
    fn blocks_ssrf_redirect_hops_to_loopback_and_private_ranges() {
        let base = Url::parse("https://public.example.org/start").unwrap();
        assert!(validate_hop_url(&base, "http://127.0.0.1/admin").is_err());
        assert!(validate_hop_url(&base, "http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_hop_url(&base, "http://10.0.0.5/internal").is_err());
        assert!(validate_hop_url(&base, "http://[::1]/secret").is_err());
        assert!(validate_hop_url(&base, "file:///etc/passwd").is_err());
        assert!(validate_hop_url(&base, "/docs/next").is_ok());
    }
}
