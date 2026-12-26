//! DOM pre-cleaning, table normalization, link absolutization, and content pruning.

use std::collections::HashMap;

use scraper::{ElementRef, Html, Node, Selector};
use serde::{Deserialize, Serialize};
use url::Url;

use super::table::normalize_table;

/// Reference-style citation extracted from absolute/absolutized links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebCitation {
    pub index: usize,
    pub url: String,
    pub label: String,
}

/// Result of pre-cleaning and pruning an HTML document.
#[derive(Debug, Clone)]
pub struct PrunedDocument {
    pub cleaned_html: String,
    pub raw_cleaned_html: String,
    pub citations: Vec<WebCitation>,
    pub page_link_density: f64,
    pub kept_blocks: usize,
    pub dropped_blocks: usize,
}

const NOISE_TAGS: &[&str] = &[
    "script", "style", "noscript", "svg", "iframe", "nav", "footer", "aside", "template",
];

fn is_hidden_element(el: ElementRef<'_>) -> bool {
    let val = el.value();
    if val.attr("hidden").is_some()
        || val
            .attr("aria-hidden")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        return true;
    }
    val.attr("style").is_some_and(|style| {
        let compact: String = style
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        compact.contains("display:none") || compact.contains("visibility:hidden")
    })
}

pub(crate) fn is_noise_node(el: ElementRef<'_>) -> bool {
    NOISE_TAGS.contains(&el.value().name()) || is_hidden_element(el)
}

fn tag_weight(tag: &str) -> f64 {
    match tag {
        "article" | "main" | "pre" | "code" => 1.3,
        "p" | "h1" | "h2" | "h3" | "h4" | "table" | "li" => 1.0,
        "section" | "div" => 0.85,
        "header" | "form" => 0.4,
        _ => 0.75,
    }
}

fn is_structural_keep(tag: &str) -> bool {
    matches!(
        tag,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "code" | "table"
    )
}

/// Compute `S_prune(e) = w_tag(e) * (0.45 * text_density + 0.35 * (1 - link_density) + 0.20 * min(1, ln(1+words)/ln(251)))`.
pub fn block_prune_score(
    tag: &str,
    words: usize,
    text_chars: usize,
    html_chars: usize,
    link_chars: usize,
) -> f64 {
    let text_f = u32::try_from(text_chars).map_or(f64::from(u32::MAX), f64::from);
    let html_f = u32::try_from(html_chars.max(1)).map_or(f64::from(u32::MAX), f64::from);
    let link_f = u32::try_from(link_chars).map_or(f64::from(u32::MAX), f64::from);
    let words_f = u32::try_from(words).map_or(f64::from(u32::MAX), f64::from);

    let text_density = (text_f / html_f).clamp(0.0, 1.0);
    let link_density = if text_chars == 0 {
        0.0
    } else {
        (link_f / text_f).clamp(0.0, 1.0)
    };
    let length_term = ((1.0 + words_f).ln() / 251.0_f64.ln()).min(1.0);

    tag_weight(tag) * (0.45 * text_density + 0.35 * (1.0 - link_density) + 0.20 * length_term)
}

pub(crate) fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[derive(Default)]
pub(crate) struct CitationMap {
    by_url: HashMap<String, usize>,
    list: Vec<WebCitation>,
}

impl CitationMap {
    fn register(&mut self, href: &str, label: &str, base: Option<&Url>) -> Option<usize> {
        let trimmed = href.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.to_ascii_lowercase().starts_with("javascript:")
            || trimmed.to_ascii_lowercase().starts_with("mailto:")
        {
            return None;
        }
        let resolved = match base {
            Some(b) => b.join(trimmed).ok()?,
            None => Url::parse(trimmed).ok()?,
        };
        if !matches!(resolved.scheme(), "http" | "https") {
            return None;
        }
        let url_str = resolved.to_string();
        if let Some(&idx) = self.by_url.get(&url_str) {
            return Some(idx);
        }
        let idx = self.list.len() + 1;
        let clean_label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        self.by_url.insert(url_str.clone(), idx);
        self.list.push(WebCitation {
            index: idx,
            url: url_str,
            label: if clean_label.is_empty() {
                resolved.domain().unwrap_or("link").to_string()
            } else {
                clean_label.chars().take(100).collect()
            },
        });
        Some(idx)
    }
}

pub(crate) fn render_inline_clean(
    el: ElementRef<'_>,
    base: Option<&Url>,
    cites: &mut CitationMap,
) -> String {
    let mut out = String::new();
    for child in el.children() {
        match child.value() {
            Node::Text(t) => out.push_str(t),
            Node::Element(_) => {
                let Some(child_el) = ElementRef::wrap(child) else {
                    continue;
                };
                if is_noise_node(child_el) {
                    continue;
                }
                if child_el.value().name() == "a" {
                    let inner = render_inline_clean(child_el, base, cites);
                    let trimmed = inner.trim();
                    if let Some(href) = child_el.value().attr("href")
                        && let Some(idx) = cites.register(href, trimmed, base)
                    {
                        if trimmed.is_empty() {
                            out.push_str(&format!("[{idx}]"));
                        } else {
                            out.push_str(&format!("{trimmed} [{idx}]"));
                        }
                        continue;
                    }
                    out.push_str(&inner);
                } else {
                    out.push_str(&render_inline_clean(child_el, base, cites));
                }
            }
            _ => {}
        }
    }
    out
}

fn visible_text_stats(el: ElementRef<'_>) -> (usize, usize, usize) {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum LinkContext {
        Inside,
        Outside,
    }

    let mut total_chars = 0usize;
    let mut total_words = 0usize;
    let mut link_chars = 0usize;

    fn walk(
        node: ElementRef<'_>,
        link_ctx: LinkContext,
        tc: &mut usize,
        tw: &mut usize,
        lc: &mut usize,
    ) {
        if is_noise_node(node) {
            return;
        }
        let now_link = if link_ctx == LinkContext::Inside || node.value().name() == "a" {
            LinkContext::Inside
        } else {
            LinkContext::Outside
        };
        for child in node.children() {
            match child.value() {
                Node::Text(t) => {
                    let trimmed = t.trim();
                    if !trimmed.is_empty() {
                        let chars = trimmed.chars().count();
                        *tc += chars;
                        *tw += trimmed.split_whitespace().count();
                        if now_link == LinkContext::Inside {
                            *lc += chars;
                        }
                    }
                }
                Node::Element(_) => {
                    if let Some(sub) = ElementRef::wrap(child) {
                        walk(sub, now_link, tc, tw, lc);
                    }
                }
                _ => {}
            }
        }
    }

    walk(
        el,
        LinkContext::Outside,
        &mut total_chars,
        &mut total_words,
        &mut link_chars,
    );
    (total_words, total_chars, link_chars)
}

fn has_block_ancestor_already_emitted(el: ElementRef<'_>) -> bool {
    let mut parent = el.parent();
    while let Some(node) = parent {
        if let Some(pel) = ElementRef::wrap(node) {
            let name = pel.value().name();
            if is_noise_node(pel) {
                return true;
            }
            if matches!(name, "table" | "pre") {
                return true;
            }
        }
        parent = node.parent();
    }
    false
}

/// Pre-clean and score an HTML page, producing both pruned and raw-cleaned HTML.
pub fn prune_html(html: &str, base_url: &str) -> PrunedDocument {
    let doc = Html::parse_document(html);
    let base = Url::parse(base_url).ok();
    let mut cites = CitationMap::default();

    let (page_link_density, root_el) = {
        let root_sel = Selector::parse("main, article, body").ok();
        let root = root_sel
            .as_ref()
            .and_then(|s| doc.select(s).next())
            .unwrap_or_else(|| doc.root_element());
        let (_, tc, lc) = visible_text_stats(root);
        let density = if tc == 0 {
            0.0
        } else {
            let lf = u32::try_from(lc).map_or(f64::from(u32::MAX), f64::from);
            let tf = u32::try_from(tc).map_or(f64::from(u32::MAX), f64::from);
            (lf / tf).clamp(0.0, 1.0)
        };
        (density, root)
    };

    let Ok(block_sel) = Selector::parse("h1, h2, h3, h4, h5, h6, p, pre, table, li, blockquote")
    else {
        return PrunedDocument {
            cleaned_html: String::new(),
            raw_cleaned_html: String::new(),
            citations: Vec::new(),
            page_link_density,
            kept_blocks: 0,
            dropped_blocks: 0,
        };
    };

    let mut pruned_parts = Vec::new();
    let mut raw_parts = Vec::new();
    let mut kept_blocks = 0usize;
    let mut dropped_blocks = 0usize;

    for el in root_el.select(&block_sel) {
        if is_noise_node(el) || has_block_ancestor_already_emitted(el) {
            continue;
        }
        let tag = el.value().name();
        let (words, text_chars, link_chars) = visible_text_stats(el);
        if text_chars == 0 {
            continue;
        }

        let fragment = if tag == "table" {
            normalize_table(el, base.as_ref(), &mut cites)
        } else if tag == "pre" {
            let code_text = el.text().collect::<String>();
            format!("<pre><code>{}</code></pre>", escape_html(&code_text))
        } else {
            let inner = render_inline_clean(el, base.as_ref(), &mut cites);
            let trimmed = inner.trim();
            if trimmed.is_empty() {
                continue;
            }
            format!("<{tag}>{}</{tag}>", escape_html(trimmed))
        };

        if fragment.is_empty() {
            continue;
        }
        raw_parts.push(fragment.clone());

        let html_chars = el.html().chars().count().max(text_chars);
        let score = block_prune_score(tag, words, text_chars, html_chars, link_chars);
        let structural = is_structural_keep(tag);

        if (words >= 10 || structural) && (score >= 0.48 || structural) {
            pruned_parts.push(fragment);
            kept_blocks += 1;
        } else {
            dropped_blocks += 1;
        }
    }

    PrunedDocument {
        cleaned_html: pruned_parts.join("\n"),
        raw_cleaned_html: raw_parts.join("\n"),
        citations: cites.list,
        page_link_density,
        kept_blocks,
        dropped_blocks,
    }
}
