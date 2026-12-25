//! Models that listen, and models that read aloud. Each of them runs in a llama-server of its own like every other model
//! here, but it is asked through other doors: sound goes in, or comes out.

use crate::fetch::is_there;
use crate::huggingface::Remote;
use crate::library::below;
use crate::server::{self, Program, Running};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::ids::new_id;
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

const OWN: &str = include_str!("../../../config/voice.toml");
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    Listen,
    Read,
}

/// One of the voices that a model can read with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speaker {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceModel {
    pub id: String,
    pub does: Does,
    pub name: String,
    pub about: String,
    pub repo: String,
    pub revision: String,
    pub licence: String,
    /// As short codes, like "ms" for Malay.
    pub languages: Vec<String>,
    /// The model, and the part of it that deals with the sound.
    pub files: [Remote; 2],
    /// Bytes that it takes while it runs.
    pub memory: u64,
    /// It is only quick enough on a graphics card.
    #[serde(default)]
    pub card: bool,
    /// It can speak faster or slower.
    #[serde(default)]
    pub speed: bool,
    #[serde(default)]
    pub speakers: Vec<Speaker>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    model: Vec<VoiceModel>,
}

impl VoiceModel {
    /// The first one of each kind is the one that the app suggests.
    pub fn list() -> std::result::Result<Vec<Self>, String> {
        toml::from_str::<List>(OWN).map(|l| l.model).map_err(|e| format!("config/voice.toml: {e}"))
    }
    /// Where its files are, below the folder for models.
    pub fn places(&self) -> [String; 2] {
        self.files.each_ref().map(|f| format!("{}/{}", self.repo, f.path))
    }
    pub fn is_here(&self, folder: &Path) -> bool {
        self.places().iter().zip(&self.files).all(|(place, file)| is_there(&below(folder, place), file.size))
    }
    /// Bytes to download.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    /// The voice with this name, or the first one.
    pub fn speaker(&self, id: &str) -> Option<&Speaker> {
        self.speakers.iter().find(|s| s.id == id).or(self.speakers.first())
    }

    fn command(&self, folder: &Path, port: u16) -> Vec<OsString> {
        let mut out: Vec<OsString> = Vec::new();
        let mut add = |parts: &[&str]| out.extend(parts.iter().map(OsString::from));
        // Only this computer reaches it, only with the key that it gets in its environment, and it loads nothing by itself.
        add(&["--host", "127.0.0.1", "--port", &port.to_string(), "--alias", &self.id]);
        add(&["--no-ui", "--no-slots", "--offline", "--cors-origins", "localhost"]);
        // One level more would write down what people say.
        add(&["--log-colors", "off", "--no-log-prefix", "--log-verbosity", "4"]);
        // One thing at a time, with room for a minute of speech, and nothing of it is remembered.
        add(&["--parallel", "1", "--ctx-size", "4096", "--cache-ram", "0"]);
        // It would prepare for half a minute of sound. VoxCPM2 takes so much more memory for that that it broke on a Mac with
        // 8 GB. Without it all of them are ready sooner, and the first answer is as quick.
        add(&["--no-warmup"]);
        if self.card {
            // All of it or nothing: with a part in RAM it was ten times slower.
            add(&["--gpu-layers", "99", "--fit", "off"]);
        } else {
            add(&["--device", "none", "--gpu-layers", "0", "--no-mmproj-offload"]);
        }
        let [model, sound] = self.places().map(|p| below(folder, &p).into_os_string());
        out.extend(["--model".into(), model, "--mmproj".into(), sound]);
        out
    }
}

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

/// One of these models while it runs.
pub struct Voice {
    pub running: Running,
    http: Client,
}

impl Voice {
    /// Starts it and waits until it is ready. `folder`: the one with the files of all models.
    pub async fn start(
        program: &Program,
        model: &VoiceModel,
        folder: &Path,
        patience: Duration,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let http = Client::builder().no_proxy().build().map_err(|e| Failure::failed(e.to_string()))?;
        let running = server::start(program, &|port| Ok(model.command(folder, port)), patience, cancel).await?;
        Ok(Self { running, http })
    }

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

    /// The answer, or a sentence with the reason why there is none.
    async fn good(&self, answer: reqwest::Result<Response>) -> Result<Response> {
        let answer = match answer {
            Ok(answer) => answer,
            Err(e) if e.is_timeout() => {
                return Err(Failure::new(FailureKind::Timeout, "The model for speech took too long. Try again."));
            }
            Err(_) => {
                // If it has ended, its last words say why.
                let why = tokio::time::timeout(Duration::from_millis(1_500), self.running.end()).await.ok().flatten();
                let usual = "The model for speech does not answer. Try again.";
                return Err(Failure::failed(why.unwrap_or_else(|| usual.into())));
            }
        };
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        let said: Value = answer.json().await.unwrap_or_default();
        let why = said["error"]["message"].as_str().map_or(status.to_string(), |m| m.chars().take(300).collect());
        Err(Failure::failed(format!("The model for speech answers with an error: {why}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::huggingface::{is_path, is_repo};
    use crate::pretend;

    #[test]
    fn the_list_is_sound() {
        let list = VoiceModel::list().unwrap();
        for m in &list {
            assert!(is_repo(&m.repo) && m.revision.len() == 40 && m.licence == "apache-2.0", "{}", m.id);
            for f in &m.files {
                assert!(is_path(&f.path) && f.sha256.len() == 64 && f.size > 1_000_000, "{}: {}", m.id, f.path);
            }
            assert!(m.files[1].path.starts_with("mmproj"), "{}: the part for the sound comes second", m.id);
            let is_code = |l: &String| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase());
            assert!(m.languages.iter().all(is_code) && m.languages.is_sorted(), "{}", m.id);
            assert!(m.languages.contains(&"en".to_string()), "{}", m.id);
            assert_eq!(m.does == Does::Read, !m.speakers.is_empty(), "{}", m.id);
            assert!(m.memory > m.size() && m.memory < m.size() * 4, "{}: what it takes in memory", m.id);
            let clips = m.speakers.iter().filter(|s| CLIPS.iter().any(|(id, _)| *id == s.id)).count();
            assert_eq!(clips, if m.card { m.speakers.len() } else { 0 }, "{}", m.id);
            assert_eq!(list.iter().filter(|o| o.id == m.id || o.repo == m.repo).count(), 1, "{}", m.id);
        }
        for does in [Does::Listen, Does::Read] {
            let first = list.iter().find(|m| m.does == does).unwrap();
            assert!(first.size() < 1_100_000_000 && !first.card, "the suggested one runs everywhere: {}", first.id);
        }
        for (id, clip) in CLIPS {
            assert!(is_recorded(clip) && (100_000..200_000).contains(&clip.len()), "{id}: 3 to 6 seconds");
        }
    }

    #[test]
    fn it_stays_off_the_card_and_on_this_computer() {
        let model = VoiceModel::list().unwrap().remove(0);
        let args = model.command(Path::new("my models"), 5_000);
        let args: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        let has = |name: &str, value: &str| args.windows(2).any(|w| w[0] == name && w[1] == value);
        assert!(has("--host", "127.0.0.1") && has("--device", "none") && has("--log-verbosity", "4"), "{args:?}");
        let flags = ["--offline", "--no-mmproj-offload", "--no-slots", "--no-warmup"];
        assert!(flags.iter().all(|a| args.iter().any(|b| a == b)), "{args:?}");
        let first = below(Path::new("my models"), &model.places()[0]);
        assert!(has("--model", &first.to_string_lossy()), "{args:?}");
        let args = VoiceModel { card: true, ..model }.command(Path::new("my models"), 5_000);
        assert!(!args.iter().any(|a| a == "--device") && args.iter().any(|a| a == "99"), "{args:?}");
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
        let model = VoiceModel::list().unwrap().remove(0);
        let program = pretend::program("pretend::tests::play", "good");
        let (patience, cancel) = (Duration::from_secs(20), CancellationToken::new());
        let voice = Voice::start(&program, &model, Path::new("models"), patience, &cancel).await.unwrap();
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
