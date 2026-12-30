//! Strata, a third way to run models: it keeps the experts of a large model in RAM and works them out there, so that a small card
//! is enough. It does not take any file: its makers prepare a few models for it, and its own setup brings them.
//!
//! The app installs only its control, a Python with their server and their setup, and checks that against a fixed sum. What the
//! setup brings after that, the setup checks: the engine against a list that its makers have signed, and every file of a model
//! against a size and a sum that stand in it. Everything of a model lies in one folder of its own, so that deleting it leaves
//! nothing behind and takes nothing else along.

use crate::fetch::{Word, enough_room, stopped};
use crate::fit::Fit;
use crate::gguf::{Facts, Part};
use crate::library::{Model, below, plain};
use crate::machine::{GIB, Machine, Maker};
use crate::program::{Builds, Installed, Runs};
use crate::server::{Program, short};
use crate::size_words;
use crate::tuning::{Start, Tuning};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;
use tools::process::{self, Launch, Started};
use tools::{Failure, Result};

const OWN: &str = include_str!("../../../config/strata.toml");

/// Below the folder for models. No page on Hugging Face has such a short name, so it also says for whom a download is.
pub const FOLDER: &str = "strata";
/// What the app writes down beside a model. A folder with it belongs to Strata, and nobody else looks for models there.
pub const NOTE: &str = "savonius.json";
/// Where the settings lie that the setup makes for a model.
const SETTINGS: &str = "settings";
/// In the folder of a model: the files that came for it.
const FILES: &str = "models";
/// Behind the name of a file: the setup has found it whole, and does not look again.
const DONE: &str = ".done";
/// A line of the setup is never longer.
const LONGEST_LINE: usize = 64 << 10;
/// How long it may take to write its last answers when it has to end, in seconds.
const LAST_WORDS: &str = "5";
/// It says this when a part of it is gone or was changed. The next start then looks at everything once more.
pub const BROKEN: &str = "A part of Strata is missing or damaged.";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strata {
    /// Where the signed list of engines is that belongs to this version.
    pub feed: String,
    pub program: Builds,
    #[serde(rename = "model")]
    pub models: Vec<Offer>,
}

/// A model that can be had for it. Sizes in GB.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub label: String,
    pub about: String,
    /// Both as the setup calls them.
    pub family: String,
    pub model: String,
    pub download: f64,
    pub weights: f64,
    pub experts: f64,
    /// In GiB. With less it reads a part of its experts from the drive, each time it needs them.
    #[serde(default)]
    pub ram: u64,
    pub per_token: u64,
    pub state: u64,
    pub context: u64,
    pub licence: String,
    pub page: String,
    /// There is one for Macs as well.
    pub mac: bool,
}

fn bytes(gb: f64) -> u64 {
    (gb * 1e9) as u64
}

impl Strata {
    pub fn own() -> std::result::Result<Self, String> {
        toml::from_str(OWN).map_err(|e| format!("config/strata.toml: {e}"))
    }

    pub fn offer(&self, id: &str) -> Option<&Offer> {
        self.models.iter().find(|m| m.id == id)
    }

    /// The model whose note this is, by its place below the folder for models.
    pub fn at(&self, place: &str) -> Option<&Offer> {
        self.models.iter().find(|m| m.place() == place)
    }

    /// Those that can be had for this computer.
    pub fn for_this(&self, machine: &Machine) -> impl Iterator<Item = &Offer> {
        let mac = machine.system.starts_with("macos");
        self.models.iter().filter(move |m| m.mac || !mac)
    }

    /// The models of it that are there and complete.
    pub fn list(&self, folder: &Path) -> Vec<Model> {
        let there = self.models.iter().filter(|m| Note::of(folder, m).is_some_and(|n| n.settings(folder, m).is_some()));
        there.map(|m| m.model(size_of(&m.home(folder)))).collect()
    }
}

impl Offer {
    /// As people read it: "Qwen4-35B-A3B Strata Compact".
    pub fn title(&self) -> String {
        format!("{} Strata {}", self.name, self.label)
    }
    /// Its note, below the folder for models. This is the file by which everybody else knows it.
    pub fn place(&self) -> String {
        format!("{FOLDER}/{}/{NOTE}", self.id)
    }
    fn home(&self, folder: &Path) -> PathBuf {
        folder.join(FOLDER).join(&self.id)
    }
    /// What its size means on this computer. Strata itself also begins to read from the drive 4 GB below what it asks for.
    pub fn fit(&self, by_size: Fit, machine: &Machine) -> Fit {
        match by_size {
            Fit::Card | Fit::Shared if machine.memory.total + 4 * GIB < self.ram * GIB => Fit::Slow,
            other => other,
        }
    }
    /// Bytes to download.
    pub fn size(&self) -> u64 {
        bytes(self.download)
    }
    pub fn facts(&self) -> Facts {
        Facts {
            part: Part::Model,
            name: self.name.clone(),
            architecture: self.family.clone(),
            licence: self.licence.clone(),
            context: self.context,
            weights: bytes(self.weights),
            experts: bytes(self.experts),
            per_token: self.per_token,
            carried: self.state,
            // All of them were made for it, and once one runs it says so itself.
            tools: true,
            thinks: true,
            sees: true,
            ..Default::default()
        }
    }
    fn model(&self, size: u64) -> Model {
        let label = format!("Strata {}", self.label);
        Model {
            id: format!("{}:{}", plain(&self.name), plain(&label)),
            name: self.name.clone(),
            label,
            files: vec![self.place()],
            size,
            facts: self.facts(),
            runs: Runs::Strata,
            ..Default::default()
        }
    }
}

fn size_of(folder: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    let one = |e: std::fs::DirEntry| match e.file_type() {
        Ok(kind) if kind.is_dir() => size_of(&e.path()),
        Ok(kind) if kind.is_file() => e.metadata().map_or(0, |m| m.len()),
        _ => 0,
    };
    entries.flatten().map(one).sum()
}

/// The files that came for a model, and how long each of them is.
fn brought(home: &Path) -> BTreeMap<String, u64> {
    fn walk(folder: &Path, before: &str, out: &mut BTreeMap<String, u64>) {
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = format!("{before}{}", e.file_name().to_string_lossy());
            match e.metadata() {
                Ok(m) if m.is_dir() => walk(&e.path(), &format!("{name}/"), out),
                Ok(m) if m.is_file() && !name.ends_with(DONE) => {
                    out.insert(name, m.len());
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&home.join(FILES), "", &mut out);
    out
}

/// Deletes everything of a model, also what has come of it so far.
pub fn remove(folder: &Path, offer: &Offer) -> Result<()> {
    let home = offer.home(folder);
    match std::fs::remove_dir_all(&home) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(Failure::failed(format!("{} could not be deleted: {e}.", home.display())));
        }
        _ => {}
    }
    // Only if it is empty.
    let _ = std::fs::remove_dir(folder.join(FOLDER));
    Ok(())
}

// What was made ready -----------------------------------------------------------------------------

/// For what the setup has made a model ready. When something of it is no longer true, it has to go over it once more. That
/// takes a moment, and it downloads only what is missing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Note {
    /// None: it has never come to an end.
    settings: Option<String>,
    context: u32,
    version: String,
    /// Where the model was, and which installation of Strata it was made ready for. Both are named in the settings.
    home: String,
    state: String,
    /// The files that came with it. The setup looks only once whether they are whole.
    files: BTreeMap<String, u64>,
}

impl Note {
    fn of(folder: &Path, offer: &Offer) -> Option<Self> {
        let text = std::fs::read_to_string(below(folder, &offer.place())).ok()?;
        Some(serde_json::from_str(&text).unwrap_or_default())
    }
    fn write(&self, folder: &Path, offer: &Offer) -> Result<()> {
        let file = below(folder, &offer.place());
        let text = serde_json::to_string_pretty(self).map_err(|e| Failure::failed(e.to_string()))?;
        std::fs::write(&file, text).map_err(|e| Failure::failed(format!("{} cannot be written: {e}.", file.display())))
    }
    /// Those that are gone, or have another length than before: a drive that failed, or somebody who tidied up.
    fn damaged(&self, home: &Path) -> Vec<PathBuf> {
        let now = brought(home);
        let other = self.files.iter().filter(|(name, size)| now.get(*name) != Some(size));
        other.map(|(name, _)| below(&home.join(FILES), name)).collect()
    }
    fn settings(&self, folder: &Path, offer: &Offer) -> Option<PathBuf> {
        let file = offer.home(folder).join(SETTINGS).join(self.settings.as_ref()?);
        file.is_file().then_some(file)
    }
}

/// What the setup is told about this start.
pub struct Wish<'a> {
    pub offer: &'a Offer,
    /// The folder for models.
    pub folder: &'a Path,
    pub context: u32,
    pub version: &'a str,
    /// Where Strata keeps its engines, see [`program`].
    pub state: &'a Path,
    pub machine: &'a Machine,
}

impl Wish<'_> {
    fn note(&self, settings: Option<String>) -> Note {
        Note {
            settings,
            context: self.context,
            version: self.version.into(),
            home: self.offer.home(self.folder).to_string_lossy().into_owned(),
            state: mark(self.state),
            files: BTreeMap::new(),
        }
    }

    /// Whether the model can be started as it is.
    pub fn is_ready(&self) -> bool {
        let Some(n) = Note::of(self.folder, self.offer) else { return false };
        n.settings(self.folder, self.offer).is_some()
            && n == (Note { files: n.files.clone(), ..self.note(n.settings.clone()) })
            && n.damaged(&self.offer.home(self.folder)).is_empty()
    }
}

/// The next start goes over everything once more.
pub fn doubt(folder: &Path, offer: &Offer) {
    if let Some(note) = Note::of(folder, offer) {
        let _ = Note { version: String::new(), ..note }.write(folder, offer);
    }
}

/// Another one after each installation: with that, engines are gone that the settings of a model name.
fn mark(state: &Path) -> String {
    let file = state.join("mark");
    if let Ok(mark) = std::fs::read_to_string(&file)
        && !mark.is_empty()
    {
        return mark;
    }
    let mark = domain::ids::new_id("strata");
    let _ = std::fs::create_dir_all(state).and_then(|()| std::fs::write(&file, &mark));
    mark
}

// The program -------------------------------------------------------------------------------------

/// The Python that came with it, told to play its server. `state`: a folder of the app in which Strata keeps its engines and
/// whatever it writes down. Nothing of it goes into the folders of the user, and a Strata of their own is left alone.
pub fn program(there: &Installed, state: &Path, feed: &str) -> Result<Program> {
    let root = there.program.parent().ok_or_else(|| Failure::failed("Strata lies in no folder."))?;
    let python = root.join("python");
    let exe = if cfg!(windows) { python.join("python.exe") } else { python.join("bin").join("python3") };
    if !exe.is_file() {
        return Err(Failure::failed(format!(
            "{} is missing. A virus scanner may have taken it away. Remove Strata and install it again.",
            exe.display()
        )));
    }
    Ok(Program { exe, before: vec![there.program.clone().into()], set: around(state, feed), runs: Runs::Strata })
}

/// The same Python, told to play the setup.
pub fn setup_of(server: &Program) -> Program {
    let one = |word: &OsString| {
        let path = Path::new(word);
        if path.file_name().is_some_and(|n| n == "strata.py") {
            path.with_file_name("setup.py").into()
        } else {
            word.clone()
        }
    };
    Program { before: server.before.iter().map(one).collect(), ..server.clone() }
}

/// What it finds around itself: where to keep things, and what it leaves to the app.
pub fn around(state: &Path, feed: &str) -> Vec<(String, String)> {
    let at = |name: &str| state.join(name).to_string_lossy().into_owned();
    let folders = [
        ("STRATA_HOME", "home"),
        ("STRATA_COMPONENTS_DIR", "components"),
        ("STRATA_CONTROL_DIR", "control"),
        ("STRATA_RUNTIME_DIR", "runtime"),
        ("STRATA_PROFILE_DIR", "profiles"),
        ("STRATA_PRESET_DIR", "presets"),
        ("STRATA_LAUNCH_PRESET_DIR", "launch"),
        ("STRATA_TUNE_DIR", "tune"),
        ("STRATA_SETTINGS_FILE", "settings.json"),
        ("STRATA_LASTRUN", "last-run.json"),
    ];
    let fixed = [
        ("STRATA_UPDATE_FEED", feed),
        // The app brings a new version itself, after it was tried.
        ("STRATA_NO_AUTO_UPDATE", "1"),
        // It would only answer to the name that it gives a model itself.
        ("STRATA_ANY_MODEL", "1"),
        ("PYTHONNOUSERSITE", "1"),
        ("PYTHONUNBUFFERED", "1"),
    ];
    let folders = folders.into_iter().map(|(name, at_)| (name.to_string(), at(at_)));
    folders.chain(fixed.into_iter().map(|(name, value)| (name.to_string(), value.to_string()))).collect()
}

/// The settings that mean something to it. Where its parts go it finds out by itself.
pub fn known(tuning: &Tuning) -> Tuning {
    Tuning { context: tuning.context, at_once: tuning.at_once, idle_minutes: tuning.idle_minutes, ..Default::default() }
}

/// The words behind the name of the program.
pub fn command(tuning: &Tuning, start: &Start) -> Result<Vec<OsString>> {
    tuning.check()?;
    let gone =
        || Failure::failed("The settings of this model are gone. Delete it on the page My PCs, and get it again.");
    let text = std::fs::read_to_string(start.model).map_err(|_| gone())?;
    let note: Note = serde_json::from_str(&text).unwrap_or_default();
    let home = start.model.parent().ok_or_else(gone)?;
    let settings = home.join(SETTINGS).join(note.settings.ok_or_else(gone)?);
    let mut out: Vec<OsString> = vec!["serve".into(), "--profile".into(), settings.into()];
    for (name, value) in
        [("--host", "127.0.0.1"), ("--port", &start.port.to_string()), ("--shutdown-timeout", LAST_WORDS)]
    {
        out.extend([name.into(), value.into()]);
    }
    // It fetches no pictures from the internet and starts no tools of its own.
    out.push("--offline".into());
    if tuning.answers() > 1 {
        out.extend(["--parallel".into(), tuning.answers().to_string().into()]);
    }
    Ok(out)
}

// The setup ---------------------------------------------------------------------------------------

fn order(w: &Wish) -> Vec<OsString> {
    let (home, mac) = (w.offer.home(w.folder), w.machine.system.starts_with("macos"));
    let mut out: Vec<OsString> = ["--output", "jsonl", "--yes", "--no-start"].map(Into::into).to_vec();
    for (name, value) in [
        ("--family", w.offer.family.clone()),
        ("--model", w.offer.model.clone()),
        ("--context", w.context.to_string()),
        ("--vision", "yes".into()),
    ] {
        out.extend([name.into(), value.into()]);
    }
    out.extend(["--data-dir".into(), home.clone().into()]);
    if !mac {
        out.extend(["--models-dir".into(), home.join(FILES).into()]);
        if ["qwen", "coder"].contains(&w.offer.family.as_str()) {
            // It would guess how fast the model is going to be. The app says nothing that was not measured.
            out.extend(["--experimental-speed-projection".into(), "off".into()]);
        }
        if !w.machine.cards.is_empty() && w.machine.cards.iter().all(|c| c.maker == Maker::Intel) {
            out.extend(["--backend".into(), "sycl".into()]);
        }
    }
    out
}

/// What the setup has said so far.
#[derive(Default)]
struct Said {
    /// Bytes by the name of a file.
    there: HashMap<String, u64>,
    problem: Option<Failure>,
    settings: Option<String>,
    /// Its last lines for people. They only go to the log of the app.
    last: VecDeque<String>,
}

impl Said {
    fn hear(&mut self, line: &str, most: u64, told: &(dyn Fn(Word) + Send + Sync)) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let text = |key: &str| v[key].as_str().map(short).unwrap_or_default();
        match v["event"].as_str().unwrap_or_default() {
            "step" => told(Word::Waits(&Failure::failed(format!("Strata: {}", text("title"))))),
            "progress" => {
                let done = self.there.entry(text("label")).or_default();
                *done = v["done_bytes"].as_u64().unwrap_or(0).max(*done);
                // The sizes in our list are rounded, and it is not done before it says so.
                told(Word::There(self.there.values().sum::<u64>().min(most.saturating_sub(1))));
            }
            "error" => {
                let size = |key: &str| v[key].as_u64().map(size_words);
                self.problem = Some(match (v["kind"].as_str(), size("needed_bytes"), size("free_bytes")) {
                    (Some("no_space"), Some(needed), Some(free)) => Failure::failed(format!(
                        "There is not enough room on the drive with your models: {needed} are needed, and {free} are free."
                    )),
                    _ => {
                        let (what, way) = (text("message"), text("hint"));
                        // Some name options of a command line that nobody has here.
                        let way = if way.is_empty() || way.contains("--") || way.contains("strata ") {
                            String::new()
                        } else {
                            format!(" ({way})")
                        };
                        Failure::failed(format!("Strata could not make this model ready: {what}{way}"))
                    }
                });
            }
            "done" if v["exit_code"] == 0 => {
                let file = v["run_config"].as_str().map(Path::new).and_then(Path::file_name);
                self.settings = file.map(|n| n.to_string_lossy().into_owned());
            }
            _ => {}
        }
    }
}

/// Lets the setup of Strata bring a model, or go over one that is there. What has come so far stays when it is stopped, and the
/// next time it goes on from there.
pub async fn make_ready(
    setup: &Program,
    w: &Wish<'_>,
    cancel: &CancellationToken,
    told: &(dyn Fn(Word) + Send + Sync),
) -> Result<()> {
    let home = w.offer.home(w.folder);
    let settings = home.join(SETTINGS);
    let problem = |e: std::io::Error| Failure::failed(format!("{} cannot be written: {e}.", settings.display()));
    std::fs::create_dir_all(&settings).map_err(problem)?;
    match Note::of(w.folder, w.offer) {
        // From now on nobody takes parts of it for other models.
        None => w.note(None).write(w.folder, w.offer)?,
        Some(note) => {
            for file in note.damaged(&home) {
                tracing::warn!("{} is damaged or gone, so it comes once more", file.display());
                let mut mark = file.clone().into_os_string();
                mark.push(DONE);
                for old in [file, mark.into()] {
                    match std::fs::remove_file(&old) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            return Err(Failure::failed(format!("{} cannot be deleted: {e}.", old.display())));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    enough_room(&home, w.offer.size().saturating_sub(size_of(&home)))?;

    let mut launch = Launch::new(setup.exe.clone(), &[], &home);
    launch.args = setup.before.iter().cloned().chain(order(w)).collect();
    launch.set = setup.set.clone();
    launch.set.push(("STRATA_CONTROL_INSTALL".into(), "1".into()));
    launch.set.push(("STRATA_INSTALL_DIR".into(), settings.to_string_lossy().into_owned()));
    launch.set.push(("STRATA_DATA_DIR".into(), home.to_string_lossy().into_owned()));
    let Started { mut child, job } = process::start(&launch)?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (said, most) = (Mutex::new(Said::default()), w.offer.size());
    let work = async {
        let of_people = |line: &str| {
            let last = &mut lock(&said).last;
            if last.len() == 40 {
                last.pop_front();
            }
            last.push_back(short(line));
        };
        tokio::join!(lines(out, |line| lock(&said).hear(line, most, told)), lines(err, of_people));
        child.wait().await
    };
    let end = tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        end = work => Some(end),
    };
    let Some(end) = end else {
        job.kill();
        let _ = child.wait().await;
        return Err(stopped());
    };
    let said = said.into_inner().unwrap_or_else(PoisonError::into_inner);
    let code = end.ok().and_then(|s| s.code());
    let done = said.settings.filter(|name| code == Some(0) && settings.join(name).is_file());
    let Some(name) = done else {
        let last = said.last.iter().cloned().collect::<Vec<_>>().join("\n");
        tracing::warn!("the setup of Strata ended with {code:?}. Its last words:\n{last}");
        let silent = || {
            let last = said.last.iter().rev().find(|l| !l.is_empty()).cloned().unwrap_or_else(|| "none".into());
            Failure::failed(
                crate::server::cannot_run("Strata", code)
                    .unwrap_or_else(|| format!("The setup of Strata ended before it was done. Its last words: {last}")),
            )
        };
        return Err(said.problem.unwrap_or_else(silent));
    };
    Note { files: brought(&home), ..w.note(Some(name)) }.write(w.folder, w.offer)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Line by line, whatever comes.
async fn lines(from: Option<impl AsyncRead + Unpin>, mut each: impl FnMut(&str)) {
    let Some(mut from) = from else { return };
    let (mut buffer, mut line) = (vec![0u8; 8 << 10], Vec::new());
    while let Ok(n @ 1..) = from.read(&mut buffer).await {
        for byte in &buffer[..n] {
            match byte {
                b'\n' => {
                    each(String::from_utf8_lossy(&line).trim_end());
                    line.clear();
                }
                byte if line.len() < LONGEST_LINE => line.push(*byte),
                _ => {}
            }
        }
    }
    if !line.is_empty() {
        each(String::from_utf8_lossy(&line).trim_end());
    }
}

/// What it says in its own words when a start fails. None: nothing that only it would say.
pub(crate) fn explain(log: &str) -> Option<String> {
    let low = log.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["not enough device memory", "no host memory"]) {
        return Some("There was not enough memory for the model. Close other programs, above all games and videos, let it remember less (page My PCs), or choose a smaller model.".into());
    }
    if has(&["is not installed", "integrity check"]) {
        return Some(format!(
            "{BROKEN} Start the model once more: Strata then looks at everything again and brings what is missing."
        ));
    }
    // Its server is a program around the engine, and says how that one ended before it says what it wrote.
    let after = |words: &str| log.lines().rev().find_map(|l| Some(short(l.split_once(words)?.1)));
    let ended = after("the engine process ended:").or(has(&["exited before it was ready"]).then(String::new))?;
    let how = if ended.is_empty() { String::new() } else { format!(" ({})", ended.trim_end_matches('.')) };
    Some(format!(
        "The engine of Strata ended before the model was ready{how}. The newest driver from the maker of the graphics card may help."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Card, Memory};
    use crate::{library, sample};

    fn pc(maker: Maker, compute: Option<f64>, driver: &str) -> Machine {
        let card = Card { maker, compute, driver: driver.into(), memory: 12 * GIB, ..Default::default() };
        let memory = Memory { total: 48 * GIB, free: 30 * GIB };
        Machine { system: "windows-x86_64".into(), cards: vec![card], memory, ..Default::default() }
    }

    fn mac(macos: u32) -> Machine {
        let card = Card { maker: Maker::Apple, shared: true, memory: 11 * GIB, ..Default::default() };
        Machine { system: "macos-aarch64".into(), macos, cards: vec![card], ..Default::default() }
    }

    fn text(words: &[OsString]) -> String {
        words.iter().map(|w| w.to_string_lossy()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_list_is_complete_and_every_computer_gets_its_part() {
        let all = Strata::own().unwrap();
        let best = |machine: &Machine| all.program.fitting(machine).first().map(|b| b.id.clone());
        assert_eq!(best(&pc(Maker::Nvidia, Some(8.6), "621.24")).as_deref(), Some("nvidia"));
        assert_eq!(best(&pc(Maker::Nvidia, Some(6.1), "576.02")).as_deref(), Some("nvidia"));
        assert_eq!(best(&pc(Maker::Nvidia, Some(5.2), "576.02")), None);
        assert_eq!(best(&pc(Maker::Nvidia, Some(8.6), "560.10")), None, "an old driver");
        assert_eq!(best(&pc(Maker::Amd, None, "")).as_deref(), Some("amd"));
        assert_eq!(best(&pc(Maker::Intel, None, "")).as_deref(), Some("intel"));
        assert_eq!(
            (best(&mac(15)).as_deref(), best(&mac(14)), all.program.wants_macos(&mac(14))),
            (Some("mac"), None, Some(15))
        );
        assert_eq!(best(&Machine { system: "windows-x86_64".into(), ..Default::default() }), None, "without a card");
        assert!(all.program.address.starts_with(&all.feed), "the engines are those of the same release");
        for file in all.program.builds.iter().flat_map(|b| &b.files) {
            assert!(file.sha256.len() == 64 && file.size > 10_000_000 && file.name.contains(&all.program.version));
        }
        let mut ids = std::collections::HashSet::new();
        for m in &all.models {
            assert!(
                ids.insert(&m.id) && m.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                "{}",
                m.id
            );
            assert!(m.experts < m.weights && m.weights < m.download && m.context >= 262_144, "{}", m.id);
            assert!(m.page.starts_with("https://huggingface.co/") && !m.licence.is_empty() && !m.about.is_empty());
        }
        let with = |total: u64| Machine { memory: Memory { total: total * GIB, free: 0 }, ..Default::default() };
        let fits = |id: &str, ram: u64, by_size| all.offer(id).unwrap().fit(by_size, &with(ram));
        assert_eq!(fits("qwen3.8-flash-next-q2_0", 47, Fit::Shared), Fit::Shared);
        assert_eq!(fits("qwen3.8-flash-next-iq3_xxs", 47, Fit::Shared), Fit::Slow);
        assert_eq!(fits("qwen3.8-flash-next-iq3_xxs", 47, Fit::TooLarge), Fit::TooLarge);
        assert_eq!(fits("inkling-2-mini-sq-10", 8, Fit::Card), Fit::Card, "that one can lie on the card");
        assert!(all.for_this(&mac(26)).count() < all.for_this(&pc(Maker::Amd, None, "")).count());
    }

    #[test]
    fn what_the_setup_is_told() {
        let all = Strata::own().unwrap();
        let folder = Path::new("models");
        let ask = |id: &str, machine: &Machine| {
            let offer = all.offer(id).unwrap();
            let state = Path::new("state");
            text(&order(&Wish { offer, folder, context: 32_768, version: "1", state, machine }))
        };
        let nvidia = pc(Maker::Nvidia, Some(8.6), "621.24");
        let words = ask("qwen4-35b-a3b-compact", &nvidia);
        assert!(words.starts_with(
            "--output jsonl --yes --no-start --family qwen4-35b-a3b --model Compact --context 32768 --vision yes --data-dir "
        ));
        assert!(words.contains("--models-dir") && !words.contains("--backend") && !words.contains("--experimental"));
        assert!(ask("qwen3.8-flash-next-q2_0", &nvidia).contains("--experimental-speed-projection off"));
        assert!(ask("qwen4-35b-a3b-compact", &pc(Maker::Intel, None, "")).ends_with("--backend sycl"));
        let apple = ask("qwen3.8-flash-next-q2_0", &mac(26));
        assert!(!apple.contains("--models-dir") && !apple.contains("--experimental"), "{apple}");

        let server = Program { before: vec![Path::new("a").join("strata.py").into()], ..Default::default() };
        assert_eq!(text(&setup_of(&server).before), Path::new("a").join("setup.py").to_string_lossy());
    }

    #[test]
    fn what_the_setup_says() {
        let heard = Mutex::new(vec![]);
        let told = |word: Word| {
            lock(&heard).push(match word {
                Word::There(n) => n.to_string(),
                Word::Waits(why) => why.message.clone(),
            });
        };
        let mut said = Said::default();
        for line in [
            "running 1 test",
            r#"{"event":"step","n":4,"title":"the Qwen4-35B-A3B engine"}"#,
            r#"{"event":"progress","label":"a","done_bytes":40,"total_bytes":50}"#,
            r#"{"event":"progress","label":"b","done_bytes":30,"total_bytes":60}"#,
            r#"{"event":"progress","label":"a","done_bytes":10,"total_bytes":50}"#,
            r#"{"event":"progress","label":"b","done_bytes":60,"total_bytes":60}"#,
            r#"{"event":"warning","message":"little memory"}"#,
            r#"{"event":"done","exit_code":0,"run_config":"/x/settings/strata-a.json"}"#,
        ] {
            said.hear(line, 100, &told);
        }
        assert_eq!(heard.into_inner().unwrap(), ["Strata: the Qwen4-35B-A3B engine", "40", "70", "70", "99"]);
        assert_eq!((said.settings.as_deref(), said.problem.is_none()), (Some("strata-a.json"), true));

        let problem = |line: &str| {
            let mut said = Said::default();
            said.hear(line, 100, &|_| {});
            said.problem.unwrap().message
        };
        let words = problem(r#"{"event":"error","message":"no internet","hint":"check the cable","exit_code":1}"#);
        assert!(words.ends_with("no internet (check the cable)"), "{words}");
        let words = problem(r#"{"event":"error","message":"too big","hint":"use --model Q2_0","exit_code":1}"#);
        assert!(words.ends_with("ready: too big"), "nobody has that command line here: {words}");
    }

    #[test]
    fn a_model_is_ready_for_one_place_and_one_installation() {
        let all = Strata::own().unwrap();
        let root = sample::folder();
        let (folder, state, offer) = (root.join("models"), root.join("state"), &all.models[0]);
        let machine = Machine::default();
        let wish =
            |context: u32| Wish { offer, folder: &folder, context, version: "1", state: &state, machine: &machine };
        std::fs::create_dir_all(offer.home(&folder).join(SETTINGS)).unwrap();
        wish(8_192).note(None).write(&folder, offer).unwrap();
        // Its files look like those of other models.
        sample::Sample::model("Shard").write(&offer.home(&folder).join("models").join("Shard-Q2_0.gguf"));
        assert!(all.list(&folder).is_empty() && library::Library::default().list(&folder, None).is_empty());
        assert!(!wish(8_192).is_ready());

        std::fs::write(offer.home(&folder).join(SETTINGS).join("strata-a.json"), "{}").unwrap();
        wish(8_192).note(Some("strata-a.json".into())).write(&folder, offer).unwrap();
        assert!(wish(8_192).is_ready() && !wish(4_096).is_ready());
        let list = all.list(&folder);
        assert_eq!((list.len(), list[0].id.as_str(), list[0].runs), (1, "inkling-2-mini:strata-sq-10", Runs::Strata));
        assert_eq!(all.at(list[0].place()).unwrap().id, offer.id);

        let start = Start {
            id: "x",
            model: &below(&folder, &offer.place()),
            eyes: None,
            helper: None,
            facts: &offer.facts(),
            port: 4_000,
            has_card: true,
            spare: 0,
            remember: 0,
        };
        let words = text(&command(&Tuning { at_once: Some(2), ..Default::default() }, &start).unwrap());
        assert!(words.starts_with("serve --profile ") && words.contains("strata-a.json --host 127.0.0.1 --port 4000"));
        assert!(words.ends_with("--offline --parallel 2"), "{words}");

        let part = offer.home(&folder).join("models").join("Shard-Q2_0.gguf");
        let files = brought(&offer.home(&folder));
        assert_eq!(files.keys().collect::<Vec<_>>(), ["Shard-Q2_0.gguf"]);
        Note { files, ..wish(8_192).note(Some("strata-a.json".into())) }.write(&folder, offer).unwrap();
        assert!(wish(8_192).is_ready());
        std::fs::write(&part, "half").unwrap();
        assert!(!wish(8_192).is_ready(), "a file has another length than before");

        wish(8_192).note(Some("strata-a.json".into())).write(&folder, offer).unwrap();
        doubt(&folder, offer);
        assert!(!wish(8_192).is_ready() && all.list(&folder).len() == 1, "it is still there");
        wish(8_192).note(Some("strata-a.json".into())).write(&folder, offer).unwrap();
        std::fs::remove_dir_all(&state).unwrap();
        assert!(!wish(8_192).is_ready(), "its engine is gone");
        remove(&folder, offer).unwrap();
        assert!(!folder.join(FOLDER).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_a_failed_start_means() {
        assert!(explain("[strata] FAILED: not enough device memory").unwrap().contains("not enough memory"));
        assert!(explain("component strata-inkling 0.1.99 is not installed").unwrap().starts_with(BROKEN));
        let words = "serve.EngineDied: the engine exited before it was ready (see engine.log)\nthe engine process ended: exit code 0xC0000135: a DLL the program needs was not found\n  (those are the launcher's own lines)";
        assert!(explain(words).unwrap().contains("before the model was ready (exit code 0xC0000135: a DLL"));
        assert!(explain("the engine exited before it was ready").unwrap().contains("was ready. The newest driver"));
        assert_eq!(explain("something else"), None);
    }
}
