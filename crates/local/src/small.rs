//! Small models for one thing each, beside the ones that answer: one listens, one reads aloud, one finds texts by their
//! meaning. Each of them runs in a llama-server of its own like every other model here, but it is asked through other doors.

use crate::fetch::is_there;
use crate::huggingface::Remote;
use crate::library::below;
use crate::server::{self, Program, Running};
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

const OWN: &str = include_str!("../../../config/small-models.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    Listen,
    Read,
    /// Turns texts into numbers that are alike when the texts say something alike.
    Find,
}

impl Does {
    pub const ALL: [Self; 3] = [Self::Listen, Self::Read, Self::Find];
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
pub struct SmallModel {
    pub id: String,
    pub does: Does,
    pub name: String,
    pub about: String,
    pub repo: String,
    pub revision: String,
    pub licence: String,
    /// As short codes, like "ms" for Malay. Only for speech.
    #[serde(default)]
    pub languages: Vec<String>,
    /// The model, and for speech the part of it that deals with the sound.
    pub files: Vec<Remote>,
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
    model: Vec<SmallModel>,
}

impl SmallModel {
    /// The first one of each kind is the one that the app suggests.
    pub fn list() -> std::result::Result<Vec<Self>, String> {
        toml::from_str::<List>(OWN).map(|l| l.model).map_err(|e| format!("config/small-models.toml: {e}"))
    }
    /// Where its files are, below the folder for models. The model itself comes first.
    pub fn places(&self) -> Vec<String> {
        self.files.iter().map(|f| format!("{}/{}", self.repo, f.path)).collect()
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
        // One thing at a time, with room for a minute of speech or for a page, and nothing of it is remembered.
        let room = if self.does == Does::Find { "2048" } else { "4096" };
        add(&["--parallel", "1", "--ctx-size", room, "--cache-ram", "0"]);
        // It would prepare for half a minute of sound. VoxCPM2 takes so much more memory for that that it broke on a Mac with
        // 8 GB. Without it all of them are ready sooner, and the first answer is as quick.
        add(&["--no-warmup"]);
        if self.card {
            // All of it or nothing: with a part in RAM it was ten times slower.
            add(&["--gpu-layers", "99", "--fit", "off"]);
        } else {
            add(&["--device", "none", "--gpu-layers", "0"]);
        }
        if self.does == Does::Find {
            // The last word of a text has seen all the others. That is how the makers of Qwen3-Embedding want it.
            add(&["--embedding", "--pooling", "last"]);
        } else if !self.card {
            add(&["--no-mmproj-offload"]);
        }
        for (name, place) in ["--model", "--mmproj"].into_iter().zip(self.places()) {
            out.extend([name.into(), below(folder, &place).into_os_string()]);
        }
        out
    }
}

/// One of these models while it runs.
pub struct Small {
    pub running: Running,
    name: String,
    pub(crate) http: Client,
}

impl Small {
    /// Starts it and waits until it is ready. `folder`: the one with the files of all models.
    pub async fn start(
        program: &Program,
        model: &SmallModel,
        folder: &Path,
        patience: Duration,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let http = Client::builder().no_proxy().build().map_err(|e| Failure::failed(e.to_string()))?;
        let running = server::start(program, &|port| Ok(model.command(folder, port)), patience, cancel).await?;
        Ok(Self { running, name: model.name.clone(), http })
    }

    /// The answer, or a sentence with the reason why there is none.
    pub(crate) async fn good(&self, answer: reqwest::Result<Response>) -> Result<Response> {
        let answer = match answer {
            Ok(answer) => answer,
            Err(e) if e.is_timeout() => {
                return Err(Failure::new(FailureKind::Timeout, format!("{} took too long. Try again.", self.name)));
            }
            Err(_) => {
                // If it has ended, its last words say why.
                let why = tokio::time::timeout(Duration::from_millis(1_500), self.running.end()).await.ok().flatten();
                let usual = || format!("{} does not answer. Try again.", self.name);
                return Err(Failure::failed(why.unwrap_or_else(usual)));
            }
        };
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        let said: Value = answer.json().await.unwrap_or_default();
        let why = said["error"]["message"].as_str().map_or(status.to_string(), |m| m.chars().take(300).collect());
        Err(Failure::failed(format!("{} answers with an error: {why}", self.name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::huggingface::{is_path, is_repo};

    #[test]
    fn the_list_is_sound() {
        let list = SmallModel::list().unwrap();
        for m in &list {
            assert!(is_repo(&m.repo) && m.revision.len() == 40 && m.licence == "apache-2.0", "{}", m.id);
            for f in &m.files {
                assert!(is_path(&f.path) && f.sha256.len() == 64 && f.size > 1_000_000, "{}: {}", m.id, f.path);
            }
            if m.does == Does::Find {
                assert_eq!(m.files.len(), 1, "{}", m.id);
            } else {
                assert_eq!(m.files.len(), 2, "{}", m.id);
                assert!(m.files[1].path.starts_with("mmproj"), "{}: the part for the sound comes second", m.id);
                assert!(m.languages.contains(&"en".to_string()), "{}", m.id);
            }
            let is_code = |l: &String| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase());
            assert!(m.languages.iter().all(is_code) && m.languages.is_sorted(), "{}", m.id);
            assert_eq!(m.does == Does::Read, !m.speakers.is_empty(), "{}", m.id);
            assert!(m.memory > m.size() && m.memory < m.size() * 4, "{}: what it takes in memory", m.id);
            assert_eq!(list.iter().filter(|o| o.id == m.id || o.repo == m.repo).count(), 1, "{}", m.id);
        }
        for does in Does::ALL {
            let first = list.iter().find(|m| m.does == does).unwrap();
            assert!(first.size() < 1_100_000_000 && !first.card, "the suggested one runs everywhere: {}", first.id);
        }
    }

    #[test]
    fn it_stays_off_the_card_and_on_this_computer() {
        let list = SmallModel::list().unwrap();
        let args = |model: &SmallModel| -> Vec<String> {
            let args = model.command(Path::new("my models"), 5_000);
            args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
        };
        for does in Does::ALL {
            let model = list.iter().find(|m| m.does == does).unwrap();
            let args = args(model);
            let has = |name: &str, value: &str| args.windows(2).any(|w| w[0] == name && w[1] == value);
            assert!(has("--host", "127.0.0.1") && has("--device", "none") && has("--log-verbosity", "4"), "{args:?}");
            let flags = ["--offline", "--no-slots", "--no-warmup"];
            assert!(flags.iter().all(|a| args.iter().any(|b| a == b)), "{args:?}");
            for (name, place) in ["--model", "--mmproj"].into_iter().zip(model.places()) {
                assert!(has(name, &below(Path::new("my models"), &place).to_string_lossy()), "{args:?}");
            }
            let find = does == Does::Find;
            assert_eq!((args.iter().any(|a| a == "--embedding"), has("--pooling", "last")), (find, find), "{args:?}");
            assert_eq!(args.iter().any(|a| a == "--mmproj"), !find, "{args:?}");
        }
        let args = args(&SmallModel { card: true, ..list[0].clone() });
        assert!(!args.iter().any(|a| a == "--device") && args.iter().any(|a| a == "99"), "{args:?}");
    }
}
