//! CLI stdout/stderr stream hygiene: thinking separation and Fit-Markdown citations.

/// Controls whether reasoning blocks are printed to stderr or collapsed to a summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowThinking {
    Collapsed,
    Show,
}

/// Parsed reasoning and clean final answer extracted from a model response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparatedOutput {
    pub thinking: Option<String>,
    pub answer: String,
}

/// Separate `<think>...</think>` and `<|channel>thought...<channel|>` reasoning blocks
/// from the final user-facing answer so `stdout` stays clean for pipes.
pub fn split_thinking_and_answer(raw: &str) -> SeparatedOutput {
    let mut thinking_parts = Vec::new();
    let mut answer = raw.to_string();

    while let Some(start) = answer.find("<think>") {
        let body_start = start + "<think>".len();
        if let Some(rel_end) = answer[body_start..].find("</think>") {
            let end = body_start + rel_end;
            let body = answer[body_start..end].trim();
            if !body.is_empty() {
                thinking_parts.push(body.to_string());
            }
            answer.replace_range(start..end + "</think>".len(), "");
        } else {
            let body = answer[body_start..].trim();
            if !body.is_empty() {
                thinking_parts.push(body.to_string());
            }
            answer.truncate(start);
            break;
        }
    }

    while let Some(start) = answer.find("<|channel>thought") {
        let body_start = start + "<|channel>thought".len();
        if let Some(rel_end) = answer[body_start..].find("<channel|>") {
            let end = body_start + rel_end;
            let body = answer[body_start..end].trim();
            if !body.is_empty() {
                thinking_parts.push(body.to_string());
            }
            answer.replace_range(start..end + "<channel|>".len(), "");
        } else {
            let body = answer[body_start..].trim();
            if !body.is_empty() {
                thinking_parts.push(body.to_string());
            }
            answer.truncate(start);
            break;
        }
    }

    let thinking = if thinking_parts.is_empty() {
        None
    } else {
        Some(thinking_parts.join("\n"))
    };
    SeparatedOutput {
        thinking,
        answer: answer.trim().to_string(),
    }
}

/// Emit reasoning text or a collapsed summary strictly to `stderr`.
pub fn emit_thinking_to_stderr(thinking: Option<&str>, mode: ShowThinking) {
    let Some(text) = thinking.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    match mode {
        ShowThinking::Show => {
            eprintln!("[Thinking]\n{text}\n[/Thinking]");
        }
        ShowThinking::Collapsed => {
            let chars = text.chars().count();
            eprintln!("[Thinking] {chars} chars collapsed (pass --show-thinking to view)");
        }
    }
}

/// Format Fit-Markdown `[n]` web citations cleanly below an answer.
pub fn format_web_citations(sources: &[(String, String)]) -> String {
    if sources.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\nSources:\n");
    for (idx, (title, url)) in sources.iter().enumerate() {
        out.push_str(&format!(
            "[{}] {} — {}\n",
            idx + 1,
            title.trim(),
            url.trim()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_think_and_gemma_thought_blocks() {
        let raw = "<think>step 1</think>\nFinal answer.";
        let sep = split_thinking_and_answer(raw);
        assert_eq!(sep.thinking.as_deref(), Some("step 1"));
        assert_eq!(sep.answer, "Final answer.");

        let gemma = "<|channel>thought\nchecking...\n<channel|>42";
        let sep2 = split_thinking_and_answer(gemma);
        assert_eq!(sep2.thinking.as_deref(), Some("checking..."));
        assert_eq!(sep2.answer, "42");
    }

    #[test]
    fn formats_fit_markdown_citations() {
        let block = format_web_citations(&[(
            "Rust 1.90".to_string(),
            "https://blog.rust-lang.org".to_string(),
        )]);
        assert!(block.contains("[1] Rust 1.90 — https://blog.rust-lang.org"));
    }
}
