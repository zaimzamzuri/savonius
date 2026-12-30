//! One running model: a llama-server of its own that the app starts and stops, or one of the other programs in the same way. It listens
//! on this computer only, and it answers only to a key that is made anew at every start.

use crate::fetch::stopped;
use crate::machine::MIB;
use crate::program::Runs;
use crate::size_words;
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tools::process::{self, Launch, Started};
use tools::{Failure, FailureKind, Result};

const LOG_LINES: usize = 400;
const LONGEST_LINE: usize = 2_000;
/// Another program can take the port between the moment it was found free and the start.
const TRIES: usize = 3;

/// What is started. Tests put a program of their own here, with what it needs before and beside our arguments.
#[derive(Debug, Clone, Default)]
pub struct Program {
    pub exe: PathBuf,
    pub before: Vec<OsString>,
    pub set: Vec<(String, String)>,
    pub runs: Runs,
}

/// What a model can do, as the server reports it once it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Abilities {
    /// Tokens for each answer that is worked on.
    pub context: u32,
    pub tools: bool,
    pub parallel_tools: bool,
    pub pictures: bool,
    /// The words with which it can be told how long to think, from short to long.
    pub efforts: Vec<String>,
    /// Which program this is, and which version of it.
    pub build: String,
}

/// Where its parts went, in bytes, as the server's log says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Taken {
    pub card: u64,
    pub ram: u64,
    /// The part that sees pictures. It is on the card, unless the settings say otherwise.
    pub eyes: u64,
    /// The part of `card` that lies in RAM as well: experts that llama.cpp keeps on the card because there is room for them.
    pub copies: u64,
    /// Layers on the card, and all of them.
    pub layers: Option<(u32, u32)>,
}

#[derive(Default)]
struct Log {
    lines: VecDeque<String>,
    taken: Taken,
    /// The most working memory of each device so far, for one model. llama.cpp writes the size once more whenever it grows.
    working: HashMap<String, u64>,
    mapped: Mapped,
}

/// The part of the file of a model that each side looks at. On a Mac both look at the same memory, and what both of them see
/// must not count twice.
#[derive(Default)]
struct Mapped {
    file: u64,
    card: u64,
    ram: u64,
}

impl Mapped {
    fn twice(&self) -> u64 {
        if self.file == 0 { 0 } else { (self.card + self.ram).saturating_sub(self.file).min(self.ram) }
    }
}

pub struct Running {
    /// As in "http://127.0.0.1:50123", without anything after it.
    pub address: String,
    pub key: String,
    pub abilities: Abilities,
    /// Seconds until it was ready.
    pub loading: f64,
    runs: Runs,
    log: Arc<Mutex<Log>>,
    stop: CancellationToken,
    ended: watch::Receiver<Option<End>>,
}

/// How the program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct End {
    code: Option<i32>,
    /// Because the app wanted it to.
    wanted: bool,
}

/// Waits for the end and gives back a copy, because what the channel hands out must not be held while waiting for more.
async fn over(ended: &mut watch::Receiver<Option<End>>) -> End {
    ended.wait_for(Option::is_some).await.ok().and_then(|e| *e).unwrap_or(End { code: None, wanted: false })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

static SIZE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\S+)\s+(model|KV|RS|compute|output|rotation|h_nextn|layer input) buffer size\s*=\s*([0-9.]+) MiB")
        .expect("a fixed pattern")
});
static COPIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"MoE cache size\s*=\s*([0-9.]+) MiB").expect("a fixed pattern"));
static EYES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"memory usage of mmproj is ([0-9.]+) MiB").expect("a fixed pattern"));
static DEVICE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s+\S+: (.+) \((\d+) MiB, \d+ MiB free\)\s*$").expect("a fixed pattern"));
static FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"file size\s*=\s*([0-9.]+) (MiB|GiB)").expect("a fixed pattern"));
static LAYERS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"offloaded (\d+)/(\d+) layers to GPU").expect("a fixed pattern"));

impl Log {
    fn line(&mut self, line: &str) {
        let bytes = |text: &str| (text.parse::<f64>().unwrap_or(0.0) * MIB as f64) as u64;
        if line.starts_with("llama_context: constructing") {
            // A model that guesses ahead has working memory of its own.
            self.working.clear();
        }
        // The part that sees pictures names its working memory too, but the sum for that part holds it already.
        if let Some(found) = SIZE.captures(line).filter(|_| !line.starts_with("mtmd_")) {
            let (name, mut more) = (found[1].to_ascii_lowercase(), bytes(&found[3]));
            if &found[2] == "compute" {
                let most = self.working.entry(name.clone()).or_default();
                let before = *most;
                *most = before.max(more);
                more = more.saturating_sub(before);
            }
            // "CUDA0" is the card, "CUDA_Host", "CPU" and "CPU_Mapped" are the computer's own memory. So is "AMX", a way in
            // which the server processors of Intel keep a model.
            let ram = name.starts_with("cpu") || name.contains("host") || name == "amx";
            let (side, seen) = match ram {
                true => (&mut self.taken.ram, &mut self.mapped.ram),
                false => (&mut self.taken.card, &mut self.mapped.card),
            };
            *side += more;
            if name.ends_with("_mapped") {
                *seen += more;
                let twice = self.mapped.twice();
                self.taken.ram = self.taken.ram.saturating_sub(twice);
                self.mapped.ram -= twice;
            }
        }
        if let Some(found) = COPIES.captures(line) {
            let more = bytes(&found[1]);
            self.taken.card += more;
            self.taken.copies += more;
        }
        if let Some(found) = FILE.captures(line) {
            let unit = if &found[2] == "GiB" { 1_024 } else { 1 };
            self.mapped = Mapped { file: bytes(&found[1]) * unit, ..Default::default() };
        }
        if let Some(found) = EYES.captures(line) {
            self.taken.eyes = bytes(&found[1]);
        }
        // A helper reports its own layers later.
        if self.taken.layers.is_none()
            && let Some(found) = LAYERS.captures(line)
        {
            self.taken.layers = found[1].parse().ok().zip(found[2].parse().ok());
        }
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_string());
    }
    fn end(&self, count: usize) -> String {
        self.lines.iter().skip(self.lines.len().saturating_sub(count)).cloned().collect::<Vec<_>>().join("\n")
    }
}

/// Reads line by line, whatever comes: a line without an end does not fill the memory.
fn follow(from: Option<impl AsyncRead + Unpin + Send + 'static>, log: &Arc<Mutex<Log>>) -> tokio::task::JoinHandle<()> {
    let log = log.clone();
    tokio::spawn(async move {
        let Some(mut from) = from else { return };
        let (mut buffer, mut line) = (vec![0u8; 8 * 1024], Vec::new());
        while let Ok(n @ 1..) = from.read(&mut buffer).await {
            for byte in &buffer[..n] {
                match byte {
                    b'\n' => {
                        lock(&log).line(String::from_utf8_lossy(&line).trim_end());
                        line.clear();
                    }
                    byte if line.len() < LONGEST_LINE => line.push(*byte),
                    _ => {}
                }
            }
        }
        if !line.is_empty() {
            lock(&log).line(String::from_utf8_lossy(&line).trim_end());
        }
    })
}

/// Runs the program only to see whether it can run here, and which graphics cards it finds.
pub async fn devices(program: &Program) -> Result<Vec<String>> {
    let folder = program.exe.parent().map(PathBuf::from).unwrap_or_default();
    let mut launch = Launch::new(program.exe.clone(), &[], &folder);
    // These have no such list. They only say which one they are, and that shows that they can run.
    let ask = if [Runs::OpenVino, Runs::Strata].contains(&program.runs) { "--version" } else { "--list-devices" };
    launch.args = program.before.iter().cloned().chain([ask.into()]).collect();
    launch.set = program.set.clone();
    // The first time a virus scanner looks at some hundred megabytes.
    launch.timeout = Duration::from_secs(120);
    let end = process::execute(&launch, &CancellationToken::new()).await?;
    if end.code != Some(0) {
        return Err(Failure::failed(explain(program.runs, &end.output, end.code)));
    }
    let one = |line: &str| {
        let found = DEVICE.captures(line)?;
        // On a Mac a library of the processor is in this list too, without any memory.
        let memory = found[2].parse::<u64>().ok().filter(|n| *n > 0)?;
        Some(format!("{} ({})", &found[1], size_words(memory * MIB)))
    };
    Ok(end.output.lines().skip_while(|l| !l.contains("Available devices")).filter_map(one).collect())
}

/// Starts a model and waits until it is ready to answer.
pub async fn start(
    program: &Program,
    command: &(dyn Fn(u16) -> Result<Vec<OsString>> + Send + Sync),
    patience: Duration,
    cancel: &CancellationToken,
) -> Result<Running> {
    let mut tries = 0;
    loop {
        tries += 1;
        let port = free_port()?;
        match try_start(program, command(port)?, port, patience, cancel).await {
            Err((_, true)) if tries < TRIES => {}
            Err((failure, _)) => return Err(failure),
            Ok(running) => return Ok(running),
        }
    }
}

fn free_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0));
    let port = listener.and_then(|l| l.local_addr()).map(|a| a.port());
    port.map_err(|e| Failure::failed(format!("No free port was found on this computer: {e}.")))
}

/// The failure says whether only the port was the problem.
async fn try_start(
    program: &Program,
    args: Vec<OsString>,
    port: u16,
    patience: Duration,
    cancel: &CancellationToken,
) -> std::result::Result<Running, (Failure, bool)> {
    let begun = Instant::now();
    let key = domain::ids::new_secret("local_");
    let folder = program.exe.parent().map(PathBuf::from).unwrap_or_default();
    let mut launch = Launch::new(program.exe.clone(), &[], &folder);
    launch.args = program.before.iter().cloned().chain(args).collect();
    launch.set = program.set.clone();
    // Other programs can read the arguments of a program, but not so easily what it was given this way.
    launch.set.push((program.runs.key().into(), key.clone()));
    let Started { mut child, job } = process::start(&launch).map_err(|e| (e, false))?;

    let log = Arc::new(Mutex::new(Log::default()));
    let readers = [follow(child.stdout.take(), &log), follow(child.stderr.take(), &log)];
    let stop = CancellationToken::new();
    let (tell, ended) = watch::channel(None);
    let wanted = stop.clone();
    tokio::spawn(async move {
        let end = tokio::select! {
            status = child.wait() => End { code: status.ok().and_then(|s| s.code()), wanted: false },
            _ = wanted.cancelled() => {
                job.kill();
                let status = child.wait().await;
                End { code: status.ok().and_then(|s| s.code()), wanted: true }
            }
        };
        drop(job);
        // Its last words say why it ended.
        for reader in readers {
            let _ = tokio::time::timeout(Duration::from_millis(500), reader).await;
        }
        let _ = tell.send(Some(end));
    });
    let mut running = Running {
        address: format!("http://127.0.0.1:{port}"),
        key,
        abilities: Abilities::default(),
        loading: 0.0,
        runs: program.runs,
        log,
        stop,
        ended,
    };
    let ready = if program.runs == Runs::OpenVino { "/v2/health/ready" } else { "/health" };
    // Whoever leaves this function without the model drops it, and that stops the program.
    let http = Client::builder().no_proxy().timeout(Duration::from_secs(5)).build();
    let http = http.map_err(|e| (Failure::failed(e.to_string()), false))?;
    let mut ended = running.ended.clone();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                running.stop().await;
                return Err((stopped(), false));
            }
            end = over(&mut ended) => {
                let words = running.log(LOG_LINES);
                let title = program.runs.title();
                tracing::warn!("{title} did not start (code {:?}). Its last words:\n{}", end.code, running.log(25));
                return Err((Failure::failed(explain(program.runs, &words, end.code)), words.contains("couldn't bind")));
            }
            _ = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
        // While it loads, this answers with an error.
        if http.get(format!("{}{ready}", running.address)).send().await.is_ok_and(|r| r.status().is_success()) {
            break;
        }
        if begun.elapsed() > patience {
            running.stop().await;
            let minutes = patience.as_secs().div_ceil(60);
            let words = format!(
                "The model was not ready after {minutes} minutes, so it was stopped. It may be too large for this computer, or lie on a slow drive."
            );
            return Err((Failure::new(FailureKind::Timeout, words), false));
        }
    }
    // OpenVINO says nothing about its model. Whoever starts it knows that from the files.
    if program.runs != Runs::OpenVino {
        let about = http.get(format!("{}/props", running.address)).bearer_auth(&running.key).send().await;
        let about: Value = match about {
            Ok(answer) => answer.json().await.unwrap_or_default(),
            Err(_) => Value::Null,
        };
        running.abilities = Abilities::of(&about);
    }
    running.loading = begun.elapsed().as_secs_f64();
    Ok(running)
}

impl Abilities {
    fn of(v: &Value) -> Self {
        let caps = &v["chat_template_caps"];
        let list = |v: &Value| -> Vec<String> {
            v.as_array().map(|l| l.iter().filter_map(|e| e.as_str().map(String::from)).collect()).unwrap_or_default()
        };
        let not = list(&caps["reasoning_effort_rejected"]);
        Self {
            context: v["default_generation_settings"]["n_ctx"].as_u64().unwrap_or(0) as u32,
            tools: caps["supports_tools"] == true && caps["supports_tool_calls"] != false,
            parallel_tools: caps["supports_parallel_tool_calls"] == true,
            pictures: v["modalities"]["vision"] == true,
            efforts: list(&caps["reasoning_effort_levels"]).into_iter().filter(|e| !not.contains(e)).collect(),
            build: v["build_info"].as_str().unwrap_or_default().chars().take(60).collect(),
        }
    }
}

impl Running {
    pub fn alive(&self) -> bool {
        self.ended.borrow().is_none()
    }
    pub fn taken(&self) -> Taken {
        lock(&self.log).taken
    }
    /// The last lines the server wrote. They hold no words of a conversation.
    pub fn log(&self, lines: usize) -> String {
        lock(&self.log).end(lines)
    }
    /// Waits until it ends, and says why if nobody wanted that. Whoever waits does not keep it alive.
    pub fn end(&self) -> impl Future<Output = Option<String>> + Send + use<> {
        let (mut ended, log, runs) = (self.ended.clone(), self.log.clone(), self.runs);
        async move {
            let end = over(&mut ended).await;
            (!end.wanted).then(|| explain(runs, &lock(&log).end(LOG_LINES), end.code))
        }
    }
    /// Ends it and waits until its memory is free again.
    pub async fn stop(&self) {
        self.stop.cancel();
        let mut ended = self.ended.clone();
        let _ = tokio::time::timeout(Duration::from_secs(20), over(&mut ended)).await;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// The part of Windows that Microsoft's compiler expects, always the newest one. It has to be at least as new as the tools
/// that llama.cpp was built with: https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist, 2026-12-25.
pub const RUNTIME: &str = "https://aka.ms/vc14/vc_redist.x64.exe";

/// Windows' own numbers for a program that could not run at all.
pub(crate) fn cannot_run(title: &str, code: Option<i32>) -> Option<String> {
    match code.map(|c| c as u32) {
        Some(0xC000_0135) => Some(format!(
            "Windows lacks a part that {title} needs, the Visual C++ runtime. Install it from Microsoft, then try again: {RUNTIME}"
        )),
        Some(0xC000_001D) => Some(format!("The processor of this computer lacks commands that {title} needs.")),
        _ => None,
    }
}

/// Makes a sentence with a way out of what the server wrote last.
fn explain(runs: Runs, log: &str, code: Option<i32>) -> String {
    let title = runs.title();
    if let Some(why) = cannot_run(title, code) {
        return why;
    }
    if let Some(why) = crate::strata::explain(log).filter(|_| runs == Runs::Strata) {
        return why;
    }
    let low = log.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["unknown model architecture", "unknown pre-tokenizer", "vlm model type"])
        || (low.contains("model type") && low.contains("not supported"))
    {
        return format!(
            "This model is newer than the {title} of this app. A coming version of the app will know it. Until then choose another model."
        );
    }
    if low.contains("trust_remote_code") {
        return "This model needs a program of its own that comes with it. The app runs no programs of strangers, so choose another model.".into();
    }
    if has(&[
        "out of memory",
        "failed to allocate",
        "unable to allocate",
        "outofdevicememory",
        "bad allocation",
        "not enough memory",
        // As Apple's Metal says it.
        "insufficient memory",
        "attempting to allocate",
        // And OpenVINO of graphics.
        "exceeded max size of memory",
    ]) {
        return "There was not enough memory for the model. Let it remember less (a smaller context), close other programs, above all games and videos, or choose a smaller model.".into();
    }
    if has(&[
        "not within the file bounds",
        "corrupted or incomplete",
        "invalid magic",
        "failed to read magic",
        "invalid data",
        // And as MLX does.
        "[load_safetensors]",
        "no safetensors found",
        "parameters not in model",
        // And OpenVINO.
        "incorrect weights in bin file",
        "is_valid_weights_range",
        "pugi::status_ok",
    ]) {
        return "The file of the model is damaged or not complete. Delete it and download it again.".into();
    }
    if let Some(line) =
        log.lines().find(|l| l.contains("error while handling argument") || l.contains("error: invalid argument"))
    {
        return format!("{title} does not accept one of the additional options: {}", short(line));
    }
    if let Some(line) = reason(log).filter(|_| runs == Runs::OpenVino) {
        return format!("{title} could not start the model: {}", short(line));
    }
    let last = log.lines().rev().find(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("error") || l.contains("failed") || l.contains("exception")
    });
    match last.or_else(|| log.lines().rev().find(|l| !l.trim().is_empty())) {
        Some(line) => format!("{title} ended by itself. Its last words: {}", short(line)),
        None => format!("{title} ended without a word (code {}).", code.map_or("none".into(), |c| c.to_string())),
    }
}

/// OpenVINO writes the reason below some lines that only name places in its own source.
fn reason(log: &str) -> Option<&str> {
    let places = |l: &&str| l.contains("Exception from") || l.starts_with("Check '") || l.trim().is_empty();
    let line = log.lines().skip_while(|l| !l.contains("Exception from")).find(|l| !places(l))?;
    // Every other line begins with the time.
    (!line.starts_with("[20")).then_some(line)
}

pub(crate) fn short(line: &str) -> String {
    let line = line.trim();
    let mut out: String = line.chars().take(300).collect();
    if line.chars().count() > 300 {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend;

    const PLAY: &str = "pretend::tests::play";

    async fn go(role: &str) -> Result<Running> {
        let program = pretend::program(PLAY, role);
        let command = |port: u16| Ok(vec!["--port".into(), port.to_string().into()]);
        start(&program, &command, Duration::from_secs(20), &CancellationToken::new()).await
    }

    #[tokio::test]
    async fn a_model_starts_answers_and_stops() {
        let model = go("good").await.unwrap();
        assert!(model.alive());
        assert_eq!((model.abilities.context, model.abilities.tools, model.abilities.pictures), (32_768, true, false));
        assert_eq!(model.abilities.efforts, ["low", "high"]);
        let taken = model.taken();
        assert_eq!((taken.card, taken.ram, taken.layers), (1_100 * MIB, 50 * MIB, Some((20, 33))));
        assert!(!model.log(LOG_LINES).contains(&model.key), "the key stands nowhere");
        // Without the key nobody gets an answer.
        let http = Client::builder().no_proxy().build().unwrap();
        let without = http.get(format!("{}/props", model.address)).send().await.unwrap();
        assert_eq!(without.status(), 401);
        let address = format!("{}/health", model.address);
        model.stop().await;
        assert!(!model.alive() && model.end().await.is_none());
        assert!(http.get(address).send().await.is_err(), "the program is gone");
    }

    #[tokio::test]
    async fn the_cards_it_finds() {
        let found = devices(&pretend::program(PLAY, "good")).await.unwrap();
        assert_eq!(found, ["Pretend RTX (12 GB)"]);
        let missing = Program { exe: "nowhere/llama-server.exe".into(), ..Default::default() };
        assert!(devices(&missing).await.is_err());
    }

    #[tokio::test]
    async fn why_it_did_not_start_is_said_in_plain_words() {
        for (role, words) in [
            ("no-memory", "not enough memory"),
            ("too-new", "newer than the llama.cpp"),
            ("damaged", "download it again"),
            ("silent", "ended by itself"),
        ] {
            let why = go(role).await.err().unwrap().message;
            assert!(why.contains(words), "{role}: {why}");
        }
    }

    #[tokio::test]
    async fn a_model_that_dies_says_why() {
        let model = go("dies").await.unwrap();
        let why = tokio::time::timeout(Duration::from_secs(10), model.end()).await.unwrap().unwrap();
        assert!(why.contains("not enough memory"), "{why}");
        assert!(!model.alive());
    }

    #[tokio::test]
    async fn loading_can_be_stopped() {
        let cancel = CancellationToken::new();
        let program = pretend::program(PLAY, "slow");
        let command = |port: u16| Ok(vec!["--port".into(), port.to_string().into()]);
        let stop = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(700)).await;
            stop.cancel();
        });
        let begun = Instant::now();
        let end = start(&program, &command, Duration::from_secs(20), &cancel).await.err().unwrap();
        assert_eq!(end.kind, FailureKind::Cancelled);
        assert!(begun.elapsed() < Duration::from_secs(10));
        let late = start(&program, &command, Duration::from_millis(500), &CancellationToken::new()).await;
        assert_eq!(late.err().unwrap().kind, FailureKind::Timeout);
    }

    #[test]
    fn sizes_from_the_log() {
        let mut log = Log::default();
        for line in [
            "load_tensors:        CUDA0 model buffer size =  5000.00 MiB",
            "load_tensors:   CPU_Mapped model buffer size =   100.00 MiB",
            "load_tensors:   CPU_Mapped model buffer size =   200.00 MiB",
            "sched_reserve:      CUDA0 compute buffer size =   300.00 MiB",
            "sched_reserve:  CUDA_Host compute buffer size =    20.00 MiB",
            "sched_reserve:      CUDA0 compute buffer size =   300.00 MiB",
            "memory_update:      CUDA0 compute buffer size =   350.00 MiB",
            "srv    load_model: [mtmd] estimated worst-case memory usage of mmproj is 900.00 MiB (took 5.00 ms)",
        ] {
            log.line(line);
        }
        let taken = Taken { card: 5_350 * MIB, ram: 320 * MIB, eyes: 900 * MIB, ..Default::default() };
        assert_eq!(log.taken, taken, "working memory that is named twice counts once");
    }

    #[test]
    fn what_the_real_one_wrote() {
        // b13692 with Qwen3.5 0.8B on a Mac with an M1, 2026-12-25.
        let mut log = Log::default();
        for line in [
            "srv    load_model: [mtmd] estimated worst-case memory usage of mmproj is 305.04 MiB (took 13.81 ms)",
            "common_memory_breakdown_print: |   - MTL0 (Apple M1)    |  5461 = 5460 + ( 998 =   526 +     403 +      69) +        -998 |",
            "common_params_fit_impl: projected to use 998 MiB of device memory vs. 5460 MiB of free device memory",
            "print_info: file size   = 526.50 MiB (5.87 BPW)",
            "load_tensors: offloading output layer to GPU",
            "load_tensors: offloading 23 repeating layers to GPU",
            "load_tensors: offloaded 25/25 layers to GPU",
            "load_tensors:   CPU_Mapped model buffer size =   257.66 MiB",
            "load_tensors:  MTL0_Mapped model buffer size =   526.50 MiB",
            "llama_context: constructing llama_context",
            "llama_context:        CPU  output buffer size =     0.95 MiB",
            "llama_kv_cache:       MTL0 KV buffer size =   384.00 MiB",
            "llama_kv_cache: size =  384.00 MiB ( 32768 cells,   6 layers,  1/1 seqs), K (f16):  192.00 MiB, V (f16):  192.00 MiB",
            "llama_memory_recurrent:       MTL0 RS buffer size =    19.27 MiB",
            "sched_reserve:       MTL0 compute buffer size =    65.08 MiB",
            "sched_reserve:        CPU compute buffer size =    42.02 MiB",
            "mtmd_context:       MTL0 compute buffer size =   161.31 MiB",
            "mtmd_context:        CPU compute buffer size =    24.93 MiB",
            "reserve_output:       MTL0 output buffer size =     8.27 MiB",
        ] {
            log.line(line);
        }
        let whole = |bytes: u64| bytes as f64 / MIB as f64;
        let taken = log.taken;
        assert_eq!((whole(taken.card).round(), whole(taken.ram).round()), (1_003.0, 43.0), "its file is there once");
        assert_eq!((whole(taken.eyes).round(), taken.layers), (305.0, Some((25, 25))));
        // A second model that guesses ahead.
        log.line("llama_context: constructing llama_context");
        log.line("sched_reserve:       MTL0 compute buffer size =    30.00 MiB");
        assert_eq!(whole(log.taken.card).round(), 1_033.0);
    }

    #[test]
    fn a_processor_that_keeps_a_model_in_its_own_way() {
        // b13692 with Qwen3 0.6B on a PC without a graphics card, 2026-12-27. On an AMD EPYC the same 319.71 MiB are "CPU_REPACK".
        let mut log = Log::default();
        for line in [
            "load_tensors: offloaded 0/29 layers to GPU",
            "load_tensors:   CPU_Mapped model buffer size =    83.46 MiB",
            "load_tensors:          AMX model buffer size =   319.71 MiB",
        ] {
            log.line(line);
        }
        let whole = |bytes: u64| (bytes as f64 / MIB as f64).round();
        assert_eq!((log.taken.card, whole(log.taken.ram)), (0, 403.0), "nothing is on a card that is not there");
    }

    #[test]
    fn experts_that_are_on_the_card_as_well() {
        // b13632 with Gemma 4 26B A4B on a PC with an RTX 3080 Ti, 2026-12-27.
        let mut log = Log::default();
        for line in [
            "srv    load_model: [mtmd] estimated worst-case memory usage of mmproj is 2379.44 MiB (took 184.88 ms)",
            "common_moe_cache_fit: MoE cache arguments, 12251 MiB of experts in the CPU:",
            "common_moe_cache_fit:   --moe-cache-mib        : 3175 (11098 free - 1322 model - 1640 context - 1492 compute - 3395 margin - 72, at most the 12647 MiB of host weights)",
            "load_tensors: offloaded 31/31 layers to GPU",
            "load_tensors:        CUDA0 model buffer size =  1322.64 MiB",
            "load_tensors:    CUDA_Host model buffer size = 12647.26 MiB",
            "llama_context:  CUDA_Host  output buffer size =     1.00 MiB",
            "llama_kv_cache:      CUDA0 KV buffer size =   640.00 MiB",
            "llama_kv_cache:      CUDA0 KV buffer size =  1000.00 MiB",
            "impl:      CUDA0 MoE cache size =  3174.48 MiB for 12251.26 MiB of host experts, 0% of the misses on the CPU",
            "sched_reserve: CUDA0 compute buffer = 1360.48 MiB, the small ubatches need 10.58 MiB + 2.65 MiB margin",
            "warmup: populated 994/1415 MoE cache slots, 3.10 GiB in 0.15 s",
            "sched_reserve:      CUDA0 compute buffer size =  1360.48 MiB",
            "sched_reserve:  CUDA_Host compute buffer size =   516.22 MiB",
            "mtmd_context:      CUDA0 compute buffer size =   175.76 MiB",
            "mtmd_context:        CPU compute buffer size =     7.64 MiB",
            "reserve_output:      CUDA0 output buffer size =    11.00 MiB",
        ] {
            log.line(line);
        }
        let whole = |bytes: u64| (bytes as f64 / MIB as f64).round();
        let Taken { card, ram, eyes, copies, .. } = log.taken;
        assert_eq!((whole(card), whole(eyes), whole(copies)), (7_509.0, 2_379.0, 3_174.0), "the card held 8,847 more");
        assert_eq!(whole(ram), 13_164.0, "and in RAM all of them stay");
    }

    #[test]
    fn numbers_of_windows() {
        let explain = |log: &str, code: i32| super::explain(Runs::Llama, log, Some(code));
        assert!(explain("", 0xC000_0135_u32 as i32).contains(RUNTIME));
        assert!(explain(" \n", 7).contains("without a word (code 7)"));
        assert!(explain("llama_x: error: no luck", 1).contains("no luck"));
        assert!(explain("error while handling argument \"--foo\": x", 1).contains("additional options"));
    }

    #[test]
    fn what_mlx_says_in_the_words_of_the_app() {
        for (line, words) in [
            ("error: ValueError: Model type tomorrow not supported.", "newer than the MLX"),
            (
                "error: RuntimeError: [METAL] Command buffer execution failed: Insufficient Memory (00000008:kIOGPUCommandBufferCallbackErrorOutOfMemory)",
                "not enough memory",
            ),
            (
                "error: RuntimeError: [metal::malloc] Attempting to allocate 9 bytes which is greater than the maximum allowed buffer size of 8 bytes.",
                "not enough memory",
            ),
            (
                "error: RuntimeError: [load_safetensors] Invalid json header length model.safetensors",
                "download it again",
            ),
            (
                "error: ValueError: The repository contains custom code. Please pass the argument `trust_remote_code=True`",
                "programs of strangers",
            ),
            ("error: KeyError: 'x'", "MLX ended by itself"),
        ] {
            let why = explain(Runs::Mlx, line, Some(1));
            assert!(why.contains(words), "{line}: {why}");
        }
    }

    #[test]
    fn what_openvino_says_in_the_words_of_the_app() {
        // 2026.5.1 on a PC of GitHub, 2026-12-28.
        let log = |reason: &str| {
            format!(
                "[2026-12-28 04:48:56.903][5804][serving][error][servable_initializer.cpp:299] Error during llm node initialization for models_path: D:/x exception: Exception from src\\inference\\src\\cpp\\core.cpp:84:\n{reason}\n\n\n[2026-12-28 04:48:56.903][5240][modelmanager][error][modelmanager.cpp:277] Couldn't start model manager\nPython version:\n3.14.10"
            )
        };
        for (reason, words) in [
            (
                "Check 'is_valid_weights_range(m_weights_provider->size(), offset, size)' failed at src\\core\\x.cpp:900:\nIncorrect weights in bin file!",
                "download it again",
            ),
            (
                "Check 'res.status == pugi::status_ok' failed at src\\frontends\\ir\\src\\input_model.cpp:218:\nError parsing start element tag at offset 49999",
                "download it again",
            ),
            (
                "Exception from src\\inference\\src\\dev\\plugin.cpp:112:\nCheck '!m_device_map.empty()' failed at src\\plugins\\intel_gpu\\src\\plugin\\plugin.cpp:652:\n[GPU] Can't get PERFORMANCE_HINT property as no supported devices found or an error happened during devices query.",
                "OpenVINO could not start the model: [GPU] Can't get",
            ),
            ("Unsupported 'tomorrow' VLM model type", "newer than the OpenVINO"),
            ("bad allocation", "not enough memory"),
            ("", "OpenVINO ended by itself"),
        ] {
            let why = explain(Runs::OpenVino, &log(reason), Some(1));
            assert!(why.contains(words), "{reason}: {why}");
        }
    }
}
