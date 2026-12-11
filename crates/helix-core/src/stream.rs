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
