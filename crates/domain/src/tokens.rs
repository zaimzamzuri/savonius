//! A careful guess of how many tokens a text has, without shipping any model's word list.
//! Each route corrects the guess with what its provider really counted (see `Calibration`).

use crate::chat::{ChatRequest, Message, Part, ResponseFormat};
use serde::{Deserialize, Serialize};

pub fn estimate_text(text: &str) -> u32 {
    let mut tokens = 0f64;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_alphabetic() {
            // A word, or one part of a camelCase name.
            let (mut length, mut previous) = (1u32, c);
            while let Some(&next) = chars.peek() {
                if !next.is_ascii_alphabetic() || (previous.is_ascii_lowercase() && next.is_ascii_uppercase()) {
                    break;
                }
                length += 1;
                previous = next;
                chars.next();
            }
            tokens += if length <= 7 { 1.0 } else { 1.0 + (length - 7) as f64 / 5.0 };
        } else if c.is_ascii_digit() {
            let mut length = 1u32;
            while chars.next_if(char::is_ascii_digit).is_some() {
                length += 1;
            }
            tokens += (length as f64 / 2.0).ceil();
        } else if c == ' ' {
            // One space belongs to the next word; more of them are a token.
            if chars.next_if_eq(&' ').is_some() {
                while chars.next_if_eq(&' ').is_some() {}
                tokens += 1.0;
            }
        } else if c == '\n' || c == '\r' || c == '\t' {
            while chars.next_if(|n| matches!(n, '\n' | '\r' | '\t' | ' ')).is_some() {}
            tokens += 1.0;
        } else if c.is_ascii() {
            let mut length = 1u32;
            while chars.next_if_eq(&c).is_some() {
                length += 1;
            }
            tokens += 0.8 + length as f64 / 8.0;
        } else {
            tokens += match c as u32 {
                // Letters with accents, Greek, Cyrillic
                0x80..=0x52F => 0.7,
                // Chinese, Japanese, Korean
                0x3040..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF => 1.1,
                // Hebrew, Arabic, Indian and South-East Asian scripts
                0x590..=0x1CFF => 0.9,
                0x1F000.. => 2.5,
                _ => 1.0,
            };
        }
    }
    tokens.ceil() as u32
}

/// Used where a picture's price in tokens is not known: on the high side of what providers publish.
const IMAGE_TOKENS: u32 = 1_600;
const MESSAGE_OVERHEAD: u32 = 5;
const TOOL_OVERHEAD: u32 = 12;

pub fn estimate_message(message: &Message) -> u32 {
    let mut total = MESSAGE_OVERHEAD;
    for part in &message.parts {
        total = total.saturating_add(match part {
            Part::Text { text } => estimate_text(text),
            Part::Image { .. } => IMAGE_TOKENS,
            // 32 tokens a second at a low bit rate; files at about the size of their text.
            Part::Audio { data, .. } => (data.len() as u32 / 400).max(200),
            Part::File { data, .. } => (data.len() as u32 / 5).max(500),
        });
    }
    for call in &message.tool_calls {
        total = total.saturating_add(TOOL_OVERHEAD + estimate_text(&call.name) + estimate_text(&call.arguments));
    }
    total
}

pub fn estimate_request(request: &ChatRequest) -> u32 {
    let mut total = request.messages.iter().map(estimate_message).fold(8u32, u32::saturating_add);
    for tool in &request.tools {
        let schema = tool.parameters.to_string();
        total = total.saturating_add(
            TOOL_OVERHEAD + estimate_text(&tool.name) + estimate_text(&tool.description) + estimate_text(&schema),
        );
    }
    if let Some(ResponseFormat::Schema { schema, .. }) = &request.response_format {
        total = total.saturating_add(estimate_text(&schema.to_string()));
    }
    total
}

/// Learns how far the guess is off for one route: the provider's count divided by ours.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub factor: f64,
    pub samples: u32,
}

impl Default for Calibration {
    fn default() -> Self {
        Self { factor: 1.0, samples: 0 }
    }
}

impl Calibration {
    pub fn learn(&mut self, guessed: u32, counted: u64) {
        // Tiny requests are mostly fixed overhead and say little about the text.
        if guessed < 50 || counted == 0 {
            return;
        }
        let seen = (counted as f64 / guessed as f64).clamp(0.3, 4.0);
        self.samples = self.samples.saturating_add(1);
        let weight = (1.0 / self.samples as f64).max(0.1);
        self.factor += (seen - self.factor) * weight;
    }
    /// The guess with a safety margin that shrinks as the route is better known.
    pub fn apply(&self, guessed: u32) -> u32 {
        let margin = match self.samples {
            0 => 1.25,
            1..=4 => 1.15,
            _ => 1.08,
        };
        (guessed as f64 * self.factor * margin).ceil() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::ToolSpec;

    #[test]
    fn plain_words_are_about_one_token_each() {
        let n = estimate_text("The quick brown fox jumps over the lazy dog.");
        assert!((9..=12).contains(&n), "{n}");
        assert_eq!(estimate_text(""), 0);
    }

    #[test]
    fn long_requests_add_everything_up() {
        let mut request = ChatRequest { messages: vec![Message::user("hello world")], ..Default::default() };
        let small = estimate_request(&request);
        request.tools.push(ToolSpec {
            name: "read_file".into(),
            description: "Reads a file".into(),
            parameters: serde_json::json!({"type":"object","properties":{"path":{"type":"string"}}}),
        });
        let with_tool = estimate_request(&request);
        assert!(with_tool > small + 25, "{small} {with_tool}");
        request.messages[0].parts.push(Part::Image { mime: "image/png".into(), data: "AAAA".into() });
        assert_eq!(estimate_request(&request), with_tool + IMAGE_TOKENS);
    }

    #[test]
    fn calibration_moves_towards_the_real_count() {
        let mut c = Calibration::default();
        assert_eq!(c.apply(100), 125);
        for _ in 0..20 {
            c.learn(1000, 1500);
        }
        assert!((c.factor - 1.5).abs() < 0.01);
        assert!(c.apply(1000) >= 1500);
        c.learn(10, 900);
        assert!((c.factor - 1.5).abs() < 0.01, "a tiny request changes nothing");
    }
}
