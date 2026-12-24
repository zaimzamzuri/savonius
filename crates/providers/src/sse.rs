//! Reads a server-sent event stream that arrives in pieces of any size.

pub const MAX_EVENT: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    buffer: Vec<u8>,
    current: SseEvent,
    has_data: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

impl SseParser {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<SseEvent>, TooLong> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() + self.current.data.len() > MAX_EVENT {
            return Err(TooLong);
        }
        let mut out = Vec::new();
        let mut start = 0;
        while let Some(offset) = self.buffer[start..].iter().position(|b| matches!(b, b'\n' | b'\r')) {
            let end = start + offset;
            let mut next = end + 1;
            if self.buffer[end] == b'\r' {
                match self.buffer.get(next) {
                    Some(b'\n') => next += 1,
                    Some(_) => {}
                    // The other half of the line end may still be on its way.
                    None => break,
                }
            }
            let line = String::from_utf8_lossy(&self.buffer[start..end]).into_owned();
            self.line(line.trim_start_matches('\u{feff}'), &mut out);
            start = next;
        }
        self.buffer.drain(..start);
        Ok(out)
    }

    /// What was left when the connection closed without a final empty line.
    pub fn finish(&mut self) -> Option<SseEvent> {
        let mut out = Vec::new();
        let rest = String::from_utf8_lossy(&std::mem::take(&mut self.buffer)).into_owned();
        self.line(rest.trim_end_matches('\r'), &mut out);
        self.line("", &mut out);
        out.pop()
    }

    fn line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if self.has_data {
                out.push(std::mem::take(&mut self.current));
            } else {
                self.current = SseEvent::default();
            }
            self.has_data = false;
            return;
        }
        // A line that starts with a colon is a comment; providers send them to keep the connection open.
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" => {
                if self.has_data {
                    self.current.data.push('\n');
                }
                self.current.data.push_str(value);
                self.has_data = true;
            }
            "event" => self.current.event = value.to_string(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(events: Vec<SseEvent>) -> Vec<String> {
        events.into_iter().map(|e| e.data).collect()
    }

    #[test]
    fn reads_the_same_whatever_the_pieces() {
        let text = "\u{feff}: hello\r\n\r\nevent: message\r\ndata: {\"a\":\"é😀\"}\r\n\r\ndata: one\ndata: two\n\ndata:[DONE]\r\r";
        let whole = data(SseParser::default().push(format!("{text}x").as_bytes()).unwrap());
        assert_eq!(whole, ["{\"a\":\"é😀\"}", "one\ntwo", "[DONE]"]);
        for size in 1..20 {
            let mut parser = SseParser::default();
            let mut events = Vec::new();
            for piece in text.as_bytes().chunks(size) {
                events.extend(parser.push(piece).unwrap());
            }
            events.extend(parser.finish());
            assert_eq!(data(events), whole, "pieces of {size}");
        }
    }

    #[test]
    fn keeps_an_event_that_was_not_finished() {
        let mut parser = SseParser::default();
        assert!(parser.push(b"data: half").unwrap().is_empty());
        assert_eq!(parser.finish().unwrap().data, "half");
        assert_eq!(parser.finish(), None);
    }

    #[test]
    fn a_stream_without_an_end_does_not_fill_the_memory() {
        let mut parser = SseParser::default();
        let block = vec![b'a'; 1024 * 1024];
        assert!((0..20).any(|_| parser.push(&block).is_err()));
    }
}
