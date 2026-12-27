//! Everything the user can change. Each value has a default, and one that makes no sense is refused with a reason.

use crate::local_models::{FASTEST, SLOWEST};
use crate::media::Side;
use domain::cost::CostPolicy;
use domain::task::{Mode, TaskKind};
use film::ffmpeg::Quality;
use providers::profile::is_own_pc;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use store::{Db, Error, Result};

/// How much each side of a route counts when routes are compared. They need not add up to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Weights {
    pub capability: f64,
    pub quota: f64,
    pub reliability: f64,
    pub speed: f64,
    pub context: f64,
}

impl Weights {
    const fn new(capability: f64, quota: f64, reliability: f64, speed: f64, context: f64) -> Self {
        Self { capability, quota, reliability, speed, context }
    }
    pub fn total(&self) -> f64 {
        self.capability + self.quota + self.reliability + self.speed + self.context
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routing {
    pub weights: BTreeMap<String, Weights>,
    /// The last part of a scarce, strong model's allowance that only hard tasks may use.
    pub reserve: f64,
    /// How many measured results weigh as much as the starting guess about a model.
    pub guess_weight: f64,
    pub max_attempts: u32,
    /// How long a request may wait for a short limit to pass before it gives up.
    pub max_wait_seconds: u32,
    /// Providers the user would rather have, best first. A nudge, not an order.
    pub prefer: Vec<String>,
    /// Model lines, families or providers the router leaves alone.
    pub avoid: Vec<String>,
    /// The user's own marks from 0 to 1: family, then the kind of task or "all".
    pub ratings: BTreeMap<String, BTreeMap<String, f64>>,
    /// Requests at the same time to one account where the provider names no number.
    pub per_account: u32,
    /// When models on the user's own computers are taken: "last" (no free cloud model can take it now), "mixed" (the best
    /// of all), "first", or "never" (only when somebody picks one).
    pub own_computers: String,
}

impl Default for Routing {
    fn default() -> Self {
        let weights = [
            (Mode::Instant, Weights::new(0.25, 0.25, 0.15, 0.30, 0.05)),
            (Mode::Smart, Weights::new(0.40, 0.25, 0.15, 0.10, 0.10)),
            (Mode::Coding, Weights::new(0.50, 0.20, 0.15, 0.05, 0.10)),
            (Mode::DeepWork, Weights::new(0.50, 0.20, 0.18, 0.02, 0.10)),
            (Mode::Consensus, Weights::new(0.50, 0.20, 0.18, 0.02, 0.10)),
        ];
        Self {
            weights: weights.into_iter().map(|(m, w)| (m.as_str().to_string(), w)).collect(),
            reserve: 0.25,
            guess_weight: 8.0,
            max_attempts: 4,
            max_wait_seconds: 75,
            prefer: vec![],
            avoid: vec![],
            ratings: BTreeMap::new(),
            per_account: 3,
            own_computers: "last".into(),
        }
    }
}

impl Routing {
    pub fn weights(&self, mode: Mode) -> Weights {
        self.weights.get(mode.as_str()).copied().unwrap_or(Weights::new(0.40, 0.25, 0.15, 0.10, 0.10))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub first_answer_seconds: u32,
    pub silence_seconds: u32,
    /// How often the model lists are read again.
    pub refresh_hours: u32,
}

impl Default for Network {
    fn default() -> Self {
        Self { first_answer_seconds: 150, silence_seconds: 150, refresh_hours: 6 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agents {
    pub workers: u32,
    pub per_project: u32,
    pub depth: u32,
    pub children: u32,
    pub model_calls: u32,
    pub tool_calls: u32,
    pub task_minutes: u32,
    pub run_minutes: u32,
    /// How many different models give an independent answer in Consensus.
    pub voices: u32,
    /// Times a task is done again when the check finds something wrong.
    pub repairs: u32,
    /// Show the plan and wait for a yes before the agents start.
    pub approve_plan: bool,
    /// Agents work in a copy of the project, and all changes are shown together at the end.
    pub copies: bool,
    /// The most requests and tokens for one run. 0: no limit besides the free allowances.
    pub run_requests: u32,
    pub run_tokens: u32,
    /// A run that had to stop for lack of allowance goes on by itself when it is back.
    pub go_on: bool,
    /// A model that stops while its own plan still has open steps is asked once to go on, or to say why not.
    pub keep_going: bool,
}

impl Default for Agents {
    fn default() -> Self {
        Self {
            workers: 4,
            per_project: 4,
            depth: 2,
            children: 8,
            model_calls: 15,
            tool_calls: 20,
            task_minutes: 15,
            run_minutes: 120,
            voices: 3,
            repairs: 2,
            approve_plan: false,
            copies: true,
            run_requests: 80,
            run_tokens: 0,
            go_on: true,
            keep_going: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Context {
    /// The part of a model's window that the conversation may fill.
    pub fill: f64,
    /// Tokens kept free for the answer.
    pub answer_tokens: u32,
    /// The oldest messages are summed up once the conversation is longer than this many tokens.
    pub summarize_above: u32,
    /// Files and notes that fit the question are added on their own.
    pub retrieve: bool,
    pub retrieve_tokens: u32,
    /// For a model on the user's own computers nothing changes in what it has read, as long as there is room. So it only
    /// has to read what is new.
    pub read_once: bool,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            fill: 0.7,
            answer_tokens: 4_096,
            summarize_above: 60_000,
            retrieve: true,
            retrieve_tokens: 6_000,
            read_once: true,
        }
    }
}

/// What the app keeps for later conversations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brain {
    /// What the app learns from by itself: "all" conversations, "jobs" (only work with tools and in projects), or "off".
    pub learn: String,
    /// What waits for a yes: "outside" (whatever comes from chats with web pages, attached files, tool servers or a
    /// messenger), or "all".
    pub ask: String,
    /// The most tokens of notes that go along with a question.
    pub tokens: u32,
    /// Notes are also found by what they mean, as soon as the small model for it is here.
    pub meaning: bool,
}

impl Default for Brain {
    fn default() -> Self {
        Self { learn: "all".into(), ask: "outside".into(), tokens: 800, meaning: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skills {
    /// The user's own ones that are switched off, by name.
    pub off: Vec<String>,
    /// The most tokens that go along to tell models which skills there are.
    pub tokens: u32,
}

impl Default for Skills {
    fn default() -> Self {
        Self { off: vec![], tokens: 1_500 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tools {
    pub command_seconds: u32,
    pub output_kb: u32,
    /// Hosts a web tool may open without asking. "*.example.com" covers every name below it.
    pub hosts: Vec<String>,
    /// Address of a SearXNG server for web search. Empty: there is none.
    pub search_url: String,
    /// Who is asked first when both are set up: "tavily" or "own", the server above. The other one helps out.
    pub search_first: String,
    /// The program agents use as their browser. Empty: Edge, Chrome or a similar one, whichever is found first.
    pub browser: String,
    /// The page beside the chat is loaded again when an agent has changed files.
    pub live_reload: bool,
    /// Looks at the files of a project before and after a program runs there, so that its changes can be taken back, too.
    pub watch_files: bool,
    /// Tools that are switched off everywhere.
    pub off: Vec<String>,
    /// Agents may ask for administrator rights by themselves. Off: only the user switches them on in a chat.
    pub admin_ask: bool,
    /// After so many minutes without use they end. 0: only when they are switched off, or with the app.
    pub admin_minutes: u32,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            command_seconds: 120,
            output_kb: 24,
            hosts: vec![],
            search_url: String::new(),
            search_first: "tavily".into(),
            browser: String::new(),
            live_reload: true,
            watch_files: true,
            off: vec![],
            admin_ask: true,
            admin_minutes: 60,
        }
    }
}

/// The tests that find out what a model can do. They have a budget of their own, so that they never take what the user needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bench {
    /// The most requests to one account within 24 hours.
    pub requests_a_day: u32,
    /// The part of every daily, weekly or monthly allowance that tests leave alone.
    pub leave: f64,
    /// How long a test may wait for a limit per minute to pass.
    pub wait_seconds: u32,
    /// New free models are tested by themselves while nothing else is going on.
    pub automatic: bool,
}

impl Default for Bench {
    fn default() -> Self {
        Self { requests_a_day: 40, leave: 0.5, wait_seconds: 90, automatic: false }
    }
}

/// Models that run on this computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Local {
    /// Where the files of the models are. Empty: in the app's own folder.
    pub folder: String,
    /// Which llama.cpp runs them: "auto", or the id of a build in config/llama.toml.
    pub build: String,
    /// Minutes without work until a model leaves the memory. 0: never.
    pub idle_minutes: u32,
    /// The most time Optimize takes for one model.
    pub optimize_minutes: u32,
}

impl Default for Local {
    fn default() -> Self {
        Self { folder: String::new(), build: "auto".into(), idle_minutes: 10, optimize_minutes: 10 }
    }
}

/// Pictures, videos, music and sounds that are made on this computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    /// Which build of the program for pictures and videos runs: "auto", or the id of one in config/media.toml.
    pub pictures: String,
    /// The same for music and sounds, and for cutting videos.
    pub sounds: String,
    pub films: String,
    /// The model that makes a "picture", a "video", "music" or a "sound", by its id. Left out: the first one that is here.
    pub models: BTreeMap<String, String>,
    /// Where the user's own ComfyUI listens: on this computer, or on another one in the same network.
    pub comfy: String,
}

impl Default for Media {
    fn default() -> Self {
        let auto = || String::from("auto");
        Self {
            pictures: auto(),
            sounds: auto(),
            films: auto(),
            models: BTreeMap::new(),
            comfy: local::comfy::USUAL.into(),
        }
    }
}

impl Media {
    pub fn build(&self, side: Side) -> &str {
        match side {
            Side::Pictures => &self.pictures,
            Side::Sounds => &self.sounds,
            Side::Films => &self.films,
        }
    }
    pub fn choose(&mut self, side: Side, build: String) {
        match side {
            Side::Pictures => self.pictures = build,
            Side::Sounds => self.sounds = build,
            Side::Films => self.films = build,
        }
    }
}

/// Speaking and listening in the chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    /// The model that writes down what is said, and the one that reads aloud, by their ids in config/voice.toml. Empty: the
    /// one that is here.
    pub listens: String,
    pub reads: String,
    /// The language that is spoken, as a code such as "ms". Empty: the model finds it out.
    pub language: String,
    /// The voice that reads. Empty: the first one of the model.
    pub speaker: String,
    pub speed: f64,
    /// When answers are read aloud: "speaking" (while the microphone is on), "always" or "never".
    pub aloud: String,
    /// The name of the microphone. Empty: the one that Windows uses.
    pub microphone: String,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            listens: String::new(),
            reads: String::new(),
            language: String::new(),
            speaker: String::new(),
            speed: 1.0,
            aloud: "speaking".into(),
            microphone: String::new(),
        }
    }
}

/// The app from elsewhere: through a bot, or on another device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Away {
    /// Projects that chats with a bot may work in. Telegram and Discord can read those chats, so at first there are none.
    pub projects: Vec<String>,
    /// The mode of a chat that begins there. None: the same as in the app.
    pub mode: Option<Mode>,
    /// The name of the model stands below each answer.
    pub show_model: bool,
    /// The app itself is there for the user's other devices, through Tailscale.
    pub remote: bool,
    /// The port of its address there.
    pub port: u16,
    /// This computer does not fall asleep as long as somebody can come in from elsewhere.
    pub awake: bool,
}

impl Default for Away {
    fn default() -> Self {
        Self { projects: vec![], mode: None, show_model: true, remote: false, port: 7443, awake: false }
    }
}

/// The user's own computers together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pcs {
    /// This one runs models for another one.
    pub help: bool,
    /// What it is called on the others. Empty: as Windows calls it.
    pub name: String,
    /// The port where it is called.
    pub port: u16,
    /// It does not fall asleep as long as the main one is connected.
    pub awake: bool,
    /// Who does what: a kind of work, and the computer or the model on one that gets it. What is not in here goes
    /// wherever it is done best.
    pub work: BTreeMap<String, String>,
}

impl Default for Pcs {
    fn default() -> Self {
        Self { help: false, name: String::new(), port: link::PORT, awake: true, work: BTreeMap::new() }
    }
}

impl Pcs {
    /// Small work in between: summaries of what is too long to be read whole.
    pub const SMALL: &str = "small";
    pub const LISTEN: &str = "listen";
    pub const READ: &str = "read";
    /// Turning texts into numbers, so that they are found by their meaning.
    pub const FIND: &str = "find";
}

/// Cutting videos: what the user took last, so that nobody has to say it again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Films {
    /// Where finished videos go. "": into the project of the chat, or to the user's other videos.
    pub folder: String,
    pub quality: Quality,
    /// The language that is spoken in them, such as "en" or "ms". "": nobody has said it yet.
    pub language: String,
}

/// Chat websites that the user works with by hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ByHand {
    /// Websites that are not offered.
    pub off: Vec<String>,
    /// How many tokens of a conversation a chat there holds, where the user knows it better than the list of the app.
    pub holds: BTreeMap<String, u32>,
    /// Once a chat there would be so full, a new one is begun with everything that matters.
    pub full: f64,
    /// So many hours a question waits until it is given up.
    pub hours: u32,
}

impl Default for ByHand {
    fn default() -> Self {
        Self { off: vec![], holds: BTreeMap::new(), full: 0.8, hours: 24 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Api {
    pub on: bool,
    pub port: u16,
    /// Also for other computers on the same network. They need a key as well.
    pub network: bool,
    pub requests_per_minute: u32,
}

impl Default for Api {
    fn default() -> Self {
        Self { on: false, port: 8080, network: false, requests_per_minute: 60 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// "system", "light" or "dark".
    pub theme: String,
    pub accent: String,
    pub text_size: u32,
    /// "comfortable" or "compact".
    pub density: String,
    pub reduce_motion: bool,
    pub send_with: String,
    pub show_thinking: bool,
    pub start_mode: Mode,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            accent: String::new(),
            text_size: 15,
            density: "comfortable".into(),
            reduce_motion: false,
            send_with: "enter".into(),
            show_thinking: true,
            start_mode: Mode::Smart,
        }
    }
}

/// The desktop app's own window. A browser has no use for these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    /// The app goes on without its window when that is closed. An icon beside the clock brings it back.
    pub stay: bool,
    /// Blinks in the taskbar when something is done or has a question and the user is in another window.
    pub call: bool,
    /// Starts together with the system, in the background.
    pub autostart: bool,
    /// The command line can be called by its name in every terminal.
    pub terminal: bool,
    /// Once a day the app asks whether there is a new version of it. Nothing is installed without a click.
    pub look_for_updates: bool,
    /// The computer does not fall asleep while the app is at work.
    pub awake: bool,
}

impl Default for Desktop {
    fn default() -> Self {
        Self { stay: false, call: true, autostart: false, terminal: false, look_for_updates: true, awake: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    /// The practice provider answers. Switched off by itself when the first real account works.
    pub practice: bool,
    /// Conversations nobody used for so many days are deleted, unless they are pinned. 0: never.
    pub keep_chat_days: u32,
    /// Days the details of finished runs are kept. 0: for good.
    pub keep_run_days: u32,
    pub keep_log_days: u32,
    /// The least important thing the log still says: "error", "warn", "info" or "debug".
    pub log_level: String,
    /// The log also has the words of questions and answers. Only for finding a fault.
    pub log_words: bool,
    /// Extra instructions for every conversation.
    pub instructions: String,
    /// Days between two copies of everything that the app makes by itself. 0: none.
    pub backup_every_days: u32,
    /// How many of those are kept. Copies the user made stay until the user deletes them.
    pub keep_backups: u32,
    /// Where copies go. Empty: into the app's own folder.
    pub backup_folder: String,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            practice: true,
            keep_chat_days: 0,
            keep_run_days: 90,
            keep_log_days: 14,
            log_level: "info".into(),
            log_words: false,
            instructions: String::new(),
            backup_every_days: 7,
            keep_backups: 5,
            backup_folder: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub cost: CostPolicy,
    pub routing: Routing,
    pub network: Network,
    pub agents: Agents,
    pub context: Context,
    pub brain: Brain,
    pub skills: Skills,
    pub tools: Tools,
    pub bench: Bench,
    pub local: Local,
    pub media: Media,
    pub films: Films,
    pub voice: Voice,
    pub away: Away,
    pub pcs: Pcs,
    pub by_hand: ByHand,
    pub api: Api,
    pub look: Look,
    pub desktop: Desktop,
    pub data: Data,
}

impl Settings {
    /// The first thing that is wrong, in words a person can act on.
    pub fn check(&self) -> std::result::Result<(), String> {
        let within = |name: &str, value: f64, low: f64, high: f64| {
            if value.is_finite() && (low..=high).contains(&value) {
                Ok(())
            } else {
                Err(format!("{name} must be between {low} and {high}."))
            }
        };
        for (mode, w) in &self.routing.weights {
            for value in [w.capability, w.quota, w.reliability, w.speed, w.context] {
                within(&format!("The router weights for \"{mode}\""), value, 0.0, 10.0)?;
            }
            if w.total() <= 0.0 {
                return Err(format!("At least one router weight for \"{mode}\" must be above zero."));
            }
        }
        for (family, marks) in &self.routing.ratings {
            for mark in marks.values() {
                within(&format!("Your rating of {family}"), *mark, 0.0, 1.0)?;
            }
        }
        within("The reserve", self.routing.reserve, 0.0, 0.9)?;
        self.films.quality.check()?;
        within("The weight of the starting guess", self.routing.guess_weight, 0.0, 1000.0)?;
        within("Attempts", self.routing.max_attempts as f64, 1.0, 10.0)?;
        within("The longest wait", self.routing.max_wait_seconds as f64, 0.0, 3600.0)?;
        within("Requests at the same time to one account", self.routing.per_account as f64, 1.0, 32.0)?;
        if !matches!(self.routing.own_computers.as_str(), "last" | "mixed" | "first" | "never") {
            return Err("Models on your own computers come \"last\", \"mixed\", \"first\" or \"never\".".into());
        }
        within("The time until the first answer", self.network.first_answer_seconds as f64, 5.0, 1800.0)?;
        within("The longest silence", self.network.silence_seconds as f64, 5.0, 1800.0)?;
        within("Hours between two looks at the model lists", self.network.refresh_hours as f64, 1.0, 168.0)?;
        within("Workers", self.agents.workers as f64, 1.0, 32.0)?;
        within("Workers for one project", self.agents.per_project as f64, 1.0, 32.0)?;
        within("The depth of delegation", self.agents.depth as f64, 0.0, 4.0)?;
        within("Tasks in one run", self.agents.children as f64, 1.0, 64.0)?;
        within("Model calls for one task", self.agents.model_calls as f64, 1.0, 200.0)?;
        within("Tool calls for one task", self.agents.tool_calls as f64, 0.0, 500.0)?;
        within("Minutes for one task", self.agents.task_minutes as f64, 1.0, 1440.0)?;
        within("Minutes for one run", self.agents.run_minutes as f64, 1.0, 10080.0)?;
        within("Voices", self.agents.voices as f64, 2.0, 5.0)?;
        within("Repairs", self.agents.repairs as f64, 0.0, 10.0)?;
        within("Requests for one run", self.agents.run_requests as f64, 0.0, 10_000.0)?;
        within("The part of the window", self.context.fill, 0.1, 0.95)?;
        within("Tokens for the answer", self.context.answer_tokens as f64, 256.0, 1_000_000.0)?;
        if !matches!(self.brain.learn.as_str(), "all" | "jobs" | "off") {
            return Err("The app learns from \"all\" conversations, only from \"jobs\", or it is \"off\".".into());
        }
        if !matches!(self.brain.ask.as_str(), "outside" | "all") {
            return Err("What waits for your yes is what comes from \"outside\", or \"all\".".into());
        }
        within("Tokens for notes", self.brain.tokens as f64, 0.0, 20_000.0)?;
        within("Tokens for the list of skills", self.skills.tokens as f64, 0.0, 20_000.0)?;
        within("Seconds for one command", self.tools.command_seconds as f64, 1.0, 3600.0)?;
        within("Kilobytes of tool output", self.tools.output_kb as f64, 4.0, 1024.0)?;
        within("Minutes until administrator rights end", self.tools.admin_minutes as f64, 0.0, 1440.0)?;
        within("Requests a day for tests", self.bench.requests_a_day as f64, 0.0, 100_000.0)?;
        within("What tests leave of an allowance", self.bench.leave, 0.0, 1.0)?;
        within("The longest wait of a test", self.bench.wait_seconds as f64, 0.0, 3600.0)?;
        within("Minutes until a model leaves the memory", self.local.idle_minutes as f64, 0.0, 1440.0)?;
        within("Minutes for Optimize", self.local.optimize_minutes as f64, 2.0, 120.0)?;
        if !self.local.folder.is_empty() && !std::path::Path::new(&self.local.folder).is_absolute() {
            return Err("The folder for models is written in full, like D:\\Models.".into());
        }
        within("The speed of the voice", self.voice.speed, SLOWEST, FASTEST)?;
        if !matches!(self.voice.aloud.as_str(), "speaking" | "always" | "never") {
            return Err("Answers are read aloud while you are \"speaking\", \"always\" or \"never\".".into());
        }
        within("The port for your other devices", self.away.port as f64, 1024.0, 65535.0)?;
        if matches!(self.away.port, 8443 | 10_000) {
            return Err(
                "The ports 8443 and 10000 can be opened to the whole internet with Tailscale. Choose another one."
                    .into(),
            );
        }
        within("The port of this computer for your other PCs", self.pcs.port as f64, 1024.0, 65535.0)?;
        if self.pcs.name.chars().count() > 60 || self.pcs.name.contains(char::is_control) {
            return Err("The name of this computer may have up to 60 letters.".into());
        }
        for (work, who) in &self.pcs.work {
            let known = TaskKind::ALL.iter().any(|k| k.as_str() == work);
            if !known && ![Pcs::SMALL, Pcs::LISTEN, Pcs::READ, Pcs::FIND].contains(&work.as_str()) {
                return Err(format!("There is no kind of work called \"{work}\"."));
            }
            if !is_own_pc(who.split(':').next().unwrap_or_default()) {
                return Err("Work can only be given to one of your own PCs.".into());
            }
        }
        for holds in self.by_hand.holds.values() {
            within("The tokens that a chat on a website holds", *holds as f64, 2_000.0, 2_000_000.0)?;
        }
        within("How full a chat on a website may get", self.by_hand.full, 0.3, 0.95)?;
        within("The hours that a question waits for you", self.by_hand.hours as f64, 1.0, 720.0)?;
        within("The port", self.api.port as f64, 1024.0, 65535.0)?;
        within("Requests a minute for the local API", self.api.requests_per_minute as f64, 1.0, 10_000.0)?;
        within("The text size", self.look.text_size as f64, 11.0, 24.0)?;
        within("Days between two backups", self.data.backup_every_days as f64, 0.0, 365.0)?;
        within("Backups to keep", self.data.keep_backups as f64, 1.0, 100.0)?;
        if !self.data.backup_folder.is_empty() && !std::path::Path::new(&self.data.backup_folder).is_absolute() {
            return Err("The folder for backups is written in full, like D:\\Backups.".into());
        }
        if !matches!(self.look.theme.as_str(), "system" | "light" | "dark") {
            return Err("The theme is \"system\", \"light\" or \"dark\".".into());
        }
        let accent = self.look.accent.strip_prefix('#').unwrap_or("x");
        let is_colour = accent.len() == 6 && accent.bytes().all(|b| b.is_ascii_hexdigit());
        if !self.look.accent.is_empty() && !is_colour {
            return Err("The accent colour is written like #0c7c5d.".into());
        }
        if !matches!(self.data.log_level.as_str(), "error" | "warn" | "info" | "debug") {
            return Err("The log says \"error\", \"warn\", \"info\" or \"debug\".".into());
        }
        if !matches!(self.look.density.as_str(), "comfortable" | "compact") {
            return Err("The density is \"comfortable\" or \"compact\".".into());
        }
        if !matches!(self.look.send_with.as_str(), "enter" | "ctrl_enter") {
            return Err("Messages are sent with \"enter\" or with \"ctrl_enter\".".into());
        }
        if !self.tools.search_url.is_empty() && !self.tools.search_url.starts_with("http") {
            return Err("The address of the search server must start with http:// or https://.".into());
        }
        if !matches!(self.tools.search_first.as_str(), "tavily" | "own") {
            return Err("Searches start with \"tavily\" or with your \"own\" server.".into());
        }
        Ok(())
    }
}

/// The settings in force, shared by every part of the engine.
#[derive(Clone)]
pub struct Shared {
    db: Arc<Db>,
    now: Arc<RwLock<Arc<Settings>>>,
}

impl Shared {
    pub fn load(db: Arc<Db>) -> Result<Self> {
        // Settings that can no longer be read are set aside, never silently mixed with new ones.
        let settings = match db.setting::<Settings>("settings") {
            Ok(found) => found.unwrap_or_default(),
            Err(_) => {
                let old: Option<serde_json::Value> = db.setting("settings")?;
                db.set_setting("settings_unreadable", &old)?;
                Settings::default()
            }
        };
        Ok(Self { db, now: Arc::new(RwLock::new(Arc::new(settings))) })
    }
    pub fn get(&self) -> Arc<Settings> {
        self.now.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn set(&self, settings: Settings) -> Result<()> {
        settings.check().map_err(Error::Other)?;
        self.db.set_setting("settings", &settings)?;
        *self.now.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(settings);
        Ok(())
    }
    pub fn change(&self, change: impl FnOnce(&mut Settings)) -> Result<()> {
        let mut settings = (*self.get()).clone();
        change(&mut settings);
        self.set(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_allowed_and_survive_a_round_trip() {
        let settings = Settings::default();
        settings.check().unwrap();
        assert!(settings.cost.strict_free);
        let db = Arc::new(Db::memory().unwrap());
        let shared = Shared::load(db.clone()).unwrap();
        shared.change(|s| s.look.theme = "dark".into()).unwrap();
        let work = [("review", "pc_1"), ("small", "this-pc"), ("coding", "pc_1:small:q4_0"), ("listen", "pc_2")];
        shared.change(|s| s.pcs.work = work.map(|(a, b)| (a.into(), b.into())).into()).unwrap();
        assert_eq!(Shared::load(db).unwrap().get().look.theme, "dark");
    }

    #[test]
    fn nonsense_is_refused_and_changes_nothing() {
        let db = Arc::new(Db::memory().unwrap());
        let shared = Shared::load(db.clone()).unwrap();
        assert!(shared.change(|s| s.agents.workers = 0).unwrap_err().to_string().contains("Workers"));
        assert!(shared.change(|s| s.routing.reserve = f64::NAN).is_err());
        assert!(shared.change(|s| s.api.port = 80).is_err());
        assert!(shared.change(|s| s.look.accent = "#12345\"".into()).is_err());
        assert!(shared.change(|s| s.look.density = "huge".into()).is_err());
        assert!(shared.change(|s| s.routing.own_computers = "often".into()).is_err());
        assert!(shared.change(|s| s.local.folder = "Models".into()).is_err());
        assert!(shared.change(|s| s.voice.speed = 9.0).is_err());
        assert!(shared.change(|s| s.voice.aloud = "loudly".into()).is_err());
        assert!(shared.change(|s| s.by_hand.holds = [("kimi".into(), 100)].into()).is_err());
        assert!(shared.change(|s| s.by_hand.full = 1.0).is_err());
        assert!(shared.change(|s| s.by_hand.hours = 0).is_err());
        let give = |work: &str, who: &str| shared.change(|s| s.pcs.work = [(work.into(), who.into())].into());
        assert!(give("review", "groq").is_err() && give("cooking", "this-pc").is_err() && give("review", "").is_err());
        assert!(shared.change(|s| s.pcs.name = "x".repeat(61)).is_err());
        assert_eq!(*shared.get(), Settings::default());
    }

    #[test]
    fn missing_and_unreadable_settings_fall_back_to_the_defaults() {
        let db = Arc::new(Db::memory().unwrap());
        db.set_setting("settings", &serde_json::json!({ "agents": { "workers": 2 }, "something_new": 1 })).unwrap();
        let settings = Shared::load(db.clone()).unwrap().get();
        assert_eq!((settings.agents.workers, settings.agents.children), (2, 8));
        db.set_setting("settings", &serde_json::json!({ "agents": "broken" })).unwrap();
        assert_eq!(*Shared::load(db.clone()).unwrap().get(), Settings::default());
        assert!(db.setting::<serde_json::Value>("settings_unreadable").unwrap().is_some());
    }
}
