//! The user's computers together. The main one keeps a line to each that helps, knows what the models there are doing, and
//! gives turns at them. One that helps knows who the main one is and lets it in with a code. What the main one asks for
//! comes through a door that the program around the engine opens.

mod way;

pub use way::{Turn, TurnNews};

use crate::hub::Hub;
use crate::local_models::LocalModels;
use crate::registry::{Home, Registry};
use crate::settings::{Pcs as Wishes, Shared, Voice};
use domain::clock::{MINUTE, SharedClock};
use domain::error::{ErrorKind, ProviderError};
use domain::ids::{new_id, new_secret};
use domain::redact::Redactor;
use link::{Found, Identity, Keeper, Key, Sign, Trouble, Tunnel, tidy};
use local::machine::Machine;
use local::meaning::Numbers;
use providers::profile::{ListedModel, OTHER_PC, THIS_PC};
use reqwest::{Client, Method, Response, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use store::{Db, SecretStore, params};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};
use way::Lines;

/// Raised whenever something changes in what two computers tell each other, and that includes what the page about the
/// models of a computer shows.
pub const PROTOCOL: u32 = 2;

/// How long a code holds, and how often it can be tried. It has 60 random bits.
const CODE: i64 = 10 * MINUTE;
const TRIES: u8 = 5;
/// The name of this computer's key in the credential manager.
const IDENTITY: &str = "pcs:identity";
/// The longest that a single call may take, with a model that has to be loaded for it.
const CALL: Duration = Duration::from_secs(16 * 60);
const MOST_MODELS: usize = 1_000;

/// How long one waits for the other.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// Whoever helps says something at least this often.
    pub beat: Duration,
    /// After so much silence nobody is there any more.
    pub silence: Duration,
    /// The pause before the next try, at first and at most.
    pub again: Duration,
    pub seldom: Duration,
    /// How long everybody in the network has to answer.
    pub look: Duration,
}

/// What tests put in the place of a network.
#[derive(Clone)]
pub struct Nearby {
    /// What this computer is called.
    pub name: String,
    /// Everybody who could be found.
    pub places: Arc<Mutex<Vec<SocketAddr>>>,
}

/// What a computer that helps tells about itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    pub protocol: u32,
    /// Of the app there.
    pub version: String,
    pub name: String,
    pub models: Vec<ListedModel>,
    /// Those that are in memory.
    pub awake: HashSet<String>,
    /// The model that Optimize is trying out there.
    pub trying: Option<String>,
    pub machine: Machine,
}

/// What it says while the line holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    About(Box<About>),
    /// Something on its page is different.
    Page,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pc {
    pub id: String,
    pub name: String,
    pub address: String,
    pub created_at: i64,
    pub seen_at: Option<i64>,
    #[serde(skip)]
    key: Key,
}

/// Whether a computer that helps can be asked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", content = "why", rename_all = "snake_case")]
pub enum Reach {
    Looking,
    On,
    Off(String),
}

struct Helper {
    pc: Pc,
    about: About,
    reach: Reach,
    tunnel: Arc<Tunnel>,
    stop: CancellationToken,
    /// Somebody wants to know now and not after the pause.
    now: Arc<Notify>,
}

/// The computer that this one helps.
struct Main {
    pc: Pc,
    /// Ends everything that goes on for it.
    over: CancellationToken,
    /// How many lines it holds to hear the news.
    listens: usize,
}

#[derive(Debug, Clone)]
pub struct Code {
    pub text: String,
    pub until: i64,
    tries: u8,
}

impl Code {
    pub fn is_lost(&self) -> bool {
        self.tries >= TRIES
    }
}

#[derive(Default)]
struct State {
    me: Option<Arc<Identity>>,
    helpers: BTreeMap<String, Helper>,
    main: Option<Main>,
    code: Option<Code>,
}

pub struct Pcs {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    redactor: Arc<Redactor>,
    hub: Arc<Hub>,
    registry: Arc<Registry>,
    local: Arc<LocalModels>,
    secrets: Arc<dyn SecretStore>,
    http: Client,
    /// What opens the door of a helper, together with this computer's key. New at every start.
    pass: String,
    nearby: Option<Nearby>,
    pub pace: Pace,
    /// One that was away is there again.
    pub came: Notify,
    state: Mutex<State>,
    /// Held while something is written down about a computer, so that nothing comes back of one that was taken away.
    books: Mutex<()>,
    closed: CancellationToken,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn faulty(e: store::Error) -> Failure {
    Failure::failed(e.to_string())
}

/// Why a computer that helps cannot be asked, and what to do about it.
fn off(name: &str, why: Option<Trouble>) -> String {
    match why {
        Some(Trouble::Stranger) => format!("{name} does not know this computer any more. Pair the two again."),
        Some(Trouble::OtherVersion) => too_different(name, ""),
        Some(Trouble::Other | Trouble::NotOurs) => format!("Something else answers where {name} was the last time."),
        _ => format!("{name} does not answer. It may be switched off, asleep or in another network."),
    }
}

fn too_different(name: &str, version: &str) -> String {
    let has = if version.is_empty() { "another version".into() } else { format!("version {version}") };
    format!("The app on {name} has {has}, which does not fit to the one here. Bring both up to date.")
}

/// Why two computers did not get to know each other.
fn not_paired(at: &str, why: Trouble) -> Failure {
    Failure::failed(match why {
        Trouble::Nobody(why) => {
            let here = if cfg!(target_os = "macos") {
                " And does macOS let the app into your network here? That is under System Settings > Privacy & Security > Local Network."
            } else {
                ""
            };
            format!(
                "Nobody answers at {at} ({why}). Is that PC on, and is it switched on there, on the page My PCs, that it helps another one? Its system may also be asking there whether the app may use the network.{here}"
            )
        }
        Trouble::NoCode => "That PC shows no code right now. Make one there, on the page My PCs.".into(),
        Trouble::WrongCode => "This is not the code. Look at it once more on the other PC.".into(),
        Trouble::TooOften => "This code was tried too often. Make a new one on the other PC.".into(),
        Trouble::OtherVersion => too_different(at, ""),
        Trouble::NotOurs => format!("Something else answers at {at}. Look at the address once more."),
        Trouble::Ourselves => "This is the PC you are sitting at. Type the address of the other one.".into(),
        why => format!("The two PCs could not be paired: {why}."),
    })
}

impl Pcs {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        settings: Shared,
        redactor: Arc<Redactor>,
        hub: Arc<Hub>,
        registry: Arc<Registry>,
        local: Arc<LocalModels>,
        secrets: Arc<dyn SecretStore>,
        nearby: Option<Nearby>,
    ) -> store::Result<Self> {
        let http = Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build();
        let pass = new_secret("");
        redactor.learn(&pass);
        let seconds = Duration::from_secs;
        let (soon, usual) = (Duration::from_millis, nearby.is_none());
        let pace = if usual {
            Pace { beat: seconds(5), silence: seconds(15), again: seconds(1), seldom: seconds(30), look: soon(1_500) }
        } else {
            // Windows takes two seconds to say that nobody listens at a port, and only then it is looked for elsewhere.
            Pace { beat: soon(200), silence: soon(3_000), again: soon(50), seldom: soon(200), look: soon(400) }
        };
        Ok(Self {
            http: http.map_err(|e| store::Error::other(e.to_string()))?,
            db,
            clock,
            settings,
            redactor,
            hub,
            registry,
            local,
            secrets,
            pass,
            nearby,
            pace,
            came: Notify::new(),
            state: Mutex::default(),
            books: Mutex::default(),
            closed: CancellationToken::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// This computer's key. It is made when it is needed for the first time.
    pub fn identity(&self) -> store::Result<Arc<Identity>> {
        let mut state = self.state();
        if let Some(me) = &state.me {
            return Ok(me.clone());
        }
        let me = match self.secrets.get(IDENTITY)?.and_then(|kept| Identity::read(&kept)) {
            Some(me) => me,
            None => {
                let me = Identity::new().map_err(|e| store::Error::other(e.to_string()))?;
                self.secrets.set(IDENTITY, &me.text())?;
                me
            }
        };
        self.redactor.learn(&me.text());
        Ok(state.me.insert(Arc::new(me)).clone())
    }

    /// What this computer is called on the others.
    pub fn name(&self) -> String {
        let chosen = tidy(&self.settings.get().pcs.name);
        if chosen.is_empty() { self.usual_name() } else { chosen }
    }

    /// The name it has when nobody chooses another one.
    pub fn usual_name(&self) -> String {
        let usual = match &self.nearby {
            Some(pretend) => Some(pretend.name.clone()),
            None => std::env::var("COMPUTERNAME").ok(),
        };
        usual.map(|n| tidy(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| "My PC".into())
    }

    /// Where this computer listens for the others.
    pub fn place(&self) -> (Ipv4Addr, u16) {
        match &self.nearby {
            Some(_) => (Ipv4Addr::LOCALHOST, 0),
            None => (Ipv4Addr::UNSPECIFIED, self.settings.get().pcs.port),
        }
    }

    /// Where it answers whoever looks for one that helps, when its door is at `port`. They cannot know that one, so they
    /// always ask in the same place.
    pub fn sign_at(&self, port: u16) -> u16 {
        if self.nearby.is_some() { port } else { link::PORT }
    }

    // The book --------------------------------------------------------------------------------------

    /// Everybody who is known, and what was said the last time.
    fn known(&self, role: &str) -> store::Result<Vec<(Pc, About)>> {
        self.db.read(|c| {
            let mut s = c.prepare("SELECT * FROM pcs WHERE role = ?1 ORDER BY created_at, id")?;
            let rows = s.query_map([role], |r| {
                let Some(key) = Key::read(&r.get::<_, String>("key")?) else { return Ok(None) };
                let pc = Pc {
                    id: r.get("id")?,
                    name: r.get("name")?,
                    address: r.get("address")?,
                    created_at: r.get("created_at")?,
                    seen_at: r.get("seen_at")?,
                    key,
                };
                Ok(Some((pc, serde_json::from_str(&r.get::<_, String>("about_json")?).unwrap_or_default())))
            })?;
            Ok(rows.filter_map(std::result::Result::transpose).collect::<std::result::Result<_, _>>()?)
        })
    }

    fn write(&self, role: &str, pc: &Pc, about: &About) -> store::Result<()> {
        let about = serde_json::to_string(about)?;
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO pcs(id, role, name, key, address, about_json, created_at, seen_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, address = excluded.address, about_json = excluded.about_json, seen_at = excluded.seen_at",
                params![pc.id, role, pc.name, pc.key.text(), pc.address, about, pc.created_at, pc.seen_at],
            )?;
            Ok(())
        })
    }

    /// Writes down what is known now about one that helps, unless it was taken away in the meantime.
    fn note(&self, id: &str) {
        let known = self.state().helpers.get(id).map(|h| (h.pc.clone(), h.about.clone()));
        if let Some((pc, about)) = known
            && let Err(e) = self.write("helper", &pc, &about)
        {
            tracing::error!("what is known about {} could not be written down: {e}", pc.name);
        }
    }

    // The main one ----------------------------------------------------------------------------------

    /// Begins to follow everybody who helps. Whatever still speaks of one that nobody knows any more is taken away.
    pub async fn start(self: &Arc<Self>) -> store::Result<()> {
        let helpers = self.known("helper")?;
        let accounts = self.registry.accounts()?;
        let strange = |id: &&str| id.starts_with(OTHER_PC) && !helpers.iter().any(|(pc, _)| pc.id == *id);
        for id in accounts.iter().map(|a| a.id.as_str()).filter(strange) {
            self.registry.remove_other_pc(id)?;
        }
        // An older copy of the settings may still give work to one that was taken away since.
        let settings = self.settings.get();
        let gone = |who: &str| of(who) != THIS_PC && !helpers.iter().any(|(pc, _)| pc.id == of(who));
        if settings.pcs.work.values().any(|who| gone(who)) {
            self.settings.change(|s| s.pcs.work.retain(|_, who| !gone(who)))?;
        }
        let main = self.known("main")?.pop();
        self.state().main = main.map(|(pc, _)| Main { pc, over: CancellationToken::new(), listens: 0 });
        for (pc, about) in helpers {
            self.take_in(pc, about).await?;
        }
        Ok(())
    }

    async fn take_in(self: &Arc<Self>, pc: Pc, about: About) -> store::Result<()> {
        let pass = self.pass.clone().into_bytes();
        let tunnel = Arc::new(Tunnel::open(&pc.address, self.identity()?, pc.key, pass).await?);
        let home = Home { off: Some(format!("The app is looking for {}.", pc.name)), ..Default::default() };
        self.registry.set_home(&pc.id, home);
        self.registry.set_other_pc(&pc.id, &pc.name, about.models.clone())?;
        let (id, stop, now) = (pc.id.clone(), self.closed.child_token(), Arc::new(Notify::new()));
        let helper =
            Helper { pc, about, reach: Reach::Looking, tunnel: tunnel.clone(), stop: stop.clone(), now: now.clone() };
        if let Some(before) = self.state().helpers.insert(id.clone(), helper) {
            before.stop.cancel();
        }
        let me = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = me.follow(&id, &tunnel, &now) => {}
                () = stop.cancelled() => {}
            }
        });
        Ok(())
    }

    /// Holds a line to one that helps, and tries again whenever it breaks. Where it is may have changed by then: a home
    /// network gives out its addresses anew.
    async fn follow(&self, id: &str, tunnel: &Tunnel, now: &Notify) {
        let (mut pause, mut moved) = (self.pace.again, false);
        loop {
            let begun = Instant::now();
            let why = self.listen(id, tunnel).await;
            if begun.elapsed() > self.pace.silence {
                pause = self.pace.again;
            }
            // Before anything else, whoever still waits for an answer from there has to know.
            tunnel.cut();
            self.lost(id, &why);
            let elsewhere = !matches!(tunnel.trouble(), None | Some(Trouble::Stranger | Trouble::OtherVersion));
            // One that answers from two addresses, and can be reached at neither, is not tried without a pause.
            moved = !moved && elsewhere && self.search(id, tunnel).await;
            if moved {
                continue;
            }
            tokio::select! {
                () = tokio::time::sleep(pause) => pause = (pause * 2).min(self.pace.seldom),
                () = now.notified() => pause = self.pace.again,
            }
        }
    }

    /// Hears the news from one that helps for as long as there are some, and says why they ended.
    async fn listen(&self, id: &str, tunnel: &Tunnel) -> String {
        let Some(name) = self.state().helpers.get(id).map(|h| h.pc.name.clone()) else { return String::new() };
        let ask = self.http.get(format!("http://127.0.0.1:{}/watch", tunnel.port)).bearer_auth(&self.pass).send();
        // Connecting alone may take as long as two computers have to greet each other.
        let response = match tokio::time::timeout(self.pace.silence, ask).await {
            Ok(Ok(response)) if response.status().is_success() => response,
            Ok(Ok(_)) => return off(&name, Some(Trouble::Stranger)),
            _ => return off(&name, tunnel.trouble()),
        };
        let mut news = Lines::new(response, self.pace.silence);
        while let Some(one) = news.next::<News>().await {
            match one {
                News::About(about) if about.protocol != PROTOCOL => return too_different(&name, &about.version),
                News::About(about) => self.learned(id, *about),
                News::Page => self.page(id),
            }
        }
        off(&name, None)
    }

    fn learned(&self, id: &str, mut about: About) {
        about.models.truncate(MOST_MODELS);
        let books = lock(&self.books);
        let (before, was) = {
            let mut state = self.state();
            let Some(helper) = state.helpers.get_mut(id) else { return };
            about.name = Some(tidy(&about.name)).filter(|n| !n.is_empty()).unwrap_or(helper.pc.name.clone());
            helper.pc.name.clone_from(&about.name);
            helper.pc.seen_at = Some(self.clock.now());
            (std::mem::replace(&mut helper.about, about.clone()), helper.reach.clone())
        };
        let (name, back) = (&about.name, was != Reach::On);
        // First its models are known, then it counts as there, and only then can one of them be chosen.
        let new = back || before.models != about.models || before.name != about.name;
        if new && let Err(e) = self.registry.set_other_pc(id, name, about.models.clone()) {
            tracing::error!("the models on {name} could not be written down: {e}");
        }
        if back {
            tracing::info!("{name} is there, with {} models", about.models.len());
            // What went wrong there before says nothing about now.
            for model in &about.models {
                if let Err(e) = self.registry.wake(&format!("{id}:{}", model.id)) {
                    tracing::warn!("{e}");
                }
            }
        }
        if let Some(helper) = self.state().helpers.get_mut(id) {
            helper.reach = Reach::On;
        }
        let busy = about.trying.as_ref().map(|title| {
            format!("Optimize is trying out {title} on {name}. The models there answer again when that is done.")
        });
        let home = Home { awake: about.awake.clone(), busy, off: None };
        let moved = self.registry.home(id) != home;
        self.registry.set_home(id, home);
        self.note(id);
        drop(books);
        self.tell(new, moved);
        if back {
            self.page(id);
            self.came.notify_one();
        }
    }

    fn lost(&self, id: &str, why: &str) {
        let off = Reach::Off(why.to_string());
        let books = lock(&self.books);
        let was = {
            let mut state = self.state();
            let Some(helper) = state.helpers.get_mut(id) else { return };
            let was = std::mem::replace(&mut helper.reach, off.clone());
            if was == Reach::On {
                helper.pc.seen_at = Some(self.clock.now());
            }
            was
        };
        if was == off {
            return;
        }
        if was == Reach::On {
            tracing::info!("{why}");
            self.note(id);
        }
        self.registry.set_home(id, Home { off: Some(why.into()), ..Default::default() });
        drop(books);
        self.tell(false, true);
        self.page(id);
    }

    /// Something is new on the page about it, and with what listens or reads aloud there.
    fn page(&self, id: &str) {
        self.hub.changed(&format!("local:{id}"));
        let work = &self.settings.get().pcs.work;
        if [Wishes::LISTEN, Wishes::READ].iter().any(|w| work.get(*w).is_some_and(|who| of(who) == id)) {
            self.hub.changed("voice");
        }
    }

    fn tell(&self, models: bool, moved: bool) {
        self.hub.changed("pcs");
        if models || moved {
            self.hub.changed("models");
            self.hub.changed("state");
        }
        if models {
            self.hub.changed("providers");
        }
    }

    /// Looks for one that is not where it was. True: it is somewhere else.
    async fn search(&self, id: &str, tunnel: &Tunnel) -> bool {
        let Some(mark) = self.state().helpers.get(id).map(|h| h.pc.key.mark()) else { return false };
        let Some(found) = self.ask_everybody().await.into_iter().find(|f| f.mark == mark) else { return false };
        let at = found.at.to_string();
        {
            let mut state = self.state();
            let Some(helper) = state.helpers.get_mut(id) else { return false };
            if helper.pc.address == at {
                return false;
            }
            tracing::info!("{} is at {at} now", helper.pc.name);
            helper.pc.address.clone_from(&at);
        }
        tunnel.moved(&at);
        let _books = lock(&self.books);
        self.note(id);
        true
    }

    async fn ask_everybody(&self) -> Vec<Found> {
        let places =
            self.nearby.as_ref().map(|n| lock(&n.places).iter().map(|at| (Ipv4Addr::LOCALHOST, *at)).collect());
        link::look(places, self.pace.look).await
    }

    /// Everybody in the network who helps, for somebody who wants to add one. The second word says whether it is one of ours.
    pub async fn look(&self) -> Result<Vec<(Found, bool)>> {
        let me = self.identity().map_err(faulty)?.key.mark();
        let found = self.ask_everybody().await;
        let ours: HashSet<String> = self.state().helpers.values().map(|h| h.pc.key.mark()).collect();
        let others = found.into_iter().filter(|f| f.mark != me);
        Ok(others.map(|f| (ours.contains(&f.mark), f)).map(|(ours, f)| (f, ours)).collect())
    }

    /// Tries at once to reach everybody who is not there.
    pub fn nudge(&self) {
        self.state().helpers.values().filter(|h| h.reach != Reach::On).for_each(|h| h.now.notify_one());
    }

    /// Pairs with one that shows a code. One that was known already keeps everything that was said about it.
    pub async fn add(self: &Arc<Self>, at: &str, code: &str) -> Result<Pc> {
        let at = at.trim();
        if at.is_empty() || code.trim().is_empty() {
            return Err(Failure::invalid("Two things are needed: where the other PC is, and the code that it shows."));
        }
        let me = self.identity().map_err(faulty)?;
        let (key, name) = link::pair(at, &me, code, &self.name()).await.map_err(|why| not_paired(at, why))?;
        let now = self.clock.now();
        let before = self.known("helper").map_err(faulty)?.into_iter().find(|(pc, _)| pc.key == key);
        let name = Some(tidy(&name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Another PC".into());
        let (pc, about) = match before {
            Some((pc, about)) => (Pc { name, address: at.into(), ..pc }, about),
            None => {
                let id = new_id(OTHER_PC.trim_end_matches('_'));
                (Pc { id, name, address: at.into(), created_at: now, seen_at: None, key }, About::default())
            }
        };
        self.write("helper", &pc, &about).map_err(faulty)?;
        self.db.audit(now, "pc_added", &json!({ "pc": pc.id, "name": pc.name })).map_err(faulty)?;
        self.take_in(pc.clone(), about).await.map_err(faulty)?;
        self.tell(true, true);
        Ok(pc)
    }

    /// Takes one away that helped. It is told, if it is there.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let there = self.call(id, Method::DELETE, "/main", None, vec![]);
        let _ = tokio::time::timeout(Duration::from_secs(3), there).await;
        let helper = {
            let _books = lock(&self.books);
            let helper = self.state().helpers.remove(id).ok_or_else(gone)?;
            self.db.write(|tx| Ok(tx.execute("DELETE FROM pcs WHERE id = ?1", [id])?)).map_err(faulty)?;
            self.registry.remove_other_pc(id).map_err(faulty)?;
            helper
        };
        helper.stop.cancel();
        helper.tunnel.cut();
        if self.settings.get().pcs.work.values().any(|who| of(who) == id) {
            self.settings.change(|s| s.pcs.work.retain(|_, who| of(who) != id)).map_err(faulty)?;
            self.hub.changed("settings");
        }
        let now = self.clock.now();
        self.db.audit(now, "pc_removed", &json!({ "pc": id, "name": helper.pc.name })).map_err(faulty)?;
        self.tell(true, true);
        Ok(())
    }

    /// Everybody who helps, as the page shows them.
    pub fn helpers(&self) -> Vec<Value> {
        let one = |h: &Helper| {
            let mut out = json!(h.pc);
            let how = json!(h.reach);
            (out["state"], out["why"]) = (how["state"].clone(), how["why"].clone());
            out["about"] = json!(h.about);
            out
        };
        let mut all: Vec<_> = self.state().helpers.values().map(|h| (h.pc.created_at, one(h))).collect();
        all.sort_by_key(|(at, _)| *at);
        all.into_iter().map(|(_, one)| one).collect()
    }

    pub fn name_of(&self, id: &str) -> Option<String> {
        self.state().helpers.get(id).map(|h| h.pc.name.clone())
    }

    /// Whether another computer had models the last time it was there.
    pub fn had_models(&self) -> bool {
        self.state().helpers.values().any(|h| !h.about.models.is_empty())
    }

    /// Whether some model on another computer can answer.
    pub fn is_ready(&self) -> bool {
        let able = |h: &Helper| h.reach == Reach::On && h.about.models.iter().any(|m| m.skip.is_none());
        self.state().helpers.values().any(able)
    }

    /// The computer that the user has chosen for this work, if it is another one and if it is there.
    pub fn chosen(&self, work: &str) -> Option<String> {
        let settings = self.settings.get();
        let who = of(settings.pcs.work.get(work)?);
        self.state().helpers.get(who).filter(|h| h.reach == Reach::On).map(|h| h.pc.id.clone())
    }

    /// Name and address of one that is there.
    fn way(&self, id: &str) -> Result<(String, String)> {
        let state = self.state();
        let helper = state.helpers.get(id).ok_or_else(gone)?;
        match &helper.reach {
            Reach::On => Ok((helper.pc.name.clone(), format!("http://127.0.0.1:{}", helper.tunnel.port))),
            Reach::Off(why) => Err(Failure::failed(why)),
            Reach::Looking => Err(Failure::failed(format!("The app is looking for {}.", helper.pc.name))),
        }
    }

    /// Asks one that helps for something, and gives back whatever it answers.
    pub async fn call(
        &self,
        id: &str,
        method: Method,
        path: &str,
        kind: Option<&str>,
        body: Vec<u8>,
    ) -> Result<Response> {
        let (name, base) = self.way(id)?;
        let mut ask = self.http.request(method, format!("{base}{path}")).bearer_auth(&self.pass).timeout(CALL);
        if let Some(kind) = kind {
            ask = ask.header(reqwest::header::CONTENT_TYPE, kind);
        }
        ask.body(body).send().await.map_err(|_| Failure::failed(off(&name, None)))
    }

    /// The same for what the engine wants to know itself.
    async fn ask(&self, id: &str, path: &str, kind: &str, body: Vec<u8>) -> Result<Response> {
        let response = self.call(id, Method::POST, path, Some(kind), body).await?;
        if response.status().is_success() { Ok(response) } else { Err(way::complaint(response).await) }
    }

    /// Gives the next turn at a model on another computer, which loads it first if it has to.
    pub async fn ready(
        &self,
        id: &str,
        model: &str,
        cancel: &CancellationToken,
        told: &(dyn Fn(&str) + Send + Sync),
    ) -> std::result::Result<Turn, ProviderError> {
        let failed = |why: String| ProviderError::not_sent(ErrorKind::LocalModelFailed, why);
        let (name, base) = self.way(id).map_err(|e| failed(e.message))?;
        let work = async {
            let ask = self.http.post(format!("{base}/turn")).bearer_auth(&self.pass).json(&json!({ "model": model }));
            let response = ask.send().await.map_err(|_| failed(off(&name, None)))?;
            if !response.status().is_success() {
                return Err(failed(format!("{name}: {}", way::complaint(response).await.message)));
            }
            let mut news = Lines::new(response, self.pace.silence);
            loop {
                match news.next::<TurnNews>().await {
                    Some(TurnNews::Told(what)) => told(&format!("{name}: {what}")),
                    Some(TurnNews::Ready(turn)) => {
                        let address = format!("{base}/turn/{turn}");
                        return Ok(Turn::new(address, self.pass.clone(), name.clone(), news));
                    }
                    Some(TurnNews::Ended(why)) => return Err(failed(format!("{name}: {why}"))),
                    None => return Err(failed(off(&name, None))),
                }
            }
        };
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(ProviderError::not_sent(ErrorKind::Cancelled, "Stopped.")),
            turn = work => turn,
        }
    }

    // Speaking and listening on another computer. How it is done is decided here, whatever the settings there say.

    pub async fn hear(&self, id: &str, sound: Vec<u8>, how: &Voice) -> Result<String> {
        let how = serde_json::to_string(how).map_err(|e| faulty(e.into()))?;
        let mut path = Url::parse("http://x/voice/hear").map_err(|e| Failure::failed(e.to_string()))?;
        path.query_pairs_mut().append_pair("how", &how);
        let path = format!("{}?{}", path.path(), path.query().unwrap_or_default());
        let answer = self.ask(id, &path, "audio/wav", sound).await?;
        let answer: Value = answer.json().await.map_err(|e| Failure::failed(e.to_string()))?;
        Ok(answer["text"].as_str().unwrap_or_default().to_string())
    }

    pub async fn say(&self, id: &str, text: &str, how: &Voice) -> Result<Vec<u8>> {
        let body = json!({ "text": text, "how": how }).to_string().into_bytes();
        let sound = self.ask(id, "/voice/say", "application/json", body).await?.bytes().await;
        Ok(sound.map_err(|e| Failure::failed(e.to_string()))?.to_vec())
    }

    /// Turns texts into numbers there, so that they are found by their meaning. The first word is the model.
    pub async fn numbers(&self, id: &str, texts: &[String]) -> Result<(String, Vec<Numbers>)> {
        let body = json!({ "texts": texts }).to_string().into_bytes();
        let answer = self.ask(id, "/meaning", "application/json", body).await?.bytes().await;
        let answer: Value =
            serde_json::from_slice(&answer.map_err(|e| Failure::failed(e.to_string()))?).unwrap_or_default();
        let numbers = answer["numbers"].as_array().into_iter().flatten().map(|n| Numbers::from_text(n.as_str()?));
        let numbers: Option<Vec<Numbers>> = numbers.collect();
        match (answer["model"].as_str(), numbers) {
            (Some(model), Some(numbers)) if numbers.len() == texts.len() => Ok((model.to_string(), numbers)),
            _ => Err(Failure::failed("The other PC sent no numbers.")),
        }
    }

    /// For the rest of it: what there is, bringing what is missing, getting ready.
    pub async fn voice(&self, id: &str, what: &str, body: &Value) -> Result<Value> {
        let answer = self.ask(id, &format!("/voice/{what}"), "application/json", body.to_string().into_bytes()).await?;
        let answer = answer.bytes().await.map_err(|e| Failure::failed(e.to_string()))?;
        Ok(serde_json::from_slice(&answer).unwrap_or(Value::Null))
    }

    // One that helps -------------------------------------------------------------------------------

    /// What this computer tells the one that it helps.
    pub async fn about(&self) -> About {
        let (models, awake, trying) = self.local.offers();
        let version = domain::brand::VERSION.into();
        About {
            protocol: PROTOCOL,
            version,
            name: self.name(),
            models,
            awake,
            trying,
            machine: self.local.machine(false).await,
        }
    }

    /// What it answers to whoever looks for one that helps.
    pub fn sign(&self, port: u16) -> Sign {
        let mark = self.state().me.as_ref().map(|me| me.key.mark()).unwrap_or_default();
        Sign { name: self.name(), port, mark, open: self.open_code().is_some_and(|c| !c.is_lost()) }
    }

    /// Makes a code for the main computer. The one before is worth nothing then.
    pub fn invite(&self) {
        let text = new_secret("")[..12].to_string();
        self.state().code = Some(Code { text, until: self.clock.now() + CODE, tries: 0 });
        self.hub.changed("pcs");
    }

    pub fn open_code(&self) -> Option<Code> {
        let now = self.clock.now();
        self.state().code.clone().filter(|c| c.until > now)
    }

    pub fn forget_code(&self) {
        self.state().code = None;
        self.hub.changed("pcs");
    }

    /// The computer that this one helps, and whether it listens now.
    pub fn main(&self) -> Option<(Pc, bool)> {
        self.state().main.as_ref().map(|m| (m.pc.clone(), m.listens > 0))
    }

    /// Whether this is the main computer, and what ends when it no longer is.
    pub fn is_main(&self, key: &Key) -> Option<CancellationToken> {
        self.state().main.as_ref().filter(|m| m.pc.key == *key).map(|m| m.over.clone())
    }

    /// The main computer hears the news from now on, for as long as what comes back lives.
    pub fn listens(self: &Arc<Self>, key: &Key) -> Listening {
        self.count(key, 1);
        Listening { of: self.clone(), key: *key }
    }

    fn count(&self, key: &Key, by: isize) {
        let _books = lock(&self.books);
        let changed = {
            let mut state = self.state();
            let Some(main) = state.main.as_mut().filter(|m| m.pc.key == *key) else { return };
            let before = main.listens;
            main.listens = before.saturating_add_signed(by);
            main.pc.seen_at = Some(self.clock.now());
            ((before == 0) != (main.listens == 0)).then(|| main.pc.clone())
        };
        if let Some(pc) = changed {
            if let Err(e) = self.write("main", &pc, &About::default()) {
                tracing::warn!("when the main PC was here could not be written down: {e}");
            }
            self.hub.changed("pcs");
        }
    }

    /// This computer no longer helps the main one, which has to be let in again before it can ask for anything.
    pub fn forget_main(&self) -> store::Result<()> {
        let _books = lock(&self.books);
        let Some(main) = self.state().main.take() else { return Ok(()) };
        main.over.cancel();
        self.db.write(|tx| Ok(tx.execute("DELETE FROM pcs WHERE role = 'main'", [])?))?;
        self.db.audit(self.clock.now(), "main_pc_removed", &json!({ "name": main.pc.name }))?;
        self.hub.changed("pcs");
        Ok(())
    }

    /// The end of the app.
    pub fn close(&self) {
        self.closed.cancel();
        let there: Vec<String> = {
            let mut state = self.state();
            let on = state.helpers.values_mut().filter(|h| h.reach == Reach::On);
            on.map(|h| {
                h.pc.seen_at = Some(self.clock.now());
                h.pc.id.clone()
            })
            .collect()
        };
        there.iter().for_each(|id| self.note(id));
        self.state().helpers.clear();
    }
}

/// The computer in something like "pc_1" or "pc_1:model:q4_k_m".
fn of(who: &str) -> &str {
    who.split(':').next().unwrap_or_default()
}

fn gone() -> Failure {
    Failure::new(FailureKind::NotFound, "This one is no longer in the list of your PCs.")
}

/// The main computer hears the news.
pub struct Listening {
    of: Arc<Pcs>,
    key: Key,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.of.count(&self.key, -1);
    }
}

impl Keeper for Pcs {
    fn knows(&self, key: &Key) -> bool {
        self.is_main(key).is_some()
    }

    fn code(&self) -> Option<link::Code> {
        self.open_code().map(|c| link::Code { lost: c.is_lost(), text: c.text })
    }

    fn wrong(&self) {
        if let Some(code) = &mut self.state().code {
            code.tries += 1;
        }
        self.hub.changed("pcs");
    }

    fn paired(&self, code: &str, key: Key, name: &str) -> Option<String> {
        let now = self.clock.now();
        let _books = lock(&self.books);
        self.state().code.take_if(|c| c.text == code && c.until > now && !c.is_lost())?;
        let name = Some(tidy(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Your main PC".into());
        let id = new_id(OTHER_PC.trim_end_matches('_'));
        let pc = Pc { id, name, address: String::new(), created_at: now, seen_at: Some(now), key };
        let kept = self
            .db
            .write(|tx| Ok(tx.execute("DELETE FROM pcs WHERE role = 'main'", [])?))
            .and_then(|_| self.write("main", &pc, &About::default()))
            .and_then(|()| self.db.audit(now, "main_pc_added", &json!({ "name": pc.name })));
        if let Err(e) = kept {
            tracing::error!("the main PC could not be written down: {e}");
            return None;
        }
        tracing::info!("this computer helps {} from now on", pc.name);
        let before = self.state().main.replace(Main { pc, over: CancellationToken::new(), listens: 0 });
        if let Some(before) = before {
            before.over.cancel();
        }
        self.hub.changed("pcs");
        Some(self.name())
    }
}

#[cfg(test)]
mod tests;
