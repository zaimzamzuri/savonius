//! The models on this computer. Each one runs in a llama-server of its own, or in one of the programs beside it, which is started when
//! somebody asks the model something. It ends when nobody needed it for a while, or when another model needs the room.

mod files;
mod lend;
mod meaning;
mod optimize;
#[cfg(test)]
mod real;
mod small;
mod strata_models;
#[cfg(test)]
pub(crate) mod tests;
mod view;
mod voice;

pub use files::Wish;
pub(crate) use files::{Progress, Work};
pub use local::program::Runs;
pub use local::small::Does;
pub use local::tune::Goal;
pub use local::tuning::Tuning;
#[cfg(test)]
pub(crate) use meaning::tests as finding;
pub(crate) use voice::{FASTEST, SLOWEST};

use crate::hub::Hub;
use crate::registry::{Home, Registry, THIS_PC};
use crate::settings::Shared;
use domain::caps::{Capabilities, Modality};
use domain::clock::SharedClock;
use domain::error::{ErrorKind, ProviderError};
use domain::redact::Redactor;
use files::Active;
use local::advice::Pick;
use local::fetch::Fetch;
use local::fit::{self, Need, Start};
use local::huggingface::HuggingFace;
use local::library::{self, Library, Model, below};
use local::machine::Machine;
use local::media::Workshop;
use local::program::Builds;
use local::server::{self, Abilities, Program, Running, Taken};
use local::size_words;
use local::small::SmallModel;
use local::strata::{self, Strata};
use local::tune::Outcome;
use local::whole::Other;
use local::{betelgeuse, mlx, openvino, tuning};
use optimize::Optimizing;
use providers::profile::ListedModel;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use small::Helper;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use store::{Db, params};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, TryAcquireError};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// The page may show numbers about free memory that are this old. Before a model is loaded they are always read anew.
const FRESH: Duration = Duration::from_secs(4);
/// It takes a moment until Windows counts the memory of a program that has ended as free.
const SETTLES: Duration = Duration::from_secs(3);
/// One question loads a model no more often than this. One that always ends again would keep the computer busy for nothing.
const LOADS: u32 = 4;
/// Making a model ready for the graphics part of a computer, or measuring what is quickest there, can take minutes the first
/// time. After that it is kept.
const FIRST_TIME: Duration = Duration::from_secs(180);

/// The settings that say which of the programs are there.
pub(crate) fn engine_setting(runs: Runs) -> &'static str {
    match runs {
        Runs::Llama => "llama",
        Runs::Mlx => "mlx",
        Runs::OpenVino => "openvino",
        Runs::Strata => "strata",
        Runs::Betelgeuse => "betelgeuse",
    }
}

/// These have no Optimize and take everything into one place, so what a conversation remembers goes by the room there.
fn goes_by_room(runs: Runs) -> bool {
    [Runs::Mlx, Runs::OpenVino].contains(&runs)
}

/// The computer as the program of a model sees it.
fn seen_by(runs: Runs, tuning: &Tuning, machine: &Machine) -> Machine {
    if runs == Runs::OpenVino { openvino::seen(machine, tuning) } else { machine.clone() }
}

/// What tests put in the place of the real thing.
#[derive(Clone, Default)]
pub struct StandIn {
    /// Runs instead of llama.cpp.
    pub program: Option<Program>,
    /// What this computer has when so many models are in memory.
    pub machine: Option<Arc<dyn Fn(usize) -> Machine + Send + Sync>>,
    /// Where models come from instead of Hugging Face.
    pub home: Option<String>,
    /// The llama.cpp that has to be installed first. None: the program above is simply there.
    pub builds: Option<Builds>,
    /// The same for MLX or OpenVINO, and the program that runs instead of it. None: this computer can have neither.
    pub other: Option<(Other, Program)>,
    /// The same for Strata: what there is of it, its server, and its setup.
    pub strata: Option<(Strata, Program, Program)>,
    /// And for Betelgeuse.
    pub betelgeuse: Option<(Builds, Program)>,
    /// Smaller files in the place of the small models that listen, speak and find.
    pub small: Option<Vec<SmallModel>>,
    /// The same for what makes pictures and sounds, and the program that runs instead of both of theirs.
    pub workshop: Option<(Workshop, Program)>,
    /// Gives a helper with administrator rights without asking anybody.
    pub admin: Option<crate::admin::Start>,
    /// Where bots are instead of Telegram and Discord.
    pub bots: Option<crate::away::Addresses>,
    /// Runs instead of the command of Tailscale.
    pub tailscale: Option<Program>,
    /// The user's other computers, all of them on this one.
    pub pcs: Option<crate::pcs::Nearby>,
}

/// Hears what is done before a model can answer.
type Told<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// How a model ran the last time.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ran {
    pub tuning: Tuning,
    pub taken: Taken,
    /// Seconds until it was ready.
    pub loading: f64,
    /// The llama.cpp it ran with.
    pub engine: String,
}

/// What is remembered about a model.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Kept {
    pub tuning: Tuning,
    pub abilities: Option<Abilities>,
    pub ran: Option<Ran>,
    pub outcome: Option<Outcome>,
    /// The computer and the llama.cpp for which Optimize found the settings.
    pub tuned_for: Option<String>,
    pub tuned_at: Option<i64>,
    pub used_at: Option<i64>,
}

impl Kept {
    /// The last start, if it was one with the settings of now.
    fn ran_so(&self) -> Option<&Ran> {
        self.ran.as_ref().filter(|r| r.tuning == self.tuning)
    }
    fn able(&self) -> Option<&Abilities> {
        self.abilities.as_ref().filter(|_| self.ran_so().is_some())
    }
    /// What it starts with. Nothing finds better settings for MLX and OpenVINO, so what nobody chose there goes by the size of
    /// the computer.
    fn settings(&self, model: &Model, machine: &Machine) -> Tuning {
        if !goes_by_room(model.runs) {
            return self.tuning.clone();
        }
        let machine = seen_by(model.runs, &self.tuning, machine);
        fit::with_room(&model.facts, &self.tuning, |need| fit::holds(need, &machine))
    }
    fn need(&self, model: &Model, settings: &Tuning) -> Need {
        let beside = model.beside(settings);
        let estimate = fit::need(&model.facts, settings, beside);
        // MLX takes the memory for a conversation only when it is written, so what it had says little about what it may need.
        // OpenVINO and Strata do not say what they have taken.
        if model.runs != Runs::Llama {
            return estimate;
        }
        self.ran_so().map_or(estimate, |r| fit::known(r.taken, model.facts.resident() + beside, estimate))
    }
}

/// One of the programs, installed.
#[derive(Clone)]
struct Engine {
    program: Program,
    build: String,
    name: String,
    /// It works on a graphics card.
    card: bool,
    devices: Vec<String>,
    /// Version and build, for what depends on them.
    mark: String,
}

#[derive(Clone, Default)]
enum Standing {
    #[default]
    Missing,
    /// It belongs to an earlier version of this app.
    Old(String),
    Ready(Engine),
}

/// One of the programs that run models, and how it stands.
#[derive(Default)]
struct Motor {
    standing: Standing,
    /// It is being installed.
    work: Option<Work>,
    problem: Option<String>,
}

impl Motor {
    fn is_ready(&self) -> bool {
        matches!(self.standing, Standing::Ready(_))
    }
}

/// A model that is in memory.
struct Loaded {
    id: String,
    title: String,
    /// What it was started with.
    settings: Tuning,
    running: Running,
    /// One for each answer it can write at the same time.
    turns: Arc<Semaphore>,
    at_once: u32,
    idle_minutes: Option<u32>,
    used_at: Mutex<Instant>,
}

impl Loaded {
    fn is_busy(&self) -> bool {
        self.turns.available_permits() < self.at_once as usize
    }
    fn used(&self) -> Instant {
        *lock(&self.used_at)
    }
}

/// A turn at a model that is in memory. The model stays there as long as this lives.
pub struct Ready {
    pub address: String,
    pub key: String,
    model: Arc<Loaded>,
    _turn: OwnedSemaphorePermit,
}

impl Ready {
    /// Waits until the model is gone, and says why.
    pub async fn end(&self) -> String {
        self.model.running.end().await.unwrap_or_else(|| "The model was stopped.".into())
    }
    /// Why the model is gone in the middle of an answer, if it is.
    pub async fn why_it_ended(&self) -> Option<String> {
        tokio::time::timeout(Duration::from_secs(2), self.model.running.end()).await.ok().flatten()
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        *lock(&self.model.used_at) = Instant::now();
    }
}

/// A model that is being loaded, or stands in line for it.
struct Coming {
    id: String,
    stop: CancellationToken,
    number: u64,
}

#[derive(Default)]
struct State {
    machine: Option<(Instant, Machine)>,
    /// In the order of `Runs`.
    motors: [Motor; 5],
    models: Vec<Model>,
    /// By the place of the model in the folder.
    kept: HashMap<String, Kept>,
    /// From here on by the id of the model.
    loaded: BTreeMap<String, Arc<Loaded>>,
    starting: Vec<Coming>,
    numbers: u64,
    leaving: Vec<String>,
    left_at: Option<Instant>,
    problems: HashMap<String, String>,
    /// OpenVINO could not start these on the graphics part, so until the app ends or they get other settings the processor
    /// works alone.
    plain: HashSet<String>,
    active: Option<Active>,
    optimizing: Option<Optimizing>,
    /// The small models whose files are here.
    small: HashSet<String>,
    /// Those that make pictures and sounds, if all of their files are here.
    makers: HashSet<String>,
    /// What has the room of the models for a while, like "the picture".
    lent: Option<String>,
    /// Those that are in memory, in the order of `Does`.
    helpers: [Option<Arc<Helper>>; 3],
}

impl State {
    fn motor(&self, runs: Runs) -> &Motor {
        &self.motors[runs as usize]
    }
    fn motor_mut(&mut self, runs: Runs) -> &mut Motor {
        &mut self.motors[runs as usize]
    }
    /// What the models that run here have taken of the graphics card.
    fn on_card(&self) -> u64 {
        let helpers = self.helpers.iter().flatten().map(|h| h.small.running.taken());
        self.loaded.values().map(|l| l.running.taken()).chain(helpers).map(|t| t.card + t.eyes).sum()
    }
}

/// What the rest of the app was told last.
#[derive(Default)]
struct Said {
    models: Vec<ListedModel>,
    home: Home,
}

pub struct LocalModels {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    redactor: Arc<Redactor>,
    hub: Arc<Hub>,
    registry: Arc<Registry>,
    /// The app's own folder.
    data: PathBuf,
    builds: Builds,
    /// The program beside llama.cpp: MLX on a Mac, OpenVINO on a PC with a chip by Intel. None: this computer can have neither.
    other: Option<Other>,
    /// None: only in tests, where a computer has neither of the two unless the test says so.
    strata: Option<Strata>,
    betelgeuse: Option<Builds>,
    picks: Vec<Pick>,
    small: Vec<SmallModel>,
    workshop: Workshop,
    fetch: Fetch,
    faces: HuggingFace,
    stand_in: StandIn,
    library: Library,
    state: Mutex<State>,
    said: Mutex<Said>,
    /// Held while something is written down about a model, so that the last word is also the last one in the books.
    books: Mutex<()>,
    /// Models are loaded one after the other, and none while Optimize measures one.
    gate: tokio::sync::Mutex<()>,
    /// Held while a small model is started, in the order of `Does`.
    wakes: [tokio::sync::Mutex<()>; 3],
    looking: tokio::sync::Mutex<()>,
    closed: CancellationToken,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stopped() -> Failure {
    Failure::new(FailureKind::Cancelled, "Stopped.")
}

fn faulty(e: store::Error) -> Failure {
    Failure::failed(e.to_string())
}

/// So long may it take until a model has answered for the first time: a slow drive reads about 50 MB a second.
fn patience(bytes: u64) -> Duration {
    Duration::from_secs((60 + bytes / 50_000_000).clamp(120, 900))
}

fn parsed<T: DeserializeOwned>(text: Option<String>) -> Option<T> {
    serde_json::from_str(&text?).ok()
}

fn remembered(db: &Db) -> store::Result<HashMap<String, Kept>> {
    db.read(|c| {
        let mut s = c.prepare(
            "SELECT path, tuning_json, abilities_json, ran_json, outcome_json, tuned_for, tuned_at, used_at FROM local_models",
        )?;
        let rows = s.query_map([], |r| {
            let kept = Kept {
                tuning: parsed(r.get(1)?).unwrap_or_default(),
                abilities: parsed(r.get(2)?),
                ran: parsed(r.get(3)?),
                outcome: parsed(r.get(4)?),
                tuned_for: r.get(5)?,
                tuned_at: r.get(6)?,
                used_at: r.get(7)?,
            };
            Ok((r.get::<_, String>(0)?, kept))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    })
}

impl LocalModels {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        settings: Shared,
        redactor: Arc<Redactor>,
        hub: Arc<Hub>,
        registry: Arc<Registry>,
        data: PathBuf,
        user_agent: &str,
        stand_in: StandIn,
    ) -> store::Result<Self> {
        let builds = match &stand_in.builds {
            Some(builds) => builds.clone(),
            None => Builds::own().map_err(store::Error::Other)?,
        };
        let other = match &stand_in {
            StandIn { other: Some((other, _)), .. } => Some(Ok(other.clone())),
            // What tests put in the place of this computer can have neither unless they say so.
            StandIn { program: Some(_), .. } => None,
            _ if cfg!(all(target_os = "macos", target_arch = "aarch64")) => Some(Other::mlx()),
            _ => local::machine::has_intel().then(Other::openvino),
        };
        let other = other.transpose().map_err(store::Error::Other)?;
        let (strata, betelgeuse) = match &stand_in {
            StandIn { program: None, strata: None, betelgeuse: None, .. } => (
                Some(Strata::own().map_err(store::Error::Other)?),
                Some(betelgeuse::own().map_err(store::Error::Other)?),
            ),
            of => (of.strata.as_ref().map(|(s, ..)| s.clone()), of.betelgeuse.as_ref().map(|(b, _)| b.clone())),
        };
        let mut fetch = Fetch::new(user_agent).map_err(store::Error::Other)?;
        let theirs = stand_in.other.is_some() || stand_in.strata.is_some() || stand_in.betelgeuse.is_some();
        if stand_in.home.is_some() || stand_in.builds.is_some() || theirs {
            fetch = fetch.hasty();
        }
        let faces = match &stand_in.home {
            Some(home) => HuggingFace::at(fetch.clone(), home),
            None => HuggingFace::new(fetch.clone()),
        };
        let state = State { kept: remembered(&db)?, ..Default::default() };
        let out = Self {
            picks: Pick::list().map_err(store::Error::Other)?,
            small: match &stand_in.small {
                Some(small) => small.clone(),
                None => SmallModel::list().map_err(store::Error::Other)?,
            },
            workshop: match &stand_in.workshop {
                Some((workshop, _)) => workshop.clone(),
                None => Workshop::own().map_err(store::Error::Other)?,
            },
            db,
            clock,
            settings,
            redactor,
            hub,
            registry,
            data,
            builds,
            other,
            strata,
            betelgeuse,
            fetch,
            faces,
            stand_in,
            library: Library::default(),
            state: Mutex::new(state),
            said: Mutex::default(),
            books: Mutex::default(),
            gate: Default::default(),
            wakes: Default::default(),
            looking: Default::default(),
            closed: CancellationToken::new(),
        };
        for runs in Runs::ALL {
            let standing = out.find_engine(runs);
            out.state().motor_mut(runs).standing = standing;
        }
        Ok(out)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Where the files of the models are.
    pub fn folder(&self) -> PathBuf {
        match self.settings.get().local.folder.as_str() {
            "" => self.data.join("models"),
            chosen => chosen.into(),
        }
    }

    /// What this computer has. `now`: free memory is read anew.
    pub async fn machine(&self, now: bool) -> Machine {
        let known = self.state().machine.clone().filter(|(at, _)| !now && at.elapsed() < FRESH);
        if let Some((_, machine)) = known {
            return machine;
        }
        let mut machine = match &self.stand_in.machine {
            Some(pretend) => {
                let (loaded, leaving) = {
                    let s = self.state();
                    (s.loaded.len() + s.helpers.iter().flatten().count(), s.leaving.len())
                };
                pretend(loaded + leaving)
            }
            None => Machine::read().await,
        };
        let mut s = self.state();
        // A Mac does not say how much its graphics part has in use. So whatever runs here counts, and the memory of all.
        let (there, ours) = (machine.memory.free + machine.packs, s.on_card());
        for card in machine.cards.iter_mut().filter(|c| c.shared) {
            card.free = Some(card.memory.saturating_sub(ours).min(there));
        }
        s.machine = Some((Instant::now(), machine.clone()));
        machine
    }

    /// Looks into the folder again. Files that the user put there by hand are found as well.
    pub async fn look(self: &Arc<Self>) {
        let _alone = self.looking.lock().await;
        let (me, folder) = (self.clone(), self.folder());
        let work = tokio::task::spawn_blocking(move || {
            let small = me.small.iter().filter(|v| v.is_here(&folder)).map(|v| v.id.clone()).collect();
            let makers = me.workshop.models.iter().filter(|m| m.is_here(&folder)).map(|m| m.id.clone()).collect();
            let mut models = me.library.list(&folder, me.other.as_ref().map(|o| &o.models));
            // The parts of a model for pictures answer nobody. They are shown where the pictures are made.
            models.retain(|m| !me.workshop.is_only_ours(m.place()));
            models.extend(me.strata.iter().flat_map(|s| s.list(&folder)));
            (models, small, makers)
        });
        match work.await {
            Ok((models, small, makers)) => {
                let mut s = self.state();
                (s.models, s.small, s.makers) = (models, small, makers);
            }
            Err(e) => tracing::error!("the folder for models could not be read: {e}"),
        }
        self.publish();
    }

    /// Whether some model here can answer right now or after it was loaded.
    pub fn is_ready(&self) -> bool {
        lock(&self.said).models.iter().any(|m| m.skip.is_none())
    }

    fn engine(&self, runs: Runs) -> Result<Engine> {
        let s = self.state();
        let motor = s.motor(runs);
        match &motor.standing {
            Standing::Ready(engine) => Ok(engine.clone()),
            _ if motor.work.is_some() => {
                let title = runs.title();
                Err(Failure::failed(format!("{title} is being installed right now. Try again when that is done.")))
            }
            Standing::Old(_) => Err(Failure::failed(old(runs))),
            Standing::Missing => Err(Failure::failed(missing(runs))),
        }
    }

    /// The program that runs a model: the one of its kind, or the other one that can read its file, if the user has chosen that
    /// and it is there.
    fn runner(&self, s: &State, model: &Model, tuning: &Tuning) -> Runs {
        let theirs = tuning.engine.filter(|e| model.runs == Runs::Llama && *e == Runs::Betelgeuse);
        theirs.filter(|e| s.motor(*e).is_ready()).unwrap_or(model.runs)
    }

    fn runner_of(&self, model: &Model) -> Runs {
        let kept = self.kept(model);
        self.runner(&self.state(), model, &kept.tuning)
    }

    fn model(&self, id: &str) -> Result<Model> {
        let found = self.state().models.iter().find(|m| m.id == id).cloned();
        let gone = "This model is no longer in the folder for models. The page My PCs shows which ones are there.";
        found.ok_or_else(|| Failure::new(FailureKind::NotFound, gone))
    }

    fn kept(&self, model: &Model) -> Kept {
        self.state().kept.get(model.place()).cloned().unwrap_or_default()
    }

    /// Changes what is remembered about a model.
    fn keep(&self, place: &str, change: impl FnOnce(&mut Kept)) -> store::Result<()> {
        let _alone = lock(&self.books);
        let kept = {
            let mut s = self.state();
            let kept = s.kept.entry(place.to_string()).or_default();
            change(kept);
            kept.clone()
        };
        let tuning = serde_json::to_string(&kept.tuning)?;
        let abilities = kept.abilities.as_ref().map(serde_json::to_string).transpose()?;
        let ran = kept.ran.as_ref().map(serde_json::to_string).transpose()?;
        let outcome = kept.outcome.as_ref().map(serde_json::to_string).transpose()?;
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO local_models(path, tuning_json, abilities_json, ran_json, outcome_json, tuned_for, tuned_at, used_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(path) DO UPDATE SET tuning_json = excluded.tuning_json, abilities_json = excluded.abilities_json, ran_json = excluded.ran_json,
                   outcome_json = excluded.outcome_json, tuned_for = excluded.tuned_for, tuned_at = excluded.tuned_at, used_at = excluded.used_at,
                   updated_at = excluded.updated_at",
                params![place, tuning, abilities, ran, outcome, kept.tuned_for, kept.tuned_at, kept.used_at, self.clock.now()],
            )?;
            Ok(())
        })
    }

    /// Bookkeeping that fails must not stop a model, but it must not go unseen either.
    fn quietly(&self, result: store::Result<()>) {
        if let Err(e) = result {
            tracing::error!("bookkeeping of the local models: {e}");
        }
    }

    // What the rest of the app knows ---------------------------------------------------------------

    /// Tells the router and the window what is new. Never call it while the state is locked or inside a transaction.
    fn publish(&self) {
        let mut said = lock(&self.said);
        let (models, home) = {
            let s = self.state();
            let awake = s.loaded.iter().filter(|(_, m)| m.running.alive()).map(|(id, _)| id.clone()).collect();
            let busy = s.optimizing.as_ref().map(|o| {
                format!(
                    "Optimize is trying out {}. The models on this computer answer again when that is done.",
                    o.title
                )
            });
            (self.listed(&s), Home { awake, busy, off: None })
        };
        if said.home != home {
            self.registry.set_home(THIS_PC, home.clone());
            self.hub.changed("models");
            said.home = home;
        }
        if said.models != models {
            match self.registry.set_this_pc(models.clone()) {
                Ok(()) => said.models = models,
                Err(e) => tracing::error!("the models on this computer could not be written down: {e}"),
            }
            self.hub.changed("models");
            self.hub.changed("providers");
            self.hub.changed("state");
        }
        self.hub.changed("local");
    }

    /// What another computer of the user has to know about the models here: which there are, which are in memory, and the one
    /// that Optimize is trying out.
    pub fn offers(&self) -> (Vec<ListedModel>, HashSet<String>, Option<String>) {
        let (models, awake) = {
            let said = lock(&self.said);
            (said.models.clone(), said.home.awake.clone())
        };
        let trying = self.state().optimizing.as_ref().map(|o| o.title.clone());
        (models, awake, trying)
    }

    /// What a model runs with right now, or will be started with.
    fn settings_of(&self, s: &State, model: &Model, kept: &Kept) -> Tuning {
        let now = s.loaded.get(&model.id).map(|l| &l.settings).filter(|_| kept.tuning.context.is_none());
        match (now, &s.machine) {
            (Some(now), _) => now.clone(),
            (None, Some((_, machine))) => kept.settings(model, machine),
            (None, None) => kept.tuning.clone(),
        }
    }

    /// The models as a provider would list them.
    fn listed(&self, s: &State) -> Vec<ListedModel> {
        let coming: Vec<&str> = s.active.iter().flat_map(|a| a.places.iter().map(String::as_str)).collect();
        let nothing_runs = Runs::ALL.map(|runs| match &s.motor(runs).standing {
            Standing::Ready(_) => None,
            Standing::Old(_) => Some(old(runs)),
            Standing::Missing => Some(missing(runs)),
        });
        let one = |m: &Model| {
            let kept = s.kept.get(m.place()).cloned().unwrap_or_default();
            let (able, tuning) = (kept.able(), &self.settings_of(s, m, &kept));
            let shared = tuning.context(&m.facts) / tuning.at_once.unwrap_or(1).max(1);
            // With the others the next start can have more room than the last one had.
            let known = able.filter(|_| m.runs == Runs::Llama).map(|a| a.context).filter(|n| *n > 0);
            let context = known.unwrap_or(shared);
            let sees = able.map_or(m.facts.sees || m.eyes_for(tuning).is_some(), |a| a.pictures);
            let levels =
                if m.facts.thinks { levels(able.map(|a| a.efforts.as_slice()).unwrap_or_default()) } else { vec![] };
            let caps = Capabilities {
                input: [Modality::Text].into_iter().chain(sees.then_some(Modality::Image)).collect(),
                output: vec![Modality::Text],
                context_window: Some(context),
                tools: Some(able.map_or(m.facts.tools, |a| a.tools)),
                parallel_tools: able.map(|a| a.parallel_tools),
                reasoning: Some(m.facts.thinks),
                reasoning_levels: levels,
                // MLX writes as it likes. The others can be held to a form, and OpenVINO only to one that is described.
                json_mode: goes_by_room(m.runs).then_some(false),
                structured_output: (m.runs == Runs::Mlx).then_some(false),
                ..Default::default()
            };
            let skip = match &m.problem {
                Some(_) if m.files.iter().any(|f| coming.contains(&f.as_str())) => {
                    Some("It is still on its way.".into())
                }
                Some(problem) => Some(problem.clone()),
                None => nothing_runs[self.runner(s, m, tuning) as usize].clone(),
            };
            ListedModel { id: m.id.clone(), name: Some(m.title()), free: true, caps, skip, ..Default::default() }
        };
        s.models.iter().map(one).collect()
    }

    // Loading and leaving --------------------------------------------------------------------------

    /// Gives the next turn at a model, and loads the model first if it has to be.
    pub async fn ready(
        self: &Arc<Self>,
        id: &str,
        cancel: &CancellationToken,
        told: Told<'_>,
    ) -> std::result::Result<Ready, ProviderError> {
        let explained = |e: Failure| match e.kind {
            FailureKind::Cancelled if cancel.is_cancelled() => ProviderError::not_sent(ErrorKind::Cancelled, e.message),
            FailureKind::Cancelled => {
                ProviderError::not_sent(ErrorKind::LocalModelFailed, "The model was stopped before it was ready.")
            }
            _ => ProviderError::not_sent(ErrorKind::LocalModelFailed, e.message),
        };
        let mut loads = 0;
        loop {
            let Some(model) = self.loaded(id) else {
                if loads == LOADS {
                    let why = self.state().problems.get(id).cloned();
                    let usual = "The model was loaded, but each time it ended before it could answer.";
                    return Err(explained(Failure::failed(why.unwrap_or_else(|| usual.into()))));
                }
                loads += 1;
                self.load(id, false, cancel, told).await.map_err(explained)?;
                continue;
            };
            let turn = match model.turns.clone().try_acquire_owned() {
                Err(TryAcquireError::NoPermits) => {
                    told(&format!("Waiting until {} has finished another answer.", model.title));
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Err(explained(stopped())),
                        turn = model.turns.clone().acquire_owned() => turn.ok(),
                    }
                }
                turn => turn.ok(),
            };
            // While we waited it may have left. Then everything begins again.
            if let Some(turn) = turn
                && model.running.alive()
            {
                let (address, key) = (model.running.address.clone(), model.running.key.clone());
                return Ok(Ready { address, key, model, _turn: turn });
            }
        }
    }

    fn loaded(&self, id: &str) -> Option<Arc<Loaded>> {
        self.state().loaded.get(id).filter(|m| m.running.alive()).cloned()
    }

    /// Loads a model into memory. `anyway`: the user wants it although it looks too large.
    async fn load(self: &Arc<Self>, id: &str, anyway: bool, cancel: &CancellationToken, told: Told<'_>) -> Result<()> {
        let model = self.model(id)?;
        if let Some(problem) = &model.problem {
            return Err(Failure::failed(problem.clone()));
        }
        self.engine(self.runner_of(&model))?;
        // The page can stop it as well.
        let stop = cancel.child_token();
        let sign = self.sign(id, &stop);
        self.publish();
        let work = async {
            let _gate = match self.gate.try_lock() {
                Ok(gate) => gate,
                Err(_) => {
                    let what = self.state().lent.clone().unwrap_or_else(|| "another model".into());
                    told(&format!("{} is loaded as soon as {what} is ready.", model.title()));
                    self.gate.lock().await
                }
            };
            if self.loaded(id).is_some() {
                return Ok(());
            }
            let out = self.bring(&model, anyway, &stop, told).await;
            // Settings that were made for the whole card may find no room beside a voice on it. The answer matters more.
            if out.as_ref().is_err_and(|e| e.kind == FailureKind::Failed) && self.hush(|h| h.card).await {
                return self.bring(&model, anyway, &stop, told).await;
            }
            out
        };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(stopped()),
            _ = self.closed.cancelled() => Err(stopped()),
            out = work => out,
        };
        drop(sign);
        {
            let mut s = self.state();
            match &result {
                Err(e) if e.kind == FailureKind::Cancelled => {}
                Err(e) => {
                    tracing::warn!("{} was not loaded: {}", model.title(), e.message);
                    s.problems.insert(id.to_string(), e.message.clone());
                }
                Ok(()) => {
                    s.problems.remove(id);
                }
            }
        }
        self.publish();
        result
    }

    async fn bring(
        self: &Arc<Self>,
        model: &Model,
        anyway: bool,
        cancel: &CancellationToken,
        told: Told<'_>,
    ) -> Result<()> {
        let kept = self.kept(model);
        let mut settings = kept.settings(model, &self.machine(false).await);
        if self.state().plain.contains(&model.id) {
            settings.card_layers = Some(0);
        }
        let mut need = kept.need(model, &settings);
        if kept.tuning.uses_card() {
            self.hush(|h| h.card && h.is_idle(small::NEEDED)).await;
        }
        let machine = match self.room_where(model, need, &settings, anyway, told).await {
            // Other programs have taken a lot. A conversation that remembers less is better than none.
            Err(e) if goes_by_room(model.runs) && kept.tuning.context.is_none() && e.kind == FailureKind::Failed => {
                let machine = seen_by(model.runs, &settings, &self.machine(true).await);
                let has_room = |n| !matches!(fit::start(n, &settings, &machine, false), Start::Tight(..));
                let usual = Tuning { context: None, ..settings.clone() };
                settings = fit::with_room(&model.facts, &usual, has_room);
                need = kept.need(model, &settings);
                self.room_where(model, need, &settings, anyway, told).await?
            }
            out => out?,
        };
        if model.runs == Runs::Strata {
            self.prepare(model, &settings, &machine, cancel, told).await?;
        }
        told(&format!("Loading {} into memory.", model.title()));
        let mut started = self.run(model, &settings, &machine, need, cancel).await;
        // Its graphics part, or the driver, can lack what a model needs. The processor has everything.
        let had_graphics =
            model.runs == Runs::OpenVino && settings.uses_card() && openvino::graphics(&machine).next().is_some();
        if had_graphics
            && let Err(e) = &started
            && e.kind != FailureKind::Cancelled
        {
            tracing::warn!("{} did not start with the graphics part: {}", model.title(), e.message);
            told(&format!("{} did not start with the graphics part, so the processor works alone.", model.title()));
            settings.card_layers = Some(0);
            let machine = self.room_where(model, need, &settings, anyway, told).await?;
            started = self.run(model, &settings, &machine, need, cancel).await;
            if started.is_ok() {
                self.state().plain.insert(model.id.clone());
            }
        }
        let (running, engine) = started.inspect_err(|e| self.doubt(model, e))?;
        let (taken, abilities) = (running.taken(), running.abilities.clone());
        let sizes = match taken == Taken::default() {
            true => format!("about {}", size_words(need.all)),
            false => format!("{} on the card, {} in RAM", size_words(taken.card + taken.eyes), size_words(taken.ram)),
        };
        tracing::info!("{} is in memory after {:.1} s: {sizes}", model.title(), running.loading);
        let ran = Ran { tuning: kept.tuning.clone(), taken, loading: running.loading, engine: engine.mark };
        self.quietly(self.keep(model.place(), |k| {
            // The user may have changed something in the meantime.
            if k.tuning == ran.tuning {
                (k.abilities, k.ran) = (Some(abilities), Some(ran));
            }
            k.used_at = Some(self.clock.now());
        }));
        let at_once = kept.tuning.at_once.unwrap_or(1).max(1);
        let loaded = Arc::new(Loaded {
            id: model.id.clone(),
            title: model.title(),
            settings,
            running,
            turns: Arc::new(Semaphore::new(at_once as usize)),
            at_once,
            idle_minutes: kept.tuning.idle_minutes,
            used_at: Mutex::new(Instant::now()),
        });
        self.state().loaded.insert(model.id.clone(), loaded.clone());
        // Only now, or one that ends at once would stay in the list.
        self.follow(&loaded);
        Ok(())
    }

    /// Starts the program of a model and waits until it is ready.
    async fn run(
        &self,
        model: &Model,
        tuning: &Tuning,
        machine: &Machine,
        need: Need,
        cancel: &CancellationToken,
    ) -> Result<(Running, Engine)> {
        let runner = self.runner(&self.state(), model, tuning);
        let (engine, folder) = (self.engine(runner)?, self.folder());
        let first = below(&folder, model.place());
        let eyes = model.eyes_for(tuning).map(|e| below(&folder, &e.path));
        let helper = model.helper_for(tuning).map(|e| below(&folder, &e.path));
        let on_card = engine.card && tuning.uses_card();
        let seen = seen_by(model.runs, tuning, machine);
        let remember = match model.runs {
            Runs::OpenVino if !seen.cards.is_empty() => fit::remember_on_card(need, &seen),
            _ => fit::remember(need, machine, on_card),
        };
        let kept = self.root(model.runs).join(&engine.mark).join("kept");
        let has_card = engine.card || (model.runs == Runs::OpenVino && openvino::graphics(machine).next().is_some());
        let command = |port: u16| {
            let start = tuning::Start {
                id: &model.id,
                model: &first,
                eyes: eyes.as_deref(),
                helper: helper.as_deref(),
                facts: &model.facts,
                port,
                has_card,
                spare: fit::usual_spare(machine),
                remember,
            };
            match runner {
                Runs::Llama => tuning.command(&start),
                Runs::Betelgeuse => betelgeuse::command(tuning, &start),
                Runs::Mlx => mlx::command(tuning, &start),
                Runs::OpenVino => openvino::command(tuning, &start, &kept),
                Runs::Strata => strata::command(tuning, &start),
            }
        };
        let mut patience = patience(model.size + model.beside(tuning));
        if [Runs::OpenVino, Runs::Strata].contains(&model.runs) {
            patience += FIRST_TIME;
        }
        let mut running = server::start(&engine.program, &command, patience, cancel).await?;
        if model.runs == Runs::OpenVino {
            let version = self.other.as_ref().map(|o| o.program.version.as_str()).unwrap_or_default();
            running.abilities = openvino::abilities(&model.facts, tuning, version);
        }
        self.redactor.learn(&running.key);
        Ok((running, engine))
    }

    /// Waits until there is room for this model where its program puts it.
    async fn room_where(
        self: &Arc<Self>,
        model: &Model,
        need: Need,
        settings: &Tuning,
        anyway: bool,
        told: Told<'_>,
    ) -> Result<Machine> {
        let mut weighed = settings.clone();
        if model.runs == Runs::OpenVino {
            // A card by another maker holds nothing for it, and graphics in the processor use the computer's own memory.
            let on_card = !openvino::seen(&self.machine(false).await, settings).cards.is_empty();
            weighed.card_layers = (!on_card).then_some(0);
        }
        self.make_room(need, &weighed, anyway, true, told).await
    }

    /// Waits until there is room for a model. Others leave for that, the one that was idle for longest first. `waits`: also
    /// one that is still writing an answer, once that is done.
    async fn make_room(
        self: &Arc<Self>,
        need: Need,
        tuning: &Tuning,
        anyway: bool,
        waits: bool,
        told: Told<'_>,
    ) -> Result<Machine> {
        let mut goes = None;
        loop {
            let machine = self.machine(true).await;
            let tight = matches!(fit::start(need, tuning, &machine, false), Start::Tight(..));
            // The small ones are back within seconds, so they leave before a model does.
            if tight && self.hush(|h| h.is_idle(Duration::ZERO)).await {
                continue;
            }
            let next = self.least_needed().filter(|m| waits || !m.is_busy());
            let leaves = |title: &str| told(&format!("{title} leaves the memory first, to make room."));
            let out = self.state().leaving.first().cloned().filter(|_| waits);
            match (fit::start(need, tuning, &machine, next.is_some()), next) {
                // What it holds is free as soon as its last answer is written, so nobody else has to go for that.
                (Start::MakeRoom | Start::Tight(..), _) if out.is_some() => {
                    if goes != out {
                        leaves(&out.iter().filter_map(|id| Some(self.model(id).ok()?.title())).collect::<String>());
                        goes = out;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                (Start::MakeRoom, Some(model)) => {
                    leaves(&model.title);
                    let _ = self.retire(model).await;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                (Start::Tight(..), _) if self.state().left_at.is_some_and(|at| at.elapsed() < SETTLES) => {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                (Start::Tight(needs, free), _) if !anyway => {
                    let less = if waits { ", let the model remember less (page My PCs)" } else { "" };
                    return Err(Failure::failed(format!(
                        "There is not enough free memory: this model needs about {}, and {} are free right now. Close other programs{less}, or choose a smaller one.",
                        size_words(needs),
                        size_words(free)
                    )));
                }
                _ => return Ok(machine),
            }
        }
    }

    /// The model that leaves first: one without work, and of those the one that nobody has used for longest.
    fn least_needed(&self) -> Option<Arc<Loaded>> {
        self.state().loaded.values().min_by_key(|m| (m.is_busy(), m.used())).cloned()
    }

    /// Takes a model out of the memory as soon as its answers are written. Whoever asks for it from now on has it loaded again.
    fn retire(self: &Arc<Self>, model: Arc<Loaded>) -> JoinHandle<()> {
        {
            let mut s = self.state();
            if s.loaded.get(&model.id).is_some_and(|m| Arc::ptr_eq(m, &model)) {
                s.loaded.remove(&model.id);
            }
            s.leaving.push(model.id.clone());
        }
        let me = self.clone();
        let work = tokio::spawn(async move {
            // Everybody who stood in line before this gets an answer.
            if let Ok(all) = model.turns.clone().acquire_many_owned(model.at_once).await {
                model.turns.close();
                drop(all);
            }
            model.running.stop().await;
            tracing::info!("{} left the memory", model.title);
            {
                let mut s = me.state();
                if let Some(at) = s.leaving.iter().position(|id| *id == model.id) {
                    s.leaving.remove(at);
                }
                s.left_at = Some(Instant::now());
            }
            me.publish();
        });
        self.publish();
        work
    }

    /// Everything leaves the memory, what listens and reads aloud as well.
    async fn retire_all(self: &Arc<Self>) {
        self.hush(|_| true).await;
        let all: Vec<Arc<Loaded>> = self.state().loaded.values().cloned().collect();
        let work: Vec<_> = all.into_iter().map(|m| self.retire(m)).collect();
        for one in work {
            let _ = one.await;
        }
    }

    /// Notices when a model ends. It is not kept alive by that.
    fn follow(self: &Arc<Self>, model: &Arc<Loaded>) {
        let (end, me, it) = (model.running.end(), Arc::downgrade(self), Arc::downgrade(model));
        let (id, key) = (model.id.clone(), model.running.key.clone());
        tokio::spawn(async move {
            let why = end.await;
            let Some(me) = me.upgrade() else { return };
            me.redactor.forget(&key);
            {
                let mut s = me.state();
                if s.loaded.get(&id).is_some_and(|m| Arc::as_ptr(m) == it.as_ptr()) {
                    s.loaded.remove(&id);
                }
                if let Some(why) = why {
                    tracing::warn!("{id} ended by itself: {why}");
                    s.problems.insert(id, why);
                }
            }
            me.publish();
        });
    }

    /// Now and then: models that nobody needed for a while leave, and a download that waits begins.
    pub fn tidy(self: &Arc<Self>) {
        let usual = self.settings.get().local.idle_minutes;
        let is_idle = |m: &&Arc<Loaded>| {
            let minutes = m.idle_minutes.unwrap_or(usual);
            minutes > 0 && !m.is_busy() && m.used().elapsed() >= Duration::from_secs(u64::from(minutes) * 60)
        };
        let idle: Vec<Arc<Loaded>> = self.state().loaded.values().filter(is_idle).cloned().collect();
        for model in idle {
            self.retire(model);
        }
        let rests = move |h: &Helper| usual > 0 && h.is_idle(Duration::from_secs(u64::from(usual) * 60));
        if self.state().helpers.iter().flatten().any(|h| rests(h)) {
            let me = self.clone();
            tokio::spawn(async move { me.hush(rests).await });
        }
        self.go_on();
    }

    /// Something is under way that the end of the app would cut off.
    pub fn at_work(&self) -> bool {
        let s = self.state();
        s.optimizing.is_some() || s.active.is_some() || s.motors.iter().any(|m| m.work.is_some())
    }

    /// Something is under way that begins from the start when the app ends. Downloads of models are not: they go on.
    pub fn has_to_finish(&self) -> bool {
        let s = self.state();
        s.optimizing.is_some() || s.motors.iter().any(|m| m.work.is_some())
    }

    /// Whether the models may be somewhere else from now on. An empty name is the app's own folder.
    pub fn may_move(&self, to: &str) -> Result<()> {
        self.not_now()?;
        if self.has_downloads() {
            return Err(Failure::refused(
                "A model is still on its way into the folder of now. Wait for it, or give it up on the page My PCs, and then change the folder.",
            ));
        }
        if to.is_empty() {
            return Ok(());
        }
        let folder = Path::new(to);
        // Somebody else's models: they are only read, so the drive need not take anything, and no trace stays on it.
        if library::holds_models(folder) {
            return Ok(());
        }
        let mark = folder.join(".can-write");
        let tried = std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&mark, ""))
            .and_then(|()| std::fs::remove_file(&mark));
        tried.map_err(|e| Failure::failed(tools::path::explain(&e, folder, to)))
    }

    /// The folder for models is another one now.
    pub async fn moved(self: &Arc<Self>) {
        self.retire_all().await;
        self.look().await;
    }

    /// The end of the app. What is still running ends with it.
    pub fn close(&self) {
        self.closed.cancel();
        let all = {
            let mut s = self.state();
            (std::mem::take(&mut s.loaded), std::mem::take(&mut s.helpers))
        };
        drop(all);
    }

    // What the user does on the page ---------------------------------------------------------------

    fn not_now(&self) -> Result<()> {
        match &self.state().optimizing {
            Some(o) => {
                Err(Failure::refused(format!("Optimize is trying out {}. Wait until it is done, or stop it.", o.title)))
            }
            None => Ok(()),
        }
    }

    /// Loads a model by hand. It goes on by itself, and the page shows how it stands.
    pub fn start(self: &Arc<Self>, id: &str, anyway: bool) -> Result<()> {
        self.not_now()?;
        self.engine(self.runner_of(&self.model(id)?))?;
        let (me, id) = (self.clone(), id.to_string());
        tokio::spawn(async move {
            if me.load(&id, anyway, &CancellationToken::new(), &|_| {}).await.is_ok() {
                me.wake(&id);
            }
        });
        Ok(())
    }

    /// Takes a model out of the memory, or stops loading it. An answer that is being written is finished first.
    pub fn stop(self: &Arc<Self>, id: &str) {
        let (starting, loaded) = {
            let s = self.state();
            let starting = s.starting.iter().filter(|c| c.id == id).map(|c| c.stop.clone());
            (starting.collect::<Vec<_>>(), s.loaded.get(id).cloned())
        };
        for stop in starting {
            stop.cancel();
        }
        if let Some(model) = loaded {
            self.retire(model);
        }
        // Or it is one of the small ones.
        if let Ok(model) = self.model(id)
            && self.helps_from(model.place())
        {
            let (me, place) = (self.clone(), model.place().to_string());
            tokio::spawn(async move { me.hush(|h| h.place == place).await });
        }
    }

    /// The same as `change`, for the main PC that this one helps. Options in the words of llama.cpp can name files on this
    /// computer, so from there they can only be taken away.
    pub fn change_from_there(self: &Arc<Self>, id: &str, tuning: Tuning) -> Result<()> {
        if !tuning.extra.is_empty() && tuning.extra != self.kept(&self.model(id)?).tuning.extra {
            return Err(Failure::refused("More options of llama-server are only set on that PC itself."));
        }
        self.change(id, tuning)
    }

    /// New settings for a model. If it is in memory it leaves, and the next question loads it with them.
    pub fn change(self: &Arc<Self>, id: &str, mut tuning: Tuning) -> Result<()> {
        self.not_now()?;
        tuning.check()?;
        // Without a word from the user it is llama.cpp.
        tuning.engine = tuning.engine.filter(|e| *e != Runs::Llama);
        let model = self.model(id)?;
        let (known, words) = match model.runs {
            Runs::Llama | Runs::Betelgeuse => {
                if let Some(other) = tuning.engine {
                    self.may_run(other)?;
                }
                (tuning.clone(), "")
            }
            Runs::Mlx => (mlx::known(&tuning), "how exactly that is kept, RAM for earlier conversations, "),
            Runs::OpenVino => {
                (openvino::known(&tuning), "whether only the processor works, RAM for earlier conversations, ")
            }
            Runs::Strata => (strata::known(&tuning), ""),
        };
        if known != tuning {
            return Err(Failure::invalid(format!(
                "{} has no such setting. With it a model has a memory, {words}answers at the same time, and minutes until it leaves.",
                model.runs.title()
            )));
        }
        if self.kept(&model).tuning == tuning {
            return Ok(());
        }
        self.keep(model.place(), |k| k.tuning = tuning).map_err(faulty)?;
        {
            let mut s = self.state();
            s.problems.remove(id);
            s.plain.remove(id);
        }
        self.stop(id);
        self.wake(id);
        self.publish();
        Ok(())
    }

    /// Whether the user can choose this program for the file of a model, instead of llama.cpp.
    fn may_run(&self, other: Runs) -> Result<()> {
        if other != Runs::Betelgeuse {
            return Err(Failure::invalid(format!("{} does not run such files.", other.title())));
        }
        self.engine(other).map(|_| ())
    }

    /// Deletes the files of a model, and what was remembered about it.
    pub async fn delete(self: &Arc<Self>, id: &str) -> Result<()> {
        self.not_now()?;
        let model = self.model(id)?;
        self.stop(id);
        // Windows does not delete a file that a program still reads.
        let begun = Instant::now();
        while self.is_there(id) {
            if begun.elapsed() > Duration::from_secs(60) {
                return Err(Failure::failed(
                    "The model is still writing an answer. Stop that first, and then delete it.",
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (folder, gone, all) = (self.folder(), model.clone(), self.state().models.clone());
        let offer = self.strata.as_ref().and_then(|s| s.at(model.place())).cloned();
        let work = tokio::task::spawn_blocking(move || match offer {
            Some(offer) => strata::remove(&folder, &offer),
            None => library::remove(&folder, &gone, &all),
        });
        let result = work.await.map_err(|e| Failure::failed(e.to_string()))?;
        if result.is_ok() {
            let place = model.place();
            self.state().kept.remove(place);
            self.db.write(|tx| Ok(tx.execute("DELETE FROM local_models WHERE path = ?1", [place])?)).map_err(faulty)?;
        }
        self.look().await;
        result
    }

    /// In memory, on its way there, or on its way out.
    fn is_there(&self, id: &str) -> bool {
        let helps = self.model(id).is_ok_and(|m| self.helps_from(m.place()));
        let s = self.state();
        helps || s.loaded.contains_key(id) || s.leaving.iter().any(|m| m == id) || s.starting.iter().any(|c| c.id == id)
    }

    /// The last lines that its program wrote about a model that is in memory.
    pub fn log(&self, id: &str) -> Option<String> {
        self.state().loaded.get(id).map(|m| m.running.log(300))
    }

    fn sign(&self, id: &str, stop: &CancellationToken) -> Sign<'_> {
        let mut s = self.state();
        s.numbers += 1;
        let number = s.numbers;
        s.starting.push(Coming { id: id.to_string(), stop: stop.clone(), number });
        Sign { of: self, number }
    }

    /// It did not work before, but something was changed since then.
    fn wake(&self, id: &str) {
        if let Err(e) = self.registry.wake(&format!("{THIS_PC}:{id}")) {
            tracing::warn!("{e}");
        }
    }
}

fn missing(runs: Runs) -> String {
    let what = if runs == Runs::Llama { "runs models here" } else { "runs this model" };
    format!("{}, the program that {what}, is not installed yet. One click on the page My PCs does that.", runs.title())
}
/// Which computers can have it.
fn whose(runs: Runs) -> &'static str {
    match runs {
        Runs::Llama => {
            "There is no llama.cpp for this computer. It needs Windows on an Intel or AMD processor, or a Mac with an M1 or newer."
        }
        Runs::Mlx => "MLX only runs on Macs with a chip by Apple.",
        Runs::OpenVino => "OpenVINO is for Windows PCs with a processor or graphics by Intel.",
        Runs::Strata => {
            "Strata needs a graphics card: one by NVIDIA from the GTX 10 series on with a driver from 2025 or newer, one by AMD, or an Arc by Intel. Or a Mac with an M1 or newer."
        }
        Runs::Betelgeuse => {
            "Betelgeuse was only built for the RTX 30 series by NVIDIA, with a driver 551.61 or newer. llama.cpp runs the same models."
        }
    }
}
fn old(runs: Runs) -> String {
    format!("{} has to be brought up to date first. One click on the page My PCs does that.", runs.title())
}

/// The page shows that a model is being loaded for as long as this lives.
struct Sign<'a> {
    of: &'a LocalModels,
    number: u64,
}

impl Drop for Sign<'_> {
    fn drop(&mut self) {
        self.of.state().starting.retain(|c| c.number != self.number);
    }
}

/// The words that say how long a model should think. "none" always works: llama.cpp switches thinking off itself.
fn levels(known: &[String]) -> Vec<String> {
    let known: Vec<String> = known.iter().map(|l| l.to_ascii_lowercase()).collect();
    match known.first().map(String::as_str) {
        None => vec!["none".into(), "high".into()],
        Some("none" | "minimal" | "low") => known,
        Some(_) => ["none".to_string()].into_iter().chain(known).collect(),
    }
}
