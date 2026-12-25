//! Models that listen, and models that read aloud: sound goes in, or comes out.

use crate::small::Small;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::ids::new_id;
use serde_json::{Value, json};
use std::time::Duration;
use tools::{Failure, Result};

/// Models that can speak with any voice get one of these along with every sentence.
const CLIPS: [(&str, &[u8]); 4] = [
    ("calm-woman", include_bytes!("../../../config/voices/calm-woman.wav")),
    ("warm-woman", include_bytes!("../../../config/voices/warm-woman.wav")),
    ("calm-man", include_bytes!("../../../config/voices/calm-man.wav")),
    ("deep-man", include_bytes!("../../../config/voices/deep-man.wav")),
];
/// How the window records: numbers of 16 bits, one channel, 16,000 of them a second. Between the length of the file and the
/// length of the sound stands exactly this.
const RECORDED: &[u8] = b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80>\0\0\0}\0\0\x02\0\x10\0data";
/// A minute of it. The window sends much less at a time.
const LONGEST_SOUND: usize = 60 * 16_000 * 2;
/// In bytes. The window asks for one or two sentences at a time.
const LONGEST_TEXT: usize = 2_000;
/// What the model that listens writes when there was hardly anything to hear.
const NOTHING: [&str; 2] = ["\u{55ef}\u{3002}", "\u{55ef}"];

/// llama.cpp hands sound that it does not know to other programs. So only what the window itself has recorded gets that far.
fn is_recorded(sound: &[u8]) -> bool {
    let Some((head, rest)) = sound.split_at_checked(8 + RECORDED.len() + 4) else { return false };
    let length = u32::from_le_bytes([head[40], head[41], head[42], head[43]]) as usize;
    head.starts_with(b"RIFF") && head[8..40] == *RECORDED && length == rest.len() && !rest.is_empty()
}

/// Whether a sound is much longer than anybody needs for these words. In 30 tries with a few words each, those that were read
/// well took up to 1.5 seconds and a quarter of a second for each letter.
fn runs_on(sound: &[u8], text: &str) -> bool {
    let Some(rate) = sound.get(28..32).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) else { return false };
    let seconds = (sound.len() - 44.min(sound.len())) as f64 / f64::from(rate.max(1));
    seconds > 2.0 + 0.3 * text.chars().count() as f64
}

impl Small {
    /// Writes down what is said. Nothing comes back for noise and for silence. `language`: a code such as "ms", or nothing if
    /// the model shall find it out.
    pub async fn hear(&self, sound: &[u8], language: &str) -> Result<String> {
        if !is_recorded(sound) || sound.len() > LONGEST_SOUND {
            let form =
                "This is no recording that the app can read: WAV, 16 bits, one channel, 16,000 Hz, up to a minute.";
            return Err(Failure::invalid(form));
        }
        let edge = new_id("edge");
        let mut body = Vec::with_capacity(sound.len() + 512);
        if !language.is_empty() {
            let field = format!("--{edge}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\n{language}\r\n");
            body.extend(field.as_bytes());
        }
        let file = "Content-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav";
        body.extend(format!("--{edge}\r\n{file}\r\n\r\n").as_bytes());
        body.extend(sound);
        body.extend(format!("\r\n--{edge}--\r\n").as_bytes());
        let ask = self
            .http
            .post(format!("{}/v1/audio/transcriptions", self.running.address))
            .bearer_auth(&self.running.key)
            .header("content-type", format!("multipart/form-data; boundary={edge}"))
            .timeout(Duration::from_secs(60))
            .body(body);
        let answer = self.good(ask.send().await).await?.json::<Value>().await;
        let answer = answer.map_err(|_| Failure::failed("The model that listens broke off. Try again."))?;
        let text = answer["text"].as_str().unwrap_or_default().trim();
        Ok(if NOTHING.contains(&text) { String::new() } else { text.to_string() })
    }

    /// Reads a text aloud. What comes back is a WAV file.
    pub async fn say(&self, text: &str, speaker: &str, speed: f64) -> Result<Vec<u8>> {
        let text = text.trim();
        if text.is_empty() || text.len() > LONGEST_TEXT {
            return Err(Failure::invalid("One or two sentences at a time can be read aloud."));
        }
        let mut line = json!({ "input": text, "response_format": "wav" });
        let Some((_, clip)) = CLIPS.iter().find(|(id, _)| *id == speaker) else {
            line["voice"] = json!(speaker);
            if (speed - 1.0).abs() > 0.01 {
                line["speed"] = json!(speed);
            }
            return self.sound(&line).await;
        };
        // Words in brackets at the beginning would describe a voice.
        line["input"] = json!(text.trim_start_matches(['(', '\u{ff08}', ' ']));
        line["speaker_ref_b64"] = json!(STANDARD.encode(clip));
        line["seed"] = json!(1);
        let first = self.sound(&line).await?;
        if !runs_on(&first, text) {
            return Ok(first);
        }
        // A known weakness of this kind after few words. The next seed usually does better.
        line["seed"] = json!(2);
        let second = self.sound(&line).await?;
        Ok(if second.len() < first.len() { second } else { first })
    }

    async fn sound(&self, line: &Value) -> Result<Vec<u8>> {
        let ask = self.http.post(format!("{}/tts", self.running.address)).bearer_auth(&self.running.key);
        let answer = self.good(ask.timeout(Duration::from_secs(120)).json(line).send().await).await?;
        let sound = answer.bytes().await;
        sound.map(|b| b.to_vec()).map_err(|_| Failure::failed("The model that reads aloud broke off. Try again."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend;
    use crate::small::SmallModel;
    use std::path::Path;
    use tokio_util::sync::CancellationToken;
    use tools::FailureKind;

    #[test]
    fn a_model_that_speaks_with_any_voice_has_clips() {
        for m in SmallModel::list().unwrap() {
            let clips = m.speakers.iter().filter(|s| CLIPS.iter().any(|(id, _)| *id == s.id)).count();
            assert_eq!(clips, if m.card { m.speakers.len() } else { 0 }, "{}", m.id);
        }
        for (id, clip) in CLIPS {
            assert!(is_recorded(clip) && (100_000..200_000).contains(&clip.len()), "{id}: 3 to 6 seconds");
        }
    }

    #[test]
    fn only_a_recording_goes_in() {
        let good = pretend::spoken("Hello");
        assert!(is_recorded(&good));
        let with = |at: usize, byte: u8| {
            let mut other = good.clone();
            other[at] = byte;
            other
        };
        assert!(!is_recorded(&with(22, 2)), "two channels");
        assert!(!is_recorded(&with(20, 3)), "another kind of numbers");
        assert!(!is_recorded(&with(40, 4)), "another length than it says");
        assert!(!is_recorded(&good[..44]) && !is_recorded(b"RIFF") && !is_recorded(b"\x1aE\xdf\xa3 a video"));
    }

    #[tokio::test]
    async fn sound_goes_in_and_comes_out() {
        let model = SmallModel::list().unwrap().remove(0);
        let program = pretend::program("pretend::tests::play", "good");
        let (patience, cancel) = (Duration::from_secs(20), CancellationToken::new());
        let voice = Small::start(&program, &model, Path::new("models"), patience, &cancel).await.unwrap();
        assert_eq!(voice.hear(&pretend::spoken("Make it green."), "").await.unwrap(), "Make it green.");
        assert_eq!(voice.hear(&pretend::spoken("Jadikan hijau."), "ms").await.unwrap(), "Jadikan hijau. (ms)");
        assert_eq!(voice.hear(&pretend::spoken(NOTHING[0]), "").await.unwrap(), "", "it heard nothing");
        assert_eq!(voice.hear(b"RIFF", "").await.unwrap_err().kind, FailureKind::Invalid);
        let sound = voice.say(" It is green now. ", "af_heart", 1.0).await.unwrap();
        assert_eq!(sound, pretend::spoken("af_heart 1: It is green now."));
        assert_eq!(voice.say("Done.", "af_sky", 1.5).await.unwrap(), pretend::spoken("af_sky 1.5: Done."));
        assert_eq!(voice.say(" \n", "af_sky", 1.0).await.unwrap_err().kind, FailureKind::Invalid);
        // One that speaks with any voice gets a clip along, and a second chance when it does not stop.
        let clip = voice.say("(Really.) Yes.", "calm-man", 1.5).await.unwrap();
        assert_eq!(clip, pretend::spoken("a clip of 170476 bytes 1: Really.) Yes."));
        let again = voice.say(pretend::ENDLESS, "calm-man", 1.0).await.unwrap();
        assert_eq!(again, pretend::spoken(&format!("a clip of 170476 bytes 1: {}", pretend::ENDLESS)));
        let why = voice.say("Hello", "nobody", 1.0).await.unwrap_err().message;
        assert!(why.contains("unknown voice"), "{why}");
        voice.running.stop().await;
        let why = voice.hear(&pretend::spoken("x"), "").await.unwrap_err().message;
        assert!(why.contains("does not answer"), "{why}");
    }
}
