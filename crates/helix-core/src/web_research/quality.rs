//! Extraction quality and anti-bot / JS-shell detection.

use serde::{Deserialize, Serialize};

/// Overall quality classification of a scraped web page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ExtractionQuality {
    Good { score: f64 },
    DegradedOrBlocked { score: f64, reason: String },
}

impl ExtractionQuality {
    /// Numeric quality score in `[0.0, 1.0]`.
    pub fn score(&self) -> f64 {
        match self {
            Self::Good { score } | Self::DegradedOrBlocked { score, .. } => *score,
        }
    }

    /// True when the page appears degraded, JS-gated, or blocked by anti-bot defenses.
    pub fn is_degraded(&self) -> bool {
        matches!(self, Self::DegradedOrBlocked { .. })
    }
}

fn detect_antibot_reason(raw_html: &str, status_code: u16, fit_words: usize) -> Option<String> {
    let lower = raw_html.to_ascii_lowercase();

    if status_code == 403 {
        return Some("http_403_antibot".to_string());
    }
    if status_code == 429 {
        return Some("http_429_rate_limited".to_string());
    }

    let antibot_markers = [
        "just a moment...",
        "checking your browser before accessing",
        "cf-browser-verification",
        "challenges.cloudflare.com",
        "cf-turnstile",
        "attention required! | cloudflare",
        "g-recaptcha",
        "hcaptcha",
        "verify you are human",
        "access denied",
        "bot detection",
    ];
    if antibot_markers.iter().any(|m| lower.contains(m)) && fit_words < 120 {
        return Some(if status_code >= 400 {
            format!("http_{status_code}_antibot")
        } else {
            "antibot_challenge".to_string()
        });
    }

    let js_shell_markers = [
        "enable javascript",
        "javascript is required",
        "you need to enable javascript to run this app",
        "please enable javascript",
        "__next_data__",
    ];
    if fit_words < 30 && js_shell_markers.iter().any(|m| lower.contains(m)) {
        return Some("js_shell_required".to_string());
    }

    if status_code >= 400 && fit_words < 50 {
        return Some(format!("http_{status_code}_error"));
    }

    None
}

/// Score extraction quality using:
/// `Q = 0.40 * min(1.0, fit_words / 150.0) + 0.35 * (1.0 - page_link_density) + 0.25 * no_antibot_flag`.
pub fn evaluate_quality(
    raw_html: &str,
    fit_markdown: &str,
    status_code: u16,
    page_link_density: f64,
) -> ExtractionQuality {
    let fit_words = fit_markdown.split_whitespace().count();
    let words_f = u32::try_from(fit_words).map_or(f64::from(u32::MAX), f64::from);
    let antibot_reason = detect_antibot_reason(raw_html, status_code, fit_words);
    let no_antibot_flag = if antibot_reason.is_some() { 0.0 } else { 1.0 };

    let score = 0.40 * (words_f / 150.0).min(1.0)
        + 0.35 * (1.0 - page_link_density.clamp(0.0, 1.0))
        + 0.25 * no_antibot_flag;

    if let Some(reason) = antibot_reason
        && (score < 0.45 || status_code == 403 || status_code == 429 || fit_words < 30)
    {
        return ExtractionQuality::DegradedOrBlocked { score, reason };
    }

    if score < 0.45 {
        let reason = if fit_words < 20 {
            "js_shell_required".to_string()
        } else {
            "low_content_density".to_string()
        };
        return ExtractionQuality::DegradedOrBlocked { score, reason };
    }

    ExtractionQuality::Good { score }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_cloudflare_challenge_and_js_shells() {
        let cf = "<html><title>Just a moment...</title><body><div class='cf-browser-verification'>Checking your browser</div></body></html>";
        let q = evaluate_quality(cf, "Just a moment", 403, 0.2);
        assert!(q.is_degraded());
        assert!(q.score() < 0.45);

        let spa = "<html><body><noscript>You need to enable JavaScript to run this app.</noscript><div id='root'></div></body></html>";
        let q_spa = evaluate_quality(spa, "", 200, 0.9);
        assert!(matches!(
            q_spa,
            ExtractionQuality::DegradedOrBlocked { ref reason, .. } if reason == "js_shell_required"
        ));
    }
}
