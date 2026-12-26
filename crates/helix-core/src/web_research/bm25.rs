//! Heading-aware Markdown chunking, SHA-256 + SimHash deduplication, and Okapi BM25.

use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};

const TARGET_MIN_TOKENS: usize = 250;
const TARGET_MAX_TOKENS: usize = 450;
const SIMHASH_MAX_HAMMING: u32 = 3;
const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;
const HEADING_BOOST: f64 = 1.25;

/// Estimate token count via `ceil(chars / 3.6)`.
pub fn est_tokens(text: &str) -> usize {
    let chars = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    let est = (f64::from(chars) / 3.6).ceil();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Non-negative bounded token estimate derived from char count"
    )]
    {
        est.max(0.0) as usize
    }
}

/// One heading-aware Markdown chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownChunk {
    pub index: usize,
    pub heading: String,
    pub body: String,
    pub tokens: usize,
}

/// A chunk paired with its BM25 relevance score.
#[derive(Debug, Clone)]
pub struct RankedChunk {
    pub chunk: MarkdownChunk,
    pub score: f64,
}

#[derive(Debug, Clone)]
struct AtomicBlock {
    heading: Option<String>,
    text: String,
}

fn split_atomic_blocks(markdown: &str) -> Vec<AtomicBlock> {
    let mut blocks = Vec::new();
    let mut current = Vec::<String>::new();
    let mut in_fence = false;
    let mut fence_marker = "";
    let mut in_table = false;

    let flush = |buf: &mut Vec<String>, out: &mut Vec<AtomicBlock>| {
        if !buf.is_empty() {
            let text = buf.join("\n").trim().to_string();
            if !text.is_empty() {
                out.push(AtomicBlock {
                    heading: None,
                    text,
                });
            }
            buf.clear();
        }
    };

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if in_fence {
            current.push(line.to_string());
            if trimmed.starts_with(fence_marker) {
                in_fence = false;
                flush(&mut current, &mut blocks);
            }
            continue;
        }

        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            flush(&mut current, &mut blocks);
            in_fence = true;
            in_table = false;
            fence_marker = if trimmed.starts_with("```") {
                "```"
            } else {
                "~~~"
            };
            current.push(line.to_string());
            continue;
        }

        let is_heading =
            trimmed.starts_with("# ") || trimmed.starts_with("## ") || trimmed.starts_with("### ");
        if is_heading {
            flush(&mut current, &mut blocks);
            in_table = false;
            blocks.push(AtomicBlock {
                heading: Some(trimmed.trim_start_matches('#').trim().to_string()),
                text: trimmed.to_string(),
            });
            continue;
        }

        let looks_table = trimmed.starts_with('|') && trimmed.ends_with('|');
        if looks_table {
            if !in_table {
                flush(&mut current, &mut blocks);
                in_table = true;
            }
            current.push(line.to_string());
            continue;
        }

        if in_table {
            flush(&mut current, &mut blocks);
            in_table = false;
        }

        if trimmed.is_empty() {
            flush(&mut current, &mut blocks);
        } else {
            current.push(line.to_string());
        }
    }
    flush(&mut current, &mut blocks);
    blocks
}

/// Split Markdown along `#`/`##`/`###` boundaries into ~250–450 token chunks
/// without breaking fenced code blocks or tables.
pub fn chunk_markdown(markdown: &str) -> Vec<MarkdownChunk> {
    let blocks = split_atomic_blocks(markdown);
    let mut chunks = Vec::new();
    let mut active_heading = String::new();
    let mut buf = Vec::<String>::new();
    let mut buf_tokens = 0usize;

    let emit = |chunks: &mut Vec<MarkdownChunk>, heading: &str, buf: &mut Vec<String>| {
        if buf.is_empty() {
            return;
        }
        let body = buf.join("\n\n");
        let tokens = est_tokens(&body);
        chunks.push(MarkdownChunk {
            index: chunks.len(),
            heading: heading.to_string(),
            body,
            tokens,
        });
        buf.clear();
    };

    for block in blocks {
        let block_tokens = est_tokens(&block.text);
        if let Some(new_heading) = block.heading {
            if !buf.is_empty() && buf_tokens >= 20 {
                emit(&mut chunks, &active_heading, &mut buf);
                buf_tokens = 0;
            }
            active_heading = new_heading;
            buf.push(block.text);
            buf_tokens += block_tokens;
            continue;
        }

        if !buf.is_empty() && buf_tokens + block_tokens > TARGET_MAX_TOKENS {
            emit(&mut chunks, &active_heading, &mut buf);
            buf_tokens = 0;
        }
        buf.push(block.text);
        buf_tokens += block_tokens;
        if buf_tokens >= TARGET_MIN_TOKENS && buf_tokens + 60 > TARGET_MAX_TOKENS {
            emit(&mut chunks, &active_heading, &mut buf);
            buf_tokens = 0;
        }
    }

    emit(&mut chunks, &active_heading, &mut buf);
    chunks
}

fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.len() >= 2)
        .map(|w| w.to_ascii_lowercase())
        .collect()
}

fn simhash64(text: &str) -> u64 {
    let tokens = tokenize(text);
    if tokens.is_empty() {
        return 0;
    }
    let mut weights = [0i32; 64];
    for tok in &tokens {
        let digest = Sha256::digest(tok.as_bytes());
        let h = u64::from_be_bytes([
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        ]);
        for (bit, weight) in weights.iter_mut().enumerate() {
            if (h >> bit) & 1 == 1 {
                *weight += 1;
            } else {
                *weight -= 1;
            }
        }
    }
    let mut out = 0u64;
    for (bit, &w) in weights.iter().enumerate() {
        if w > 0 {
            out |= 1u64 << bit;
        }
    }
    out
}

/// Remove exact duplicates (normalized SHA-256) and near-duplicates (64-bit SimHash `<= 3`).
pub fn deduplicate_chunks(chunks: Vec<MarkdownChunk>) -> Vec<MarkdownChunk> {
    let mut seen_sha = HashSet::new();
    let mut seen_simhashes = Vec::<u64>::new();
    let mut kept = Vec::with_capacity(chunks.len());

    for chunk in chunks {
        let normalized = chunk
            .body
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let sha = hex::encode(Sha256::digest(normalized.as_bytes()));
        if !seen_sha.insert(sha) {
            continue;
        }

        let sh = simhash64(&normalized);
        let is_near_dup = sh != 0
            && seen_simhashes
                .iter()
                .any(|&prev| (prev ^ sh).count_ones() <= SIMHASH_MAX_HAMMING);
        if is_near_dup {
            continue;
        }
        seen_simhashes.push(sh);
        kept.push(chunk);
    }
    kept
}

/// Rank chunks using Okapi BM25 (`k1=1.2`, `b=0.75`) plus a `1.25x` heading boost.
pub fn rank_chunks(chunks: Vec<MarkdownChunk>, query: Option<&str>) -> Vec<RankedChunk> {
    let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) else {
        return chunks
            .into_iter()
            .map(|chunk| RankedChunk { chunk, score: 1.0 })
            .collect();
    };

    let query_terms: Vec<String> = tokenize(q);
    if query_terms.is_empty() || chunks.is_empty() {
        return chunks
            .into_iter()
            .map(|chunk| RankedChunk { chunk, score: 1.0 })
            .collect();
    }

    let doc_tokens: Vec<Vec<String>> = chunks.iter().map(|c| tokenize(&c.body)).collect();
    let n_docs = u32::try_from(chunks.len()).map_or(f64::from(u32::MAX), f64::from);
    let total_len: usize = doc_tokens.iter().map(Vec::len).sum();
    let avg_dl =
        (u32::try_from(total_len).map_or(f64::from(u32::MAX), f64::from) / n_docs).max(1.0);

    let mut df: HashMap<&str, usize> = HashMap::new();
    for tokens in &doc_tokens {
        let unique: HashSet<&str> = tokens.iter().map(String::as_str).collect();
        for term in unique {
            *df.entry(term).or_insert(0) += 1;
        }
    }

    let mut ranked: Vec<RankedChunk> = chunks
        .into_iter()
        .zip(&doc_tokens)
        .map(|(chunk, tokens)| {
            let dl = u32::try_from(tokens.len()).map_or(f64::from(u32::MAX), f64::from);
            let mut tf_map: HashMap<&str, usize> = HashMap::new();
            for t in tokens {
                *tf_map.entry(t.as_str()).or_insert(0) += 1;
            }
            let heading_terms: HashSet<String> = tokenize(&chunk.heading).into_iter().collect();

            let mut score = 0.0;
            for qterm in &query_terms {
                let tf = u32::try_from(tf_map.get(qterm.as_str()).copied().unwrap_or(0))
                    .map_or(f64::from(u32::MAX), f64::from);
                if tf == 0.0 {
                    continue;
                }
                let doc_freq = u32::try_from(df.get(qterm.as_str()).copied().unwrap_or(0))
                    .map_or(f64::from(u32::MAX), f64::from);
                let idf = ((n_docs - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0).ln();
                let term_score = idf * (tf * (BM25_K1 + 1.0))
                    / (tf + BM25_K1 * (1.0 - BM25_B + BM25_B * dl / avg_dl));
                score += term_score;
            }

            if query_terms.iter().any(|qt| heading_terms.contains(qt)) {
                score *= HEADING_BOOST;
            }
            RankedChunk { chunk, score }
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.chunk.index.cmp(&b.chunk.index))
    });
    ranked
}
