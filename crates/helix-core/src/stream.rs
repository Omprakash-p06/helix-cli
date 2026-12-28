#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseEvent {
    Data(String),
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlushMode {
    Incremental,
    FlushPartial,
}

#[derive(Debug, Default)]
pub struct SseParser {
    buffer: Vec<u8>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_bytes(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buffer.extend_from_slice(bytes);
        self.drain_events(FlushMode::Incremental)
    }

    pub fn finish(&mut self) -> Vec<SseEvent> {
        self.drain_events(FlushMode::FlushPartial)
    }

    fn drain_events(&mut self, flush_mode: FlushMode) -> Vec<SseEvent> {
        let mut events = Vec::new();

        while let Some(newline_idx) = self.buffer.iter().position(|&b| b == b'\n') {
            let line_bytes = self.buffer.drain(..newline_idx).collect::<Vec<u8>>();
            self.buffer.drain(..1); // consume '\n'

            let line = String::from_utf8_lossy(&line_bytes);
            let trimmed = line.trim_end_matches('\r');

            if let Some(event) = parse_data_line(trimmed) {
                events.push(event);
            }
        }

        if flush_mode == FlushMode::FlushPartial && !self.buffer.is_empty() {
            let line_bytes = std::mem::take(&mut self.buffer);
            let line = String::from_utf8_lossy(&line_bytes);
            let trimmed = line.trim_end_matches('\r');

            if let Some(event) = parse_data_line(trimmed) {
                events.push(event);
            }
        }

        events
    }
}

fn parse_data_line(line: &str) -> Option<SseEvent> {
    let data = line.strip_prefix("data:")?.trim_start();

    if data == "[DONE]" {
        return Some(SseEvent::Done);
    }

    Some(SseEvent::Data(data.to_string()))
}

/// Reasoning effort toggle supported by Qwen 4 / thinking-capable models.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningLevel {
    Off,
    #[default]
    Low,
    High,
    XHigh,
}

impl ReasoningLevel {
    /// Parse a reasoning level name (`off`, `low`, `high`, `xhigh`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Some(Self::Off),
            "low" => Some(Self::Low),
            "high" => Some(Self::High),
            "xhigh" | "max" => Some(Self::XHigh),
            _ => None,
        }
    }

    /// Build model-request `chat_template_kwargs` for this reasoning level.
    pub fn template_kwargs(self) -> serde_json::Value {
        match self {
            Self::Off => serde_json::json!({ "enable_thinking": false, "reasoning_effort": "off" }),
            Self::Low => serde_json::json!({ "enable_thinking": true, "reasoning_effort": "low" }),
            Self::High => {
                serde_json::json!({ "enable_thinking": true, "reasoning_effort": "high" })
            }
            Self::XHigh => {
                serde_json::json!({ "enable_thinking": true, "reasoning_effort": "xhigh" })
            }
        }
    }
}

/// Incremental reasoning-vs-answer stream splitter supporting BOTH
/// `<think>...</think>` (Qwen 3.5 / 3.6 / 4) and `<|channel>thought\n...<channel|>` / `<|end|>` (Gemma 4).
#[derive(Debug, Default, Clone)]
pub struct ReasoningSplitter {
    pending: String,
    mode: SplitMode,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum SplitMode {
    #[default]
    Opening,
    ThinkTag,
    GemmaChannel,
    Answer,
}

/// Output piece produced by `ReasoningSplitter`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitChunk {
    Thought(String),
    Answer(String),
}

const THINK_OPEN: &str = "<think>";
const THINK_CLOSE: &str = "</think>";
const GEMMA_OPEN: &str = "<|channel>thought\n";
const GEMMA_OPEN_ALT: &str = "<|channel>thought";
const GEMMA_CLOSES: &[&str] = &["<channel|>", "<|channel>final\n", "<|end|>", "<|message|>"];

impl ReasoningSplitter {
    /// Feed a streaming token delta and receive separated thought/answer chunks.
    pub fn push(&mut self, delta: &str) -> Vec<SplitChunk> {
        self.pending.push_str(delta);
        let mut out = Vec::new();
        loop {
            match self.mode {
                SplitMode::Opening => {
                    let trimmed = self.pending.trim_start();
                    if let Some(rest) = trimmed.strip_prefix(THINK_OPEN) {
                        self.pending = rest.to_string();
                        self.mode = SplitMode::ThinkTag;
                    } else if let Some(rest) = trimmed
                        .strip_prefix(GEMMA_OPEN)
                        .or_else(|| trimmed.strip_prefix(GEMMA_OPEN_ALT))
                    {
                        self.pending = rest.trim_start_matches('\n').to_string();
                        self.mode = SplitMode::GemmaChannel;
                    } else if THINK_OPEN.starts_with(trimmed) || GEMMA_OPEN.starts_with(trimmed) {
                        break;
                    } else {
                        self.mode = SplitMode::Answer;
                    }
                }
                SplitMode::ThinkTag => {
                    if let Some((thought, rest)) = self.pending.split_once(THINK_CLOSE) {
                        if !thought.is_empty() {
                            out.push(SplitChunk::Thought(thought.to_string()));
                        }
                        self.pending = rest.to_string();
                        self.mode = SplitMode::Answer;
                    } else {
                        let keep = trailing_prefix_len(&self.pending, &[THINK_CLOSE]);
                        let flush_len = self.pending.len().saturating_sub(keep);
                        if flush_len > 0 {
                            let flushed: String = self.pending.drain(..flush_len).collect();
                            out.push(SplitChunk::Thought(flushed));
                        }
                        break;
                    }
                }
                SplitMode::GemmaChannel => {
                    if let Some((pos, close_len)) =
                        find_earliest_marker(&self.pending, GEMMA_CLOSES)
                    {
                        let thought = self.pending[..pos].to_string();
                        if !thought.is_empty() {
                            out.push(SplitChunk::Thought(thought));
                        }
                        self.pending = self.pending[pos + close_len..]
                            .trim_start_matches('\n')
                            .to_string();
                        self.mode = SplitMode::Answer;
                    } else {
                        let keep = trailing_prefix_len(&self.pending, GEMMA_CLOSES);
                        let flush_len = self.pending.len().saturating_sub(keep);
                        if flush_len > 0 {
                            let flushed: String = self.pending.drain(..flush_len).collect();
                            out.push(SplitChunk::Thought(flushed));
                        }
                        break;
                    }
                }
                SplitMode::Answer => {
                    if !self.pending.is_empty() {
                        out.push(SplitChunk::Answer(std::mem::take(&mut self.pending)));
                    }
                    break;
                }
            }
        }
        out
    }

    /// Flush any buffered tail at end-of-stream.
    pub fn finish(&mut self) -> Vec<SplitChunk> {
        let mut out = Vec::new();
        if !self.pending.is_empty() {
            let tail = std::mem::take(&mut self.pending);
            match self.mode {
                SplitMode::ThinkTag | SplitMode::GemmaChannel => {
                    out.push(SplitChunk::Thought(tail))
                }
                SplitMode::Opening | SplitMode::Answer => out.push(SplitChunk::Answer(tail)),
            }
        }
        self.mode = SplitMode::Opening;
        out
    }
}

fn find_earliest_marker(haystack: &str, markers: &[&str]) -> Option<(usize, usize)> {
    markers
        .iter()
        .filter_map(|m| haystack.find(m).map(|pos| (pos, m.len())))
        .min_by_key(|(pos, _)| *pos)
}

fn trailing_prefix_len(buf: &str, markers: &[&str]) -> usize {
    let mut best = 0usize;
    for &marker in markers {
        for len in (1..marker.len()).rev() {
            if buf.ends_with(&marker[..len]) {
                best = best.max(len);
                break;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::{SseEvent, SseParser};

    #[test]
    fn emits_data_for_fragmented_line() {
        let mut parser = SseParser::new();
        let part1 = br#"data: {"choices":[{"delta":{"content":"hel"}}]"#;
        let part2 = br#"}
"#;

        assert!(parser.push_bytes(part1).is_empty());

        let events = parser.push_bytes(part2);
        assert_eq!(
            events,
            vec![SseEvent::Data(
                r#"{"choices":[{"delta":{"content":"hel"}}]}"#.to_string()
            )]
        );
    }

    #[test]
    fn emits_multiple_data_lines_in_order() {
        let mut parser = SseParser::new();
        let payload = b"data: one\ndata: two\n";

        let events = parser.push_bytes(payload);
        assert_eq!(
            events,
            vec![
                SseEvent::Data("one".to_string()),
                SseEvent::Data("two".to_string())
            ]
        );
    }

    #[test]
    fn emits_done_without_corrupting_buffer() {
        let mut parser = SseParser::new();
        let part1 = b"data: [DONE]\n";
        let part2 = b"data: ok\n";

        let first = parser.push_bytes(part1);
        let second = parser.push_bytes(part2);

        assert_eq!(first, vec![SseEvent::Done]);
        assert_eq!(second, vec![SseEvent::Data("ok".to_string())]);
    }

    #[test]
    fn handles_crlf_and_lf() {
        let mut parser = SseParser::new();
        let payload = b"data: a\r\ndata: b\n";

        let events = parser.push_bytes(payload);
        assert_eq!(
            events,
            vec![
                SseEvent::Data("a".to_string()),
                SseEvent::Data("b".to_string())
            ]
        );
    }

    #[test]
    fn flushes_partial_line_on_finish() {
        let mut parser = SseParser::new();
        let payload = b"data: tail-without-newline";

        assert!(parser.push_bytes(payload).is_empty());
        assert_eq!(
            parser.finish(),
            vec![SseEvent::Data("tail-without-newline".to_string())]
        );
    }

    #[test]
    fn handles_split_utf8_across_chunks() {
        let mut parser = SseParser::new();
        // Emoji "👋" is 4 bytes in UTF-8: [0xF0, 0x9F, 0x91, 0x8B]
        let part1 = b"data: ";
        let part2 = &[0xF0, 0x9F];
        let part3 = &[0x91, 0x8B];
        let part4 = b"\n";

        assert!(parser.push_bytes(part1).is_empty());
        assert!(parser.push_bytes(part2).is_empty());
        assert!(parser.push_bytes(part3).is_empty());

        let events = parser.push_bytes(part4);
        assert_eq!(events.len(), 1);
        assert_eq!(events, vec![SseEvent::Data("👋".to_string())]);
    }
}
