//! Remote GGUF header prober with strict HTTP `206 Partial Content` enforcement,
//! cross-host redirect Range preservation (HF → Xet/CDN), and bounded Range jumps.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::StatusCode;
use url::Url;

use crate::network::CheckedRequest;

use super::gguf_chunk::{ChunkStep, GgufChunkParser};
use super::gguf_probe::{GGUF_PEEK_BYTES, GgufHeaderFacts, MAX_REMOTE_RANGE_JUMPS};

const MAX_REDIRECT_HOPS: usize = 5;

async fn fetch_range_206(
    client: &reqwest::Client,
    initial_url: &str,
    token: Option<&str>,
    start: u64,
    window_bytes: usize,
) -> Result<Vec<u8>> {
    let initial_host = Url::parse(initial_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
    let end = start
        .saturating_add(u64::try_from(window_bytes).unwrap_or(u64::MAX))
        .saturating_sub(1);
    let range_header = format!("bytes={start}-{end}");
    let mut current_url = initial_url.to_string();

    for _ in 0..=MAX_REDIRECT_HOPS {
        let current_host = Url::parse(&current_url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
        let mut req = client
            .get(&current_url)
            .header(reqwest::header::RANGE, &range_header);
        if let Some(tok) = token
            && current_host.is_some()
            && current_host == initial_host
        {
            req = req.bearer_auth(tok);
        }

        let resp = req.send_checked().await?;
        let status = resp.status();
        if status.is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .context("Redirect missing Location header during GGUF Range probe")?;
            let next = Url::parse(&current_url)?.join(loc)?;
            current_url = next.to_string();
            continue;
        }
        if status == StatusCode::OK {
            bail!(
                "Remote GGUF server returned HTTP 200 OK instead of 206 Partial Content; refusing to stream full file"
            );
        }
        if status != StatusCode::PARTIAL_CONTENT {
            bail!("Remote GGUF Range probe failed with HTTP {status}");
        }
        let body = resp.bytes().await?;
        let capped = body.len().min(window_bytes);
        return Ok(body[..capped].to_vec());
    }

    bail!("Remote GGUF Range probe exceeded {MAX_REDIRECT_HOPS} redirect hops")
}

/// Probe a remote Hugging Face `.gguf` URL via strict HTTP `206 Partial Content`
/// requests, preserving `Range` across HF/Xet redirects and issuing at most 2 bounded
/// follow-up Range jumps when skipping large tokenizer arrays.
pub async fn probe_remote_gguf(url: &str, token: Option<&str>) -> Result<GgufHeaderFacts> {
    anyhow::ensure!(
        !crate::network::offline(),
        "Offline mode: remote GGUF header peek disabled"
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;

    let mut parser = GgufChunkParser::default();
    let initial = fetch_range_206(&client, url, token, 0, GGUF_PEEK_BYTES).await?;
    let mut step = parser.feed_chunk(0, &initial)?;

    for _ in 0..MAX_REMOTE_RANGE_JUMPS {
        match step {
            ChunkStep::Done(facts) => return Ok(facts),
            ChunkStep::NeedJump {
                offset,
                window_bytes,
            } => {
                let chunk = fetch_range_206(&client, url, token, offset, window_bytes).await?;
                if chunk.is_empty() {
                    break;
                }
                step = parser.feed_chunk(offset, &chunk)?;
            }
        }
    }

    match step {
        ChunkStep::Done(facts) => Ok(facts),
        ChunkStep::NeedJump { .. } => Ok(parser.finish()),
    }
}
