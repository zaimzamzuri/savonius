//! Pictures, videos, music and sounds, made on this computer. Two programs do the work: one for what can be seen, and one for
//! what can be heard. Every job starts its program anew. So nothing stays in memory, nothing listens, and to stop a job is
//! to end its program.

use crate::fetch::is_there;
use crate::huggingface::Remote;
use crate::library::below;
use crate::machine::Machine;
use crate::program::Builds;
use crate::server::{Program, cannot_run, short};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;
use tools::process::{self, Launch, Started};
use tools::{Failure, Result};

const OWN: &str = include_str!("../../../config/media.toml");
/// In letters. The models read the first few hundred words of it.
pub const LONGEST: usize = 10_000;
const LONGEST_LINE: usize = 500;
/// The last lines of a program say why it ended.
const LOG_LINES: usize = 80;
/// What a program shows of a picture that is not done.
pub const PREVIEW: &str = "preview.webp";
/// Wan works on four pictures at a time, after the first one.
const AT_ONCE: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Makes {
    Picture,
    Video,
    Music,
    Sound,
    /// A text that is read aloud. The small models do that, which also read answers aloud.
    Speech,
    /// The words of a video, for the editor. Nobody asks for this one, and nothing of it is in the gallery.
    Words,
}

impl Makes {
    /// What one can ask for.
    pub const ALL: [Self; 5] = [Self::Picture, Self::Video, Self::Music, Self::Sound, Self::Speech];

    /// Music and sounds come from another program than pictures and videos.
    pub fn is_heard(self) -> bool {
        !matches!(self, Self::Picture | Self::Video)
    }
    pub fn word(self) -> &'static str {
        match self {
            Self::Picture => "picture",
            Self::Video => "video",
            Self::Music => "music",
            Self::Sound => "sound",
            Self::Speech => "speech",
            Self::Words => "words",
        }
    }
    pub fn one(self) -> &'static str {
        match self {
            Self::Picture => "a picture",
            Self::Video => "a video",
            Self::Music => "music",
            Self::Sound => "a sound",
            Self::Speech => "a spoken text",
            Self::Words => "the words of a video",
        }
    }
    pub fn many(self) -> &'static str {
        match self {
            Self::Picture => "pictures",
            Self::Video => "videos",
            Self::Music => "music",
            Self::Sound => "sounds",
            Self::Speech => "spoken texts",
            Self::Words => "the words of a video",
        }
    }
    /// How the file ends that comes out.
    pub fn ending(self) -> &'static str {
        match self {
            Self::Picture => "png",
            Self::Video => "webm",
            Self::Music | Self::Sound | Self::Speech => "wav",
            Self::Words => "json",
        }
    }
}

/// The first word in the id of a build: the part of the program that does the work.
pub fn backend_of(build: &str) -> &str {
    build.split('-').next().unwrap_or(build)
}

/// The programs, and the models that they run.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workshop {
    pub pictures: Builds,
    pub sounds: Builds,
    /// FFmpeg, which cuts videos.
    pub films: Builds,
    #[serde(rename = "model")]
    pub models: Vec<MediaModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaModel {
    pub id: String,
    pub makes: Makes,
    pub name: String,
    pub about: String,
    pub licence: String,
    pub page: String,
    /// Bytes of graphics memory from which on it works well.
    pub card: u64,
    /// Bytes with which all of it has room at once.
    pub memory: u64,
    /// What audio.cpp calls this kind of model.
    #[serde(default)]
    pub family: String,
    /// Another one in this list whose values and other files are also those of this one.
    #[serde(default)]
    pub same_as: String,
    /// Given to the program with every job.
    #[serde(default)]
    pub fixed: Vec<String>,
    /// Usual sizes: a name, the width and the height.
    #[serde(default)]
    pub shapes: Vec<(String, u32, u32)>,
    /// It can go on from a picture.
    #[serde(default)]
    pub begins: bool,
    /// For one that writes down words: the languages it understands.
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(rename = "part")]
    pub parts: Vec<Part>,
    #[serde(rename = "dial", default)]
    pub dials: Vec<Dial>,
}

/// A file of a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// How the program is told about it.
    pub option: String,
    /// What it is, if it is not the model itself.
    #[serde(default)]
    pub what: String,
    /// It is also a model that answers in the chat.
    #[serde(default)]
    pub answers: bool,
    pub repo: String,
    pub revision: String,
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

impl Part {
    /// Below the folder for models.
    pub fn place(&self) -> String {
        format!("{}/{}", self.repo, self.path)
    }
    pub fn file(&self) -> Remote {
        Remote { path: self.path.clone(), size: self.size, sha256: self.sha256.clone(), ..Default::default() }
    }
    pub fn is_here(&self, folder: &Path) -> bool {
        is_there(&below(folder, &self.place()), self.size)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Whole,
    Number,
    Text,
    Lines,
    Choice,
}

/// A value that the user can change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dial {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub kind: Kind,
    /// Nothing: the model decides, as long as nobody else does.
    #[serde(default)]
    pub usual: Value,
    #[serde(default)]
    pub least: Option<f64>,
    #[serde(default)]
    pub most: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub choices: Vec<String>,
    /// What the model is told when it stays empty.
    #[serde(default)]
    pub none: String,
    /// Where the program takes it. "adds": only what stands there for the value.
    pub goes: String,
    #[serde(default, skip_serializing)]
    pub adds: BTreeMap<String, Vec<String>>,
    /// It belongs to what everybody sets.
    #[serde(default)]
    pub first: bool,
}

impl Dial {
    fn check(&self, given: Option<&Value>) -> Result<Value> {
        let name = &self.name;
        let given = match given {
            None | Some(Value::Null) => return Ok(self.usual.clone()),
            Some(Value::String(text)) if text.trim().is_empty() => return Ok(self.usual.clone()),
            Some(given) => given,
        };
        match self.kind {
            Kind::Whole | Kind::Number => {
                let number = given.as_f64().or_else(|| given.as_str()?.trim().parse().ok());
                let number = number
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| Failure::invalid(format!("{name}: write a number.")))?;
                let step = self.step.unwrap_or(if self.kind == Kind::Whole { 1.0 } else { 0.01 });
                // A step such as 0.1 is not an exact number for a computer.
                let near = ((number / step).round() * step * 1_000.0).round() / 1_000.0;
                let (least, most) = (self.least.unwrap_or(f64::MIN), self.most.unwrap_or(f64::MAX));
                if !(least..=most).contains(&near) {
                    return Err(Failure::invalid(format!("{name} may be from {least} to {most}.")));
                }
                Ok(if self.kind == Kind::Whole { json!(near as i64) } else { json!(near) })
            }
            Kind::Text | Kind::Lines => {
                let text = given.as_str().map(str::trim).unwrap_or_default();
                let most = if self.kind == Kind::Text { LONGEST_LINE } else { LONGEST };
                if text.chars().count() > most {
                    return Err(Failure::invalid(format!("{name} may have up to {most} letters.")));
                }
                Ok(json!(if self.kind == Kind::Text { text.replace(['\n', '\r'], " ") } else { text.to_string() }))
            }
            Kind::Choice => {
                let text = given.as_str().map(str::to_string).unwrap_or_else(|| given.to_string());
                if !self.choices.contains(&text) {
                    return Err(Failure::invalid(format!("{name} can be {}.", self.choices.join(", "))));
                }
                Ok(json!(text))
            }
        }
    }
}

impl MediaModel {
    /// Bytes to download, if nothing of it is here.
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|p| p.size).sum()
    }
    pub fn is_here(&self, folder: &Path) -> bool {
        self.parts.iter().all(|p| p.is_here(folder))
    }
    /// It is quick enough on this computer to be of use.
    pub fn suits(&self, machine: &Machine) -> bool {
        machine.card_memory() >= self.card
    }
    /// The values of a job. What nobody has set gets its usual value, and nothing goes along that the model does not know.
    pub fn values(&self, given: &Map<String, Value>) -> Result<Map<String, Value>> {
        if let Some(name) = given.keys().find(|k| !self.dials.iter().any(|d| d.id == **k)) {
            return Err(Failure::invalid(format!("{} has no value \"{name}\".", self.name)));
        }
        let mut out = Map::new();
        for dial in &self.dials {
            let value = dial.check(given.get(&dial.id))?;
            if !value.is_null() && value != "" {
                out.insert(dial.id.clone(), value);
            }
        }
        Ok(out)
    }
}

impl Workshop {
    pub fn own() -> std::result::Result<Self, String> {
        let mut out: Self = toml::from_str(OWN).map_err(|e| format!("config/media.toml: {e}"))?;
        for n in 0..out.models.len() {
            let same_as = out.models[n].same_as.clone();
            if same_as.is_empty() {
                continue;
            }
            let other = out.models.iter().find(|m| m.id == same_as).cloned();
            let other = other.ok_or_else(|| format!("config/media.toml: there is no \"{same_as}\""))?;
            let m = &mut out.models[n];
            let more = other.parts.into_iter().filter(|p| !m.parts.iter().any(|own| own.option == p.option));
            let more: Vec<Part> = more.collect();
            m.parts.extend(more);
            (m.dials, m.shapes, m.fixed, m.begins) = (other.dials, other.shapes, other.fixed, other.begins);
        }
        Ok(out)
    }
    pub fn model(&self, id: &str) -> Option<&MediaModel> {
        self.models.iter().find(|m| m.id == id)
    }
    /// The one that the app suggests on this computer: the best that suits it, or else the smallest.
    pub fn suggested(&self, makes: Makes, machine: &Machine) -> Option<&MediaModel> {
        let mut all = self.models.iter().filter(|m| m.makes == makes);
        all.clone().find(|m| m.suits(machine)).or_else(|| all.by_ref().min_by_key(|m| m.card))
    }
    /// Files of models that answer nobody. They are not shown among those that do.
    pub fn is_only_ours(&self, place: &str) -> bool {
        self.models.iter().flat_map(|m| &m.parts).any(|p| !p.answers && p.place() == place)
    }
}

/// What is to be made.
pub struct Order<'a> {
    pub model: &'a MediaModel,
    /// The part of the program that does the work: "cuda", "vulkan", "metal" or "cpu".
    pub backend: &'a str,
    /// Which of the cards, if it has to be told.
    pub device: u32,
    /// The folder with the files of all models.
    pub models: &'a Path,
    /// An empty folder of its own. The program writes nowhere else.
    pub work: &'a Path,
    pub words: &'a str,
    /// Checked by [`MediaModel::values`].
    pub values: &'a Map<String, Value>,
    pub seed: u32,
    /// The picture that a clip begins with.
    pub first: Option<&'a Path>,
}

/// So many pictures for a clip of this length.
fn frames(seconds: f64, fps: f64) -> u64 {
    ((seconds * fps / AT_ONCE).round() * AT_ONCE) as u64 + 1
}

impl Order<'_> {
    pub fn result(&self) -> PathBuf {
        self.work.join(format!("result.{}", self.model.makes.ending()))
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.values.get(name)?.as_f64()
    }

    /// What the user has written goes through files: other programs can read the arguments of a program.
    fn command(&self) -> Result<Vec<OsString>> {
        let write = |name: &str, text: &str| {
            let path = self.work.join(name);
            std::fs::write(&path, text)
                .map(|()| path)
                .map_err(|e| Failure::failed(tools::path::explain(&e, self.work, name)))
        };
        let mut out: Vec<OsString> = Vec::new();
        let mut add = |parts: &[&std::ffi::OsStr]| out.extend(parts.iter().map(OsString::from));
        if self.model.makes.is_heard() {
            add(&[
                "--task".as_ref(),
                "gen".as_ref(),
                "--family".as_ref(),
                self.model.family.as_ref(),
                "--log".as_ref(),
            ]);
            add(&["--backend".as_ref(), self.backend.as_ref()]);
            add(&["--device".as_ref(), self.device.to_string().as_ref()]);
        } else {
            let mode = if self.model.makes == Makes::Video { "vid_gen" } else { "img_gen" };
            add(&["-M".as_ref(), mode.as_ref()]);
        }
        for part in &self.model.parts {
            add(&[part.option.as_ref(), below(self.models, &part.place()).as_ref()]);
        }
        for word in &self.model.fixed {
            add(&[word.as_ref()]);
        }
        if self.model.makes.is_heard() {
            let mut request = json!({ "id": "result", "text": self.words, "seed": self.seed, "options": {} });
            for dial in &self.model.dials {
                let none = (!dial.none.is_empty()).then(|| json!(dial.none));
                let Some(value) = self.values.get(&dial.id).cloned().or(none) else { continue };
                match dial.goes.strip_prefix("options.") {
                    Some(name) => request["options"][name] = value,
                    None => request[dial.goes.as_str()] = value,
                }
            }
            let file = write("request.json", &json!({ "requests": [request] }).to_string())?;
            add(&["--request-sequence".as_ref(), file.as_ref(), "--out-dir".as_ref(), self.work.as_ref()]);
            return Ok(out);
        }
        for dial in &self.model.dials {
            let Some(value) = self.values.get(&dial.id) else { continue };
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_string);
            match dial.goes.as_str() {
                "frames" => {
                    let count = frames(value.as_f64().unwrap_or(1.0), self.number("fps").unwrap_or(24.0));
                    add(&["--video-frames".as_ref(), count.to_string().as_ref()]);
                }
                "adds" => dial.adds.get(&text).into_iter().flatten().for_each(|word| add(&[word.as_ref()])),
                option => add(&[option.as_ref(), text.as_ref()]),
            }
        }
        let file = write("words.txt", self.words)?;
        add(&["--prompt-file".as_ref(), file.as_ref(), "-s".as_ref(), self.seed.to_string().as_ref()]);
        if let Some(first) = self.first {
            add(&["-i".as_ref(), first.as_ref()]);
        }
        add(&["--preview".as_ref(), "proj".as_ref(), "--preview-path".as_ref(), self.work.join(PREVIEW).as_ref()]);
        // Without this the words would stand in the picture itself, and go wherever it goes.
        add(&["--disable-image-metadata".as_ref(), "-o".as_ref(), self.result().as_ref()]);
        Ok(out)
    }
}

/// How far a job is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Stand {
    /// What is done right now: "loading", "making" or "finishing".
    pub what: &'static str,
    /// Of that part, from 0 to 1.
    pub share: f64,
}

pub type Hears<'a> = &'a (dyn Fn(Stand) + Send + Sync);

/// Reads whatever a program says, also a line that it writes over again and again.
fn follow(
    from: Option<impl AsyncRead + Unpin + Send + 'static>,
    says: tokio::sync::mpsc::UnboundedSender<String>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let Some(mut from) = from else { return };
        let (mut buffer, mut line, mut sign) = (vec![0u8; 8 * 1024], Vec::new(), false);
        while let Ok(n @ 1..) = from.read(&mut buffer).await {
            for byte in &buffer[..n] {
                match byte {
                    // A sign for the terminal, such as a colour, ends with a letter.
                    _ if sign => sign = !byte.is_ascii_alphabetic(),
                    // A line that is drawn over again ends with one. The next line may only come after minutes.
                    b'\n' | b'\r' | 0x1b => {
                        sign = *byte == 0x1b;
                        if !line.is_empty() {
                            let _ = says.send(String::from_utf8_lossy(&line).trim_end().to_string());
                            line.clear();
                        }
                    }
                    byte if line.len() < 2_000 => line.push(*byte),
                    _ => {}
                }
            }
        }
        if !line.is_empty() {
            let _ = says.send(String::from_utf8_lossy(&line).trim_end().to_string());
        }
    })
}

/// What the lines of both programs say about how far they are.
#[derive(Default)]
struct Log {
    lines: VecDeque<String>,
    stand: Stand,
}

/// "|=====>    | 3/8 - 8.70s/it - ETA 00:53" is what stable-diffusion.cpp draws while it works, and
/// "|###       | 101/386 - 403.07MB/s" while it reads a file.
static BAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*\|[=># ]*\|\s*(\d+)/(\d+) -\s+[\d.]+(s/it|it/s|[KMG]?B/s)").expect("a fixed pattern")
});

/// "[TIMING ts=20261226-230223] moss_soundeffect.dit.sample_ms 200125.04" is how audio.cpp names the parts that are done. How far
/// it is within one of them it does not say.
static PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[TIMING [^\]]*\] \w+\.([\w.]+) ").expect("a fixed pattern"));

impl Log {
    /// True if it says something new about how far the job is.
    fn line(&mut self, line: &str) -> bool {
        let share = |found: &regex::Captures| {
            let of = |n: usize| found[n].parse::<f64>().unwrap_or(0.0);
            (of(1) / of(2).max(1.0)).clamp(0.0, 1.0)
        };
        let before = self.stand;
        if let Some(found) = BAR.captures(line) {
            // Files are read again and again in between, also when the work has long begun.
            if found[3].ends_with("B/s") {
                return false;
            }
            if self.stand.what == "loading" {
                self.stand.what = "making";
            }
            self.stand.share = share(&found);
            return self.stand != before;
        }
        let part = PART.captures(line).map(|found| found[1].to_string()).unwrap_or_default();
        if line.contains("sample completed in") || ["dit.sample_ms", "diffusion.sampling_loop_ms"].contains(&&*part) {
            self.stand = Stand { what: "finishing", share: 0.0 };
        } else if self.stand.what == "loading" && !part.is_empty() && !part.contains("weights") {
            self.stand.what = "making";
        }
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_string());
        self.stand != before
    }
    fn end(&self) -> String {
        self.lines.iter().cloned().collect::<Vec<_>>().join("\n")
    }
}

/// Runs the program with one job. The file that comes out lies in the folder of the job.
pub async fn make(
    program: &Program,
    title: &str,
    order: &Order<'_>,
    cancel: &CancellationToken,
    hears: Hears<'_>,
) -> Result<PathBuf> {
    work(program, title, order.command()?, order.work, order.result(), cancel, hears).await
}

/// A word as the program has heard it, in thousandths of a second from the beginning of the sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub from: i64,
    pub to: i64,
    pub text: String,
}

/// A sound whose words are to be written down.
pub struct Listen<'a> {
    pub model: &'a MediaModel,
    pub backend: &'a str,
    pub device: u32,
    pub models: &'a Path,
    /// An empty folder of its own.
    pub work: &'a Path,
    /// A WAV file with one channel and [`HEARS`] numbers a second.
    pub sound: &'a Path,
    /// A code from the list of the model. It does not find the language out by itself.
    pub language: &'a str,
}

/// What the models that listen take.
pub const HEARS: u32 = 16_000;

impl Listen<'_> {
    fn command(&self) -> (Vec<OsString>, PathBuf) {
        let out = self.work.join("words.json");
        let mut args: Vec<OsString> = Vec::new();
        let mut add = |name: &str, value: &std::ffi::OsStr| args.extend([OsString::from(name), value.into()]);
        add("--task", "asr".as_ref());
        add("--family", self.model.family.as_ref());
        add("--backend", self.backend.as_ref());
        add("--device", self.device.to_string().as_ref());
        for part in &self.model.parts {
            add(&part.option, below(self.models, &part.place()).as_ref());
        }
        add("--request-option", format!("language={}", self.language).as_ref());
        add("--audio", self.sound.as_ref());
        add("--words-out", out.as_ref());
        args.push("--log".into());
        (args, out)
    }
}

/// Has a model write down what is said, with the time of every word.
pub async fn listen(
    program: &Program,
    title: &str,
    what: &Listen<'_>,
    cancel: &CancellationToken,
) -> Result<Vec<Heard>> {
    #[derive(Deserialize)]
    struct One {
        start_sample: i64,
        end_sample: i64,
        word: String,
    }
    let (args, out) = what.command();
    let out = work(program, title, args, what.work, out, cancel, &|_| {}).await?;
    let odd = || Failure::failed(format!("{title} wrote down the words in a way that this app does not know."));
    let text = std::fs::read(out).map_err(|_| odd())?;
    // A letter can be cut in two between two words of a language with many signs.
    let all: Vec<One> = serde_json::from_str(&String::from_utf8_lossy(&text)).map_err(|_| odd())?;
    let at = |sample: i64| sample.max(0) * 1_000 / i64::from(HEARS);
    Ok(all.into_iter().map(|w| Heard { from: at(w.start_sample), to: at(w.end_sample), text: w.word }).collect())
}

/// Starts the program and waits until its file is there.
async fn work(
    program: &Program,
    title: &str,
    args: Vec<OsString>,
    work: &Path,
    result: PathBuf,
    cancel: &CancellationToken,
    hears: Hears<'_>,
) -> Result<PathBuf> {
    let folder = program.exe.parent().map(PathBuf::from).unwrap_or_default();
    let mut launch = Launch::new(program.exe.clone(), &[], &folder);
    launch.args = program.before.iter().cloned().chain(args).collect();
    launch.set = program.set.clone();
    // What it unpacks for itself goes away with the job.
    let work = work.to_string_lossy();
    launch.set.extend(["TMP", "TEMP", "TMPDIR"].map(|name| (name.to_string(), work.to_string())));
    let Started { mut child, job } = process::start(&launch)?;
    let (says, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let readers = [follow(child.stdout.take(), says.clone()), follow(child.stderr.take(), says)];
    let mut log = Log { stand: Stand { what: "loading", share: 0.0 }, ..Default::default() };
    hears(log.stand);
    let end = loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                job.kill();
                let _ = child.wait().await;
                return Err(crate::fetch::stopped());
            }
            Some(line) = heard.recv() => {
                if log.line(&line) {
                    hears(log.stand);
                }
            }
            status = child.wait() => break status.map_err(|e| Failure::failed(e.to_string()))?,
        }
    };
    job.kill();
    // Its last words say why it ended.
    for reader in readers {
        let _ = tokio::time::timeout(Duration::from_millis(500), reader).await;
    }
    while let Ok(line) = heard.try_recv() {
        log.line(&line);
    }
    let there = std::fs::metadata(&result).is_ok_and(|m| m.is_file() && m.len() > 0);
    if end.success() && there {
        return Ok(result);
    }
    tracing::warn!("{title} made nothing (code {:?}). Its last words:\n{}", end.code(), log.end());
    Err(Failure::failed(explain(title, &log.end(), end.code())))
}

/// Makes a sentence with a way out of what the program wrote last.
fn explain(title: &str, log: &str, code: Option<i32>) -> String {
    if let Some(why) = cannot_run(title, code) {
        return why;
    }
    let low = log.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&[
        "out of memory",
        "failed to allocate",
        "unable to allocate",
        "outofdevicememory",
        "not enough memory",
        "insufficient memory",
    ]) {
        return "There was not enough memory for this. Choose a smaller size or a shorter time, or close other programs, above all games and videos.".into();
    }
    if has(&["not within the file bounds", "corrupted", "invalid magic", "failed to read magic", "file is truncated"]) {
        return "A file of the model is damaged or not complete. Delete the model and load it again.".into();
    }
    let bad = |l: &&str| {
        let l = l.to_ascii_lowercase();
        l.contains("error") || l.contains("failed") || l.contains("exception")
    };
    match log.lines().rev().find(bad).or_else(|| log.lines().rev().find(|l| !l.trim().is_empty())) {
        Some(line) => format!("{title} ended without a result. Its last words: {}", short(line)),
        None => format!("{title} ended without a word (code {}).", code.map_or("none".into(), |c| c.to_string())),
    }
}

/// The graphics cards that the program finds, as people call them, and the number of the best one.
pub async fn devices(program: &Program, title: &str) -> Result<(Vec<String>, u32)> {
    Ok(cards_in(&answer(program, title, "--list-devices").await?))
}

/// Whether FFmpeg runs on this computer.
pub async fn runs(program: &Program, title: &str) -> Result<()> {
    answer(program, title, "-version").await.map(drop)
}

async fn answer(program: &Program, title: &str, question: &str) -> Result<String> {
    let folder = program.exe.parent().map(PathBuf::from).unwrap_or_default();
    let mut launch = Launch::new(program.exe.clone(), &[], &folder);
    launch.args = program.before.iter().cloned().chain([question.into()]).collect();
    launch.set = program.set.clone();
    launch.apart = true;
    // The first time a virus scanner looks at some hundred megabytes, and a Mac gets its graphics part ready.
    launch.timeout = Duration::from_secs(180);
    let end = process::execute(&launch, &CancellationToken::new()).await?;
    if end.code != Some(0) {
        return Err(Failure::failed(explain(title, &format!("{}\n{}", end.output, end.errors), end.code)));
    }
    Ok(end.output)
}

/// `CUDA:0 "NVIDIA GeForce RTX 3080 Ti" [GPU]` is how audio.cpp lists them, and "CUDA0", a tab and the name how the other
/// one does. The processor and libraries for it stand there as well, and do not count.
static DEVICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^(?:(?:CUDA|Vulkan|MTL|ROCm)(?::(\d+) "([^"]*)" \[(\w+)\]|(\d+)\t(.+)))\s*$"#)
        .expect("a fixed pattern")
});

fn cards_in(output: &str) -> (Vec<String>, u32) {
    let (mut names, mut best) = (Vec::new(), None);
    for found in DEVICE.captures_iter(output) {
        let text = |n: usize| found.get(n).map(|m| m.as_str().trim());
        let number = text(1).or(text(4)).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
        names.extend(text(2).or(text(5)).map(str::to_string));
        // One that is a part of the processor comes after every card.
        if best.is_none() && text(3).is_none_or(|kind| kind == "GPU") {
            best = Some(number);
        }
    }
    (names, best.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::huggingface::{is_path, is_repo};
    use crate::machine::{Card, GIB};
    use crate::pretend::studio::STUDIO;
    use crate::pretend::{self, studio};
    use std::collections::HashMap;

    fn of(card: u64) -> Machine {
        let cards = if card == 0 { vec![] } else { vec![Card { memory: card * GIB, ..Default::default() }] };
        Machine { cards, ..Default::default() }
    }

    #[test]
    fn the_list_is_sound() {
        let shop = Workshop::own().unwrap();
        for (builds, home) in [
            (&shop.pictures, "leejet/stable-diffusion.cpp"),
            (&shop.sounds, "0xShug0/audio.cpp"),
            (&shop.films, "jellyfin/jellyfin-ffmpeg"),
        ] {
            assert_eq!(builds.address, format!("https://github.com/{home}/releases/download/{}/", builds.version));
            assert!(builds.version.starts_with(&builds.starts) && !builds.starts.is_empty());
            for build in &builds.builds {
                let backend = backend_of(&build.id);
                assert!(["cuda", "vulkan", "cpu", "metal", "windows", "mac"].contains(&backend), "{}", build.id);
                for file in &build.files {
                    assert!(
                        file.sha256.len() == 64 && file.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                        "{}",
                        file.name
                    );
                    assert!(
                        file.size > 10_000_000 && [".zip", ".tar.gz", ".tar.xz"].iter().any(|e| file.name.ends_with(e))
                    );
                }
            }
            if builds.title == "FFmpeg" {
                assert_eq!(
                    builds.builds.iter().map(|b| b.system.as_str()).collect::<Vec<_>>(),
                    ["windows-x86_64", "macos-aarch64"]
                );
                continue;
            }
            let windows: Vec<&str> =
                builds.builds.iter().filter(|b| b.system == "windows-x86_64").map(|b| b.id.as_str()).collect();
            assert_eq!(windows.last(), Some(&"cpu"), "the last one runs everywhere");
            assert!(builds.builds.iter().any(|b| b.system == "macos-aarch64"));
        }
        let mac = |macos: u32| Machine { system: "macos-aarch64".into(), macos, ..Default::default() };
        let wants = |macos: u32| (shop.pictures.wants_macos(&mac(macos)), shop.sounds.wants_macos(&mac(macos)));
        assert_eq!([wants(15), wants(25), wants(26)], [(Some(26), None), (Some(26), None), (None, None)]);
        assert_eq!(shop.pictures.wants_macos(&of(0)), None, "nothing helps another system");
        let mut sums: HashMap<String, String> = HashMap::new();
        for m in &shop.models {
            assert!(["MIT", "Apache-2.0"].contains(&m.licence.as_str()), "{}: open, also for work", m.id);
            assert_eq!(m.makes.is_heard(), !m.family.is_empty(), "{}", m.id);
            assert!(m.memory > m.size() && m.card < m.memory, "{}: {} bytes", m.id, m.size());
            assert_eq!(shop.models.iter().filter(|o| o.id == m.id).count(), 1);
            for p in &m.parts {
                assert!(is_repo(&p.repo) && is_path(&p.path) && p.revision.len() == 40, "{}: {}", m.id, p.path);
                assert!(p.option.starts_with("--") && p.sha256.len() == 64, "{}: {}", m.id, p.path);
                let known = sums.entry(p.place()).or_insert_with(|| p.sha256.clone());
                assert_eq!(*known, p.sha256, "{}: the same file with another sum", p.path);
            }
            for d in &m.dials {
                assert_eq!(d.check(None).unwrap(), d.usual, "{}: {}", m.id, d.id);
                assert!(d.usual.is_null() || d.usual == "" || d.check(Some(&d.usual)).is_ok(), "{}: {}", m.id, d.id);
                assert_eq!(d.kind == Kind::Choice, !d.choices.is_empty(), "{}: {}", m.id, d.id);
                assert_eq!(d.goes == "adds", !d.adds.is_empty(), "{}: {}", m.id, d.id);
                assert!(d.adds.keys().all(|choice| d.choices.contains(choice)), "{}: {}", m.id, d.id);
            }
            assert_eq!(m.languages.contains(&"ms".to_string()), m.makes == Makes::Words, "{}", m.id);
            let seen = |id: &str| m.dials.iter().any(|d| d.id == id && d.first);
            assert_eq!(m.shapes.is_empty(), !seen("width") || !seen("height"), "{}", m.id);
            for (name, width, height) in &m.shapes {
                let given = json!({ "width": width, "height": height });
                let values = m.values(given.as_object().unwrap()).unwrap();
                assert!(values["width"] == *width && values["height"] == *height, "{}: {name} has another step", m.id);
            }
        }
        for makes in Makes::ALL {
            assert_eq!(shop.models.iter().any(|m| m.makes == makes), makes != Makes::Speech);
        }
    }

    #[test]
    fn a_smaller_card_gets_a_smaller_model() {
        let shop = Workshop::own().unwrap();
        let id = |card| shop.suggested(Makes::Picture, &of(card)).unwrap().id.clone();
        assert_eq!(
            [id(24), id(12), id(8), id(0)],
            ["z-image-turbo", "z-image-turbo", "z-image-turbo-small", "z-image-turbo-small"]
        );
        let small = shop.model("z-image-turbo-small").unwrap();
        assert_eq!(
            (small.parts.len(), small.dials.len(), small.shapes.len()),
            (3, 5, 4),
            "it takes over what is the same"
        );
        assert!(
            small.parts[0].path.contains("Q4_K") && small.parts.iter().skip(1).all(|p| !p.path.contains("z_image"))
        );
        assert!(shop.is_only_ours("leejet/Z-Image-Turbo-GGUF/z_image_turbo-Q4_K.gguf"));
        assert!(!shop.is_only_ours("unsloth/Qwen3-4B-GGUF/Qwen3-4B-Q4_K_M.gguf"), "this one also answers");
    }

    #[test]
    fn values_are_checked() {
        let shop = Workshop::own().unwrap();
        let check = |id: &str, given: Value| shop.model(id).unwrap().values(given.as_object().unwrap());
        let why = |id: &str, given: Value| check(id, given).unwrap_err().message;
        let all = check("z-image-turbo", json!({ "width": 1000, "guidance": "1.5", "height": null })).unwrap();
        assert_eq!(
            json!(all),
            json!({ "width": 1008, "height": 1024, "steps": 8, "guidance": 1.5, "sampler": "euler" })
        );
        assert_eq!(why("z-image-turbo", json!({ "width": 9000 })), "Width may be from 256 to 2048.");
        assert_eq!(
            why("z-image-turbo", json!({ "sampler": "--type" })),
            "Sampler can be euler, euler_a, heun, dpm2, dpm++2m, dpm++2mv2, lcm."
        );
        assert!(why("z-image-turbo", json!({ "steps": "many" })).contains("write a number"));
        assert!(why("z-image-turbo", json!({ "output": "C:/x" })).contains("no value"));
        let song =
            check("ace-step", json!({ "lyrics": "[Verse]\nHello", "key": "A\nminor", "bpm": "", "beats": 4 })).unwrap();
        assert_eq!(
            json!(song),
            json!({ "lyrics": "[Verse]\nHello", "seconds": 60, "language": "en", "key": "A minor", "beats": "4", "steps": 8 })
        );
    }

    fn command(id: &str, given: Value, first: Option<&Path>) -> (Vec<String>, PathBuf) {
        let shop = Workshop::own().unwrap();
        let (model, work) = (shop.model(id).unwrap(), crate::sample::folder());
        let values = model.values(given.as_object().unwrap()).unwrap();
        let order = Order {
            model,
            backend: "cuda",
            device: 1,
            models: Path::new("models"),
            work: &work,
            words: "A \"red\" fox\n--steps 1",
            values: &values,
            seed: 7,
            first,
        };
        let words = order.command().unwrap().iter().map(|w| w.to_string_lossy().replace('\\', "/")).collect();
        (words, work)
    }

    fn after<'a>(words: &'a [String], name: &str) -> &'a str {
        let at = words.iter().position(|w| w == name).unwrap_or_else(|| panic!("no {name} in {words:?}"));
        &words[at + 1]
    }

    #[test]
    fn what_a_program_is_told() {
        let (words, work) =
            command("fastwan", json!({ "seconds": 3, "width": 480, "height": 832 }), Some(Path::new("first.png")));
        for (name, value) in [
            ("-M", "vid_gen"),
            ("--video-frames", "73"),
            ("--fps", "24"),
            ("-W", "480"),
            ("-H", "832"),
            ("-s", "7"),
            ("-i", "first.png"),
            ("--steps", "3"),
        ] {
            assert_eq!(after(&words, name), value, "{name}");
        }
        assert!(after(&words, "--t5xxl").starts_with("models/city96/umt5-xxl-encoder-gguf/"));
        assert!(
            after(&words, "-o").ends_with("result.webm") && words.contains(&"--disable-image-metadata".to_string())
        );
        assert!(!words.iter().any(|w| w.contains("fox")), "other programs could read it there");
        assert_eq!(std::fs::read_to_string(work.join("words.txt")).unwrap(), "A \"red\" fox\n--steps 1");
        std::fs::remove_dir_all(work).unwrap();

        // Both parts that paint are named. The small one does it, unless the user wants the other one.
        let slowly = "--taesd-preview-only".to_string();
        let (fine, work) = command("fastwan", json!({ "finish": "Fine" }), None);
        std::fs::remove_dir_all(work).unwrap();
        for all in [&words, &fine] {
            assert!(
                after(all, "--vae").ends_with("wan2.2_vae.safetensors") && after(all, "--taesd").contains("taew2_2")
            );
            assert!(!all.iter().any(|w| w == "adds" || w == "Quick" || w == "Fine"), "{all:?}");
        }
        assert_eq!([&words, &fine].map(|all| all.contains(&slowly)), [false, true]);

        let (words, work) = command("ace-step", json!({ "seconds": 30, "bpm": 90 }), None);
        assert_eq!(
            [after(&words, "--family"), after(&words, "--backend"), after(&words, "--device")],
            ["ace_step", "cuda", "1"]
        );
        let request: Value = serde_json::from_slice(&std::fs::read(work.join("request.json")).unwrap()).unwrap();
        let expected = json!({ "requests": [{
            "id": "result", "text": "A \"red\" fox\n--steps 1", "seed": 7, "options": { "duration_sec": 30, "bpm": 90 },
            "lyrics": "[Instrumental]", "language": "en", "num_inference_steps": 8 }] });
        assert_eq!(request, expected);
        std::fs::remove_dir_all(work).unwrap();
        assert_eq!(
            [frames(5.0, 16.0), frames(0.5, 24.0), frames(5.0, 24.0)],
            [81, 13, 121],
            "one more than a multiple of four"
        );
    }

    /// Runs one job with the program that this test program plays.
    async fn job(id: &str, words: &str, cancel: &CancellationToken) -> (Result<Vec<u8>>, Vec<Stand>) {
        let program = pretend::program("pretend::tests::play", STUDIO);
        let shop = studio::workshop("any");
        let (model, work) = (shop.model(id).unwrap(), crate::sample::folder());
        let values = model.values(&Map::new()).unwrap();
        let order = Order {
            model,
            backend: "vulkan",
            device: 0,
            models: Path::new("models"),
            work: &work,
            words,
            values: &values,
            seed: 7,
            first: None,
        };
        let heard = std::sync::Mutex::new(Vec::new());
        let out = make(&program, "The program", &order, cancel, &|stand| heard.lock().unwrap().push(stand)).await;
        let out = out.map(|path| std::fs::read(path).unwrap());
        assert!(work.join("unpacked.txt").exists(), "what it puts aside lies in the folder of the job");
        std::fs::remove_dir_all(work).unwrap();
        (out, heard.into_inner().unwrap())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_tells_how_far_it_is_and_leaves_a_file() {
        let never = CancellationToken::new();
        let (out, heard) = job("z-image-turbo", "A red fox", &never).await;
        let text = String::from_utf8(out.unwrap()).unwrap();
        assert!(
            text.starts_with("mode img_gen\nwidth 1024\nheight 1024\nseed 7\n") && text.ends_with("A red fox"),
            "{text}"
        );
        let stand = |what, share| Stand { what, share };
        let expected = [
            stand("loading", 0.0),
            stand("making", 0.25),
            stand("making", 0.5),
            stand("making", 0.75),
            stand("making", 1.0),
            stand("finishing", 0.0),
        ];
        assert_eq!(heard, expected);
        let (out, _) = job("moss-soundeffect", "Rain", &never).await;
        let sound = String::from_utf8_lossy(&out.unwrap()).into_owned();
        assert!(
            sound.starts_with("RIFF") && sound.contains("\"duration_sec\":8.0") && sound.contains("\"text\":\"Rain\""),
            "{sound}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_that_fails_says_why_and_one_can_be_stopped() {
        let never = CancellationToken::new();
        let why = async |words: &str| job("z-image-turbo", words, &never).await.0.unwrap_err();
        assert!(why(studio::TOO_LARGE).await.message.contains("not enough memory for this"));
        let e = why(studio::NOTHING).await;
        assert!(
            e.message.starts_with("The program ended without a result. Its last words: [I] sample completed"),
            "{e:?}"
        );
        let stop = CancellationToken::new();
        let begun = std::time::Instant::now();
        let (out, ()) = tokio::join!(job("z-image-turbo", pretend::SLOWLY, &stop), async {
            tokio::time::sleep(Duration::from_millis(700)).await;
            stop.cancel();
        });
        assert_eq!(out.0.unwrap_err().kind, tools::FailureKind::Cancelled);
        assert!(begun.elapsed() < Duration::from_secs(20), "the program was ended, and did not end by itself");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_program_says_which_cards_it_finds() {
        let ask = async |role| devices(&pretend::program("pretend::tests::play", role), "The program").await;
        assert_eq!(ask(STUDIO).await.unwrap(), (vec!["Pretend RTX".into()], 0));
        assert_eq!(ask(studio::NO_CARD).await.unwrap(), (vec![], 0));
        if cfg!(windows) {
            let e = ask("no-runtime").await.unwrap_err();
            assert!(e.message.contains(crate::server::RUNTIME), "{e:?}");
        }
    }

    #[test]
    fn how_far_it_is() {
        let mut log = Log { stand: Stand { what: "loading", share: 0.0 }, ..Default::default() };
        let mut hear = |line: &str| (log.line(line), log.stand.what, log.stand.share);
        // As version master-1307 has written it on a Mac on 2026-12-26.
        assert_eq!(hear("  |##############      | 101/386 - 403.07MB/s\u{1b}[K"), (false, "loading", 0.0));
        assert_eq!(hear("[I] sampling started: method=euler, steps=8 --- sampling.cpp:59"), (false, "loading", 0.0));
        assert_eq!(hear("  |=====>              | 2/8 -   8.73s/it - ETA 01:09\u{1b}[K"), (true, "making", 0.25));
        assert_eq!(hear("  |######              | 115/315 - 1.21GB/s\u{1b}[K"), (false, "making", 0.25));
        assert_eq!(hear("  |====================| 8/8 -   2.10it/s\u{1b}[K"), (true, "making", 1.0));
        assert_eq!(hear("[I] sample completed in 75.56 s --- executor.cpp:22"), (true, "finishing", 0.0));
        assert_eq!(hear("  |=====>              | 1/4 -   1.10s/it - ETA 00:03"), (true, "finishing", 0.25));
        assert!(log.end().contains("sample completed") && !log.end().contains("|===="));

        // And version 0.9.9 of the program for sounds. It names what is done, and no steps.
        let mut log = Log { stand: Stand { what: "loading", share: 0.0 }, ..Default::default() };
        let mut hear = |line: &str| {
            let line = format!("[TIMING ts=20261226-225901] {line}");
            log.line(&line).then_some(log.stand.what)
        };
        assert_eq!(hear("moss_soundeffect.dit.weights.buffer_mb 1490.83642578125"), None);
        assert_eq!(hear("moss_soundeffect.vae.build_ms 1257.884458"), Some("making"));
        assert_eq!(hear("moss_soundeffect.dit.buffer_mb 192.85064697265625"), None);
        assert_eq!(hear("moss_soundeffect.dit.sample_ms 200125.047167"), Some("finishing"));
        assert_eq!(hear("moss_soundeffect.vae.decode_ms 1390.62275"), None);
    }

    #[test]
    fn cards_are_found_in_both_lists() {
        let sounds = "available_devices=4\nCUDA:0 \"NVIDIA GeForce RTX 3080 Ti\" [GPU]\nBLAS:0 \"Accelerate\" [ACCEL]\nCPU:0 \"AMD Ryzen 7\" [CPU]\nselect with: --backend <cuda|cpu>\n";
        assert_eq!(cards_in(sounds), (vec!["NVIDIA GeForce RTX 3080 Ti".into()], 0));
        let laptop =
            "Vulkan:0 \"Intel(R) Iris(R) Xe\" [IGPU]\r\nVulkan:1 \"Radeon RX 7600M\" [GPU]\r\nCPU:0 \"x\" [CPU]\r\n";
        assert_eq!(cards_in(laptop), (vec!["Intel(R) Iris(R) Xe".into(), "Radeon RX 7600M".into()], 1));
        assert_eq!(cards_in("MTL0\tApple M1\nBLAS\tAccelerate\nCPU\tApple M1\n"), (vec!["Apple M1".into()], 0));
        assert_eq!(cards_in("CPU\tAMD Ryzen 7\n"), (vec![], 0));
    }
}
