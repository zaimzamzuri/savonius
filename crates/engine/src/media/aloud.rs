//! A text as a sound file. The voice is the one that also reads answers aloud, here or on another PC of the user. It reads
//! one or two sentences at a time, and the parts are put together here.

use super::{Media, Piece, stopped};
use crate::settings::{Pcs, Voice};
use local::media::Stand;
use local::small::Does;
use local::wav;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// Seconds of silence after a sentence, and after a paragraph.
const PAUSE: f64 = 0.15;
const REST: f64 = 0.5;
/// In letters. Something shorter goes along with the next sentence, or a "Dr." would be a sentence of its own.
const SHORT: usize = 40;
const MOST: usize = 300;

fn letters(text: &str) -> usize {
    text.chars().count()
}

/// Cuts a text that is too long for one breath at a comma, or else between two words.
fn breaths(sentence: &str, out: &mut Vec<String>) {
    let mut rest = sentence.trim();
    while letters(rest) > MOST {
        let end = rest.char_indices().nth(MOST).map_or(rest.len(), |(at, _)| at);
        let after = |c: char| rest[..end].rfind(c).map(|at| at + c.len_utf8()).filter(|at| *at > end / 3);
        let cut = [',', ';', ':', '，', '、', ' '].into_iter().find_map(after).unwrap_or(end);
        out.push(rest[..cut].trim().to_string());
        rest = rest[cut..].trim();
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
}

/// The parts of a text, and how long the voice rests after each one.
fn parts(text: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for paragraph in text.lines().map(str::trim).filter(|l| l.chars().any(char::is_alphanumeric)) {
        let (mut sentences, mut now) = (Vec::new(), String::new());
        let mut signs = paragraph.chars().peekable();
        while let Some(c) = signs.next() {
            now.push(c);
            let ends = match c {
                '。' | '！' | '？' => true,
                '.' | '!' | '?' | '…' => signs.peek().is_none_or(|next| next.is_whitespace()),
                _ => false,
            };
            if ends && letters(now.trim()) >= SHORT {
                breaths(&std::mem::take(&mut now), &mut sentences);
            }
        }
        breaths(&now, &mut sentences);
        let last = sentences.len().saturating_sub(1);
        out.extend(sentences.into_iter().enumerate().map(|(n, s)| (s, if n == last { REST } else { PAUSE })));
    }
    if let Some(end) = out.last_mut() {
        end.1 = 0.0;
    }
    out
}

impl Media {
    /// Id and name of the model that would read now.
    pub(super) fn reader(&self, id: Option<&str>) -> Result<(String, String)> {
        let mut how = self.settings.get().voice.clone();
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            how.reads = id.into();
        }
        let missing = || {
            Failure::new(FailureKind::NotFound, "There is no voice here yet. One click on the page Media brings it.")
        };
        let (model, here) = self.local.small_one(Does::Read, &how).ok_or_else(missing)?;
        // Another PC may do it, and has the model.
        if here || self.pcs.chosen(Pcs::READ).is_some() { Ok((model.id, model.name)) } else { Err(missing()) }
    }

    /// Who reads, and how fast.
    pub(super) fn how_to_read(&self, given: &Map<String, Value>) -> Result<Map<String, Value>> {
        if let Some(other) = given.keys().find(|k| !matches!(k.as_str(), "speaker" | "speed")) {
            return Err(Failure::invalid(format!("A voice has no value \"{other}\".")));
        }
        let how = self.settings.get().voice.clone();
        let speaker = given.get("speaker").and_then(Value::as_str).unwrap_or(&how.speaker);
        let speed = match given.get("speed") {
            None | Some(Value::Null) => how.speed,
            Some(speed) => speed.as_f64().ok_or_else(|| Failure::invalid("Speed: write a number."))?,
        };
        let (slowest, fastest) = (crate::local_models::SLOWEST, crate::local_models::FASTEST);
        if !(slowest..=fastest).contains(&speed) {
            return Err(Failure::invalid(format!("Speed may be from {slowest} to {fastest}.")));
        }
        let values = json!({ "speaker": speaker, "speed": speed });
        Ok(values.as_object().cloned().unwrap_or_default())
    }

    async fn say(&self, text: &str, how: &Voice) -> Result<Vec<u8>> {
        match self.pcs.chosen(Pcs::READ) {
            Some(pc) => self.pcs.say(&pc, text, how).await,
            None => self.local.say(text, how).await,
        }
    }

    pub(super) async fn read_aloud(self: &Arc<Self>, piece: &Piece, cancel: &CancellationToken) -> Result<Vec<u8>> {
        let mut how = self.settings.get().voice.clone();
        how.reads.clone_from(&piece.model);
        how.speaker = piece.values.get("speaker").and_then(Value::as_str).unwrap_or_default().into();
        how.speed = piece.values.get("speed").and_then(Value::as_f64).unwrap_or(1.0);
        let parts = parts(&piece.words);
        if parts.is_empty() {
            return Err(Failure::invalid("There is nothing in this text that can be read aloud."));
        }
        self.stands(&piece.id, Stand { what: "loading", share: 0.0 });
        let mut sounds = Vec::new();
        let all = parts.len() as f64;
        for (text, pause) in parts {
            let sound = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(stopped()),
                sound = self.say(&text, &how) => sound?,
            };
            sounds.push((sound, pause));
            self.stands(&piece.id, Stand { what: "making", share: sounds.len() as f64 / all });
        }
        let cannot = || Failure::failed("The parts of the text could not be put together. Try it once more.");
        wav::join(&sounds).ok_or_else(cannot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<String> {
        parts(text).into_iter().map(|(t, _)| t).collect()
    }

    #[test]
    fn a_text_is_read_sentence_by_sentence() {
        let text = "Dr. Smith opened the small shop at nine. Nobody came! Why?\n\n* * *\nThen the rain stopped.";
        let expected = ["Dr. Smith opened the small shop at nine.", "Nobody came! Why?", "Then the rain stopped."];
        assert_eq!(cut(text), expected);
        assert_eq!(parts(text).iter().map(|p| p.1).collect::<Vec<_>>(), [PAUSE, REST, 0.0]);
        assert_eq!(
            cut("Version 2.5 costs 3.50 and runs on every computer that we know."),
            ["Version 2.5 costs 3.50 and runs on every computer that we know."]
        );
        let long = "这家小店每天早上九点开门，".repeat(4);
        assert_eq!(cut(&format!("{long}好。{long}好。")).len(), 2, "there is no space after such a stop");
        assert!(cut(" \n--\n***").is_empty());
    }

    #[test]
    fn a_long_sentence_is_cut_at_a_comma_or_between_words() {
        let with = format!("{}, {}", "word ".repeat(40).trim(), "more ".repeat(40).trim());
        assert_eq!(cut(&with), [format!("{},", "word ".repeat(40).trim()), "more ".repeat(40).trim().to_string()]);
        let without = "word ".repeat(200);
        let all = cut(&without);
        assert!(all.iter().all(|p| letters(p) <= MOST && !p.starts_with(' ')), "{all:?}");
        assert_eq!(all.join(" "), without.trim());
        assert_eq!(cut(&"ä".repeat(700)).iter().map(|p| letters(p)).collect::<Vec<_>>(), [300, 300, 100]);
    }
}
