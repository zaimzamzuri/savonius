//! The page beside the chat: which one it is, when it is loaded again, and what the user points at. There is one at a time
//! in the whole app, for the chat that the window shows.
//!
//! While an agent of that chat has a page open, it is that one, and the user looks on. Otherwise it is a page of their own.

use crate::desk::Desk;
use crate::projects::Project;
use crate::shelf::{Artifact, Owner};
use domain::ids::new_id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use store::Result;
use tokio::net::TcpStream;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;
use tools::browser::site::Site;
use tools::browser::view::{Act, AgentPage, Done, Film, Picture, Room, View};
use tools::web::is_local;
use tools::{Failure, Url, short};

/// So often it looks whether something changed.
const PULSE: Duration = Duration::from_millis(400);
/// So long after the last one looked on, the page is closed.
const ALONE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });
/// Files often change several at a time. The page is loaded again once that is over.
const CALM: Duration = Duration::from_millis(600);
/// While the user types and clicks, the page is not taken from under their hands.
const BUSY: Duration = Duration::from_secs(3);
/// So long after the user did something on their own page, no page of an agent takes its place by itself.
const THEIRS: Duration = Duration::from_secs(20);
/// A program on this computer answers at once, or not at all.
const PATIENCE: Duration = Duration::from_millis(400);
/// What the user points at is kept as a file of this kind until a question takes it along.
pub const POINTED: &str = "application/x-pointed+json";

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whose page is shown.
#[derive(Debug, Clone, Default, PartialEq)]
enum Which {
    #[default]
    Own,
    /// Of the agent that works for this run on this task. The task is empty for the run itself.
    Agent(String, String),
}

impl Which {
    fn id(&self) -> String {
        match self {
            Self::Own => "own".into(),
            Self::Agent(owner, agent) => format!("{owner}/{agent}"),
        }
    }
    fn read(id: &str) -> Self {
        id.split_once('/').map_or(Self::Own, |(owner, agent)| Self::Agent(owner.into(), agent.into()))
    }
    fn of(page: &AgentPage) -> Self {
        Self::Agent(page.owner.clone(), page.agent.clone())
    }
}

/// Somewhere to go: a program that runs here, or a page in the folder of the project.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub url: String,
    pub title: String,
    /// The page of the project that it is.
    pub file: Option<String>,
}

/// What the window wants to show.
#[derive(Debug, Clone, Deserialize)]
pub struct Wish {
    pub conversation_id: Option<String>,
    /// For a chat that has not begun yet. Otherwise the project of the chat counts.
    pub project_id: Option<String>,
    /// What was open for this project the last time.
    pub address: Option<String>,
    pub room: Room,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Change {
    pub room: Option<Room>,
    /// The window is hidden, so nobody can see the page.
    pub quiet: Option<bool>,
    /// "own", or the id of an agent's page.
    pub page: Option<String>,
    pub conversation_id: Option<String>,
}

pub struct Live {
    desk: Arc<Desk>,
    now: Arc<Mutex<Option<Arc<Pane>>>>,
}

impl Live {
    pub fn new(desk: Arc<Desk>) -> Self {
        Self { desk, now: Arc::default() }
    }

    /// Opens the page beside the chat, or takes up the one that is there for the same project.
    pub fn open(&self, wish: Wish) -> Result<Reader> {
        let project = match &wish.conversation_id {
            Some(id) => self.desk.chats.get(id)?.project_id,
            None => wish.project_id.clone(),
        };
        let project = project.map(|id| self.desk.projects.get(&id)).transpose()?.map(Arc::new);
        let id = project.as_ref().map(|p| p.id.clone());
        let mut now = held(&self.now);
        if let Some(pane) = now.as_ref().filter(|p| p.project_id() == id.as_deref() && !p.end.is_cancelled()) {
            {
                let mut face = held(&pane.face);
                (face.conversation, face.room, face.quiet) = (wish.conversation_id, wish.room, false);
                face.refit = true;
            }
            pane.nudge.notify_one();
            return Ok(Reader::new(pane));
        }
        if let Some(before) = now.take() {
            before.close();
        }
        let pane = Arc::new(Pane::new(self.desk.clone(), project, wish));
        *now = Some(pane.clone());
        let reader = Reader::new(&pane);
        tokio::spawn(run(pane, self.now.clone()));
        Ok(reader)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Pane>> {
        held(&self.now).clone().filter(|p| p.id == id && !p.end.is_cancelled())
    }

    pub fn close(&self) {
        if let Some(pane) = held(&self.now).take() {
            pane.close();
        }
    }

    /// The chats in which an agent has a page open.
    pub fn chats(&self) -> Vec<String> {
        let open = self.desk.toolbox.browsers.agents();
        let mut out: Vec<String> = open.iter().filter_map(|a| chat_of(&self.desk, &a.owner).0).collect();
        out.sort();
        out.dedup();
        out
    }
}

/// The chat and the project behind an owner, which is a run, or the chat itself.
fn chat_of(desk: &Desk, owner: &str) -> (Option<String>, Option<String>) {
    let run = desk.db.read(|c| {
        store::optional(c.query_row("SELECT conversation_id, project_id FROM runs WHERE id = ?1", [owner], |r| {
            Ok((r.get(0)?, r.get(1)?))
        }))
    });
    run.ok().flatten().unwrap_or_else(|| (Some(owner.to_string()), None))
}

/// What the window shows, and what is to be shown.
struct Face {
    conversation: Option<String>,
    room: Room,
    quiet: bool,
    /// The place may have another size now.
    refit: bool,
    view: Option<Arc<View>>,
    shows: Which,
    /// What the user chose, as long as there is something to choose from.
    wanted: Option<Which>,
    agents: Vec<AgentPage>,
    places: Vec<Place>,
    /// Where the user's own page begins, if something is there.
    last: Option<Url>,
    starting: bool,
    /// Why there is no page at all.
    trouble: Option<String>,
    /// When the user last did something on the page.
    used: Option<Instant>,
    /// Since when it no longer fits the files.
    stale: Option<Instant>,
    /// How often files of the project had been changed when it was last loaded.
    counted: u64,
    readers: usize,
    left: Instant,
}

impl Face {
    fn used_within(&self, time: Duration) -> bool {
        self.used.is_some_and(|t| t.elapsed() < time)
    }

    /// The page that should be shown now.
    fn choice(&self) -> Which {
        let there = |w: &&Which| **w == Which::Own || self.agents.iter().any(|a| Which::of(a) == **w);
        if let Some(wanted) = self.wanted.as_ref().filter(there) {
            return wanted.clone();
        }
        match self.agents.last() {
            // It does not jump from one agent to the next.
            Some(_) if self.shows != Which::Own && there(&&self.shows) => self.shows.clone(),
            Some(page) if !self.used_within(THEIRS) => Which::of(page),
            _ => Which::Own,
        }
    }
}

pub struct Pane {
    pub id: String,
    desk: Arc<Desk>,
    project: Option<Arc<Project>>,
    /// Its folder, as pages.
    site: Option<Arc<Site>>,
    film: Arc<Film>,
    face: Mutex<Face>,
    /// Only one at a time decides which page is there.
    turn: tokio::sync::Mutex<()>,
    nudge: Notify,
    end: CancellationToken,
}

/// Looks after the pane as long as somebody sees it.
async fn run(pane: Arc<Pane>, now: Arc<Mutex<Option<Arc<Pane>>>>) {
    loop {
        pane.look();
        pane.arrange().await;
        pane.keep_up().await;
        tokio::select! {
            _ = pane.end.cancelled() => return,
            _ = pane.nudge.notified() => {}
            _ = sleep(PULSE) => {}
        }
        let mut now = held(&now);
        let alone = {
            let face = held(&pane.face);
            face.readers == 0 && face.left.elapsed() > ALONE
        };
        // Another one that took its place has closed it already.
        if alone && now.as_ref().is_some_and(|p| Arc::ptr_eq(p, &pane)) {
            *now = None;
            pane.close();
            return;
        }
    }
}

impl Pane {
    fn new(desk: Arc<Desk>, project: Option<Arc<Project>>, wish: Wish) -> Self {
        let folder = project.as_ref().and_then(|p| Some((p.workspace().ok()?, &p.name)));
        let site = folder.map(|(folder, name)| Arc::new(Site::new(folder, name)));
        // A page of the internet is not opened again by itself.
        let last = wish.address.and_then(|a| Url::parse(&a).ok()).filter(is_local);
        let face = Face {
            conversation: wish.conversation_id,
            room: wish.room,
            quiet: false,
            refit: false,
            view: None,
            shows: Which::Own,
            wanted: None,
            agents: vec![],
            places: vec![],
            last,
            starting: true,
            trouble: None,
            used: None,
            stale: None,
            counted: 0,
            readers: 0,
            left: Instant::now(),
        };
        Self {
            id: new_id("live"),
            desk,
            project,
            site,
            film: Film::new(),
            face: Mutex::new(face),
            turn: tokio::sync::Mutex::default(),
            nudge: Notify::new(),
            end: CancellationToken::new(),
        }
    }

    fn project_id(&self) -> Option<&str> {
        self.project.as_ref().map(|p| p.id.as_str())
    }

    fn close(&self) {
        self.end.cancel();
        if let Some(view) = held(&self.face).view.take() {
            view.let_go();
        }
        self.desk.toolbox.browsers.end_for_user();
    }

    /// Everything there is to show besides the picture.
    pub fn state(&self) -> Value {
        let face = held(&self.face);
        let shown = face.view.as_ref().map(|v| v.shown());
        let file = shown.as_ref().and_then(|s| self.file_of(&s.url));
        let local = shown.as_ref().and_then(|s| Url::parse(&s.url).ok()).is_some_and(|u| is_local(&u));
        let agents = face.agents.iter().map(|a| json!({ "id": Which::of(a).id(), "url": a.url, "title": a.title }));
        json!({
            "id": self.id, "page": face.shows.id(), "shown": shown, "file": file, "local": local,
            "agents": agents.collect::<Vec<_>>(), "places": face.places,
            "starting": face.starting, "trouble": face.trouble,
        })
    }

    fn file_of(&self, url: &str) -> Option<String> {
        self.site.as_ref()?.file_of(&Url::parse(url).ok()?)
    }

    fn view(&self) -> tools::Result<Arc<View>> {
        let view = held(&self.face).view.clone();
        view.ok_or_else(|| Failure::invalid("No page is open."))
    }

    fn put(&self, which: Which, view: Option<Arc<View>>) {
        let before = {
            let mut face = held(&self.face);
            face.shows = which;
            std::mem::replace(&mut face.view, view.clone())
        };
        if let Some(before) = before
            && view.is_none_or(|v| !Arc::ptr_eq(&v, &before))
        {
            before.let_go();
        }
        self.film.tell();
    }

    // Which page ---------------------------------------------------------------------------------

    /// What there is to show now: pages of agents of this chat, programs of this project that run, and pages in its folder.
    fn look(&self) {
        let conversation = held(&self.face).conversation.clone();
        let mut whose = HashMap::new();
        let mut of = |owner: &str| -> (Option<String>, Option<String>) {
            whose.entry(owner.to_string()).or_insert_with(|| chat_of(&self.desk, owner)).clone()
        };
        let mut agents = self.desk.toolbox.browsers.agents();
        agents.retain(|a| conversation.is_some() && of(&a.owner).0 == conversation);
        let mut places: Vec<Place> = Vec::new();
        let mut add = |url: String, title: &str, file: Option<String>| {
            if places.len() < 12 && !places.iter().any(|p| p.url == url) {
                places.push(Place { url, title: short(title, 120), file });
            }
        };
        if let Some(project) = self.project_id() {
            let mut programs = self.desk.toolbox.processes.list();
            programs.retain(|p| p.running && of(&p.owner).1.as_deref() == Some(project));
            programs.iter().for_each(|p| addresses(&p.output).into_iter().for_each(|url| add(url, &p.title, None)));
        }
        for url in self.site.iter().flat_map(|s| s.starts()) {
            let file = self.file_of(&url);
            add(url, "", file);
        }
        let new = {
            let mut face = held(&self.face);
            // Once the agent is done, the user's own page begins where its page was.
            if let Some(url) = agents.last().and_then(|a| Url::parse(&a.url).ok()).filter(is_local) {
                face.last = Some(url);
            }
            if agents.is_empty() {
                face.wanted = None;
            }
            let new = face.agents != agents || face.places != places;
            (face.agents, face.places) = (agents, places);
            new
        };
        if new {
            self.film.tell();
        }
    }

    /// Shows the page that should be there now.
    async fn arrange(&self) {
        let (which, done, refit) = {
            let mut face = held(&self.face);
            if face.quiet {
                return;
            }
            let which = face.choice();
            let same = which == face.shows && (face.view.is_some() || face.trouble.is_some());
            (which, same, std::mem::take(&mut face.refit))
        };
        let result = match &which {
            _ if done && !refit => Ok(()),
            _ if done => self.fit().await,
            Which::Own => self.own(None).await,
            Which::Agent(owner, agent) => {
                let _turn = self.turn.lock().await;
                self.put(which.clone(), None);
                let view = self.desk.toolbox.browsers.of_agent(owner, agent, &self.film);
                self.put(which.clone(), view.map(Arc::new));
                self.fit().await
            }
        };
        let new = {
            let mut face = held(&self.face);
            let was = (face.starting, face.trouble.clone());
            face.starting = false;
            if let Err(e) = result {
                face.trouble = Some(e.message);
            }
            was != (face.starting, face.trouble.clone())
        };
        if new {
            self.film.tell();
        }
    }

    async fn fit(&self) -> tools::Result<()> {
        let (view, room, quiet) = {
            let face = held(&self.face);
            (face.view.clone(), face.room, face.quiet)
        };
        match view {
            Some(view) if quiet => view.rest(),
            Some(view) => view.fit(&room).await?,
            None => {}
        }
        Ok(())
    }

    /// Shows the user's own page. `to`: where it goes from there.
    async fn own(&self, to: Option<Url>) -> tools::Result<()> {
        let ready = {
            let _turn = self.turn.lock().await;
            self.prepare(to).await?
        };
        // Without holding anything up: a page may take its time, and the user may want another one.
        let Some((view, to)) = ready else { return Ok(()) };
        let hosts = self.desk.settings.get().tools.hosts.clone();
        view.go(&to, &hosts, self.site.clone()).await
    }

    /// The browser for the user's page, and the address it has to go to. None: it may stay as it is, or there is nothing
    /// that could be shown.
    async fn prepare(&self, to: Option<Url>) -> tools::Result<Option<(Arc<View>, Url)>> {
        let browsers = &self.desk.toolbox.browsers;
        let mut view = held(&self.face).view.clone().filter(|v| v.is_own());
        if view.is_none() {
            self.put(Which::Own, None);
            view = browsers.again_for_user(&self.film).map(Arc::new);
        }
        let to = match to {
            None if view.is_none() => self.begin().await,
            to => to,
        };
        // Where pages of the internet were open, none of this computer is.
        let used_up = |v: &Arc<View>| v.is_gone() || to.as_ref().is_some_and(|t| is_local(t) && v.was_outside());
        if view.as_ref().is_some_and(used_up) {
            view = None;
        }
        if view.is_none() && to.is_some() {
            self.put(Which::Own, None);
            held(&self.face).starting = true;
            self.film.tell();
            let made = browsers.for_user(&self.desk.settings.get().tools.browser, &self.film).await;
            held(&self.face).starting = false;
            let made = made?;
            if self.end.is_cancelled() {
                browsers.end(&made);
                return Ok(None);
            }
            view = Some(Arc::new(made));
        }
        self.put(Which::Own, view.clone());
        self.fit().await?;
        self.loaded();
        Ok(view.zip(to))
    }

    /// Where the user's own page begins.
    async fn begin(&self) -> Option<Url> {
        let (last, first) = {
            let face = held(&self.face);
            (face.last.clone(), face.places.first().and_then(|p| Url::parse(&p.url).ok()))
        };
        if let Some(last) = last {
            let of_folder = self.site.as_ref().filter(|s| s.holds(&last));
            let there = match of_folder {
                Some(site) => site.file_of(&last).is_some(),
                None => answers(&last).await,
            };
            if there {
                return Some(last);
            }
        }
        first
    }

    // Loading again ------------------------------------------------------------------------------

    /// Whatever has changed until now is on the page.
    fn loaded(&self) {
        let count = self.project_id().map_or(0, |p| self.desk.toolbox.changes(p));
        let mut face = held(&self.face);
        (face.stale, face.counted) = (None, count);
    }

    /// Loads the user's page again when the files behind it have changed, or when the program behind it is there at last.
    async fn keep_up(&self) {
        let view = {
            let face = held(&self.face);
            face.view.clone().filter(|v| v.is_own() && !v.is_gone() && !face.quiet)
        };
        let Some(view) = view else { return };
        let shown = view.shown();
        let Ok(url) = Url::parse(&shown.url) else { return };
        if !is_local(&url) || shown.loading || shown.asks.is_some() {
            return;
        }
        let of_folder = self.site.as_ref().filter(|s| s.holds(&url));
        if shown.trouble.is_some() {
            // Whatever else is wrong with it does not go away by trying again and again.
            if shown.waits && answers(&url).await {
                self.again(&view).await;
            }
            return;
        }
        let different = match of_folder {
            Some(site) => site.changed(),
            None => {
                let count = self.project_id().map_or(0, |p| self.desk.toolbox.changes(p));
                let new = std::mem::replace(&mut held(&self.face).counted, count) != count;
                // A server that is made for this tells the page itself.
                new && !view.looks_after_itself()
            }
        };
        let ready = {
            let mut face = held(&self.face);
            if different {
                face.stale = Some(Instant::now());
            }
            face.stale.is_some_and(|t| t.elapsed() >= CALM) && !face.used_within(BUSY)
        };
        if ready && self.desk.settings.get().tools.live_reload {
            self.again(&view).await;
        }
    }

    async fn again(&self, view: &View) {
        self.loaded();
        if let Err(e) = view.reload().await {
            tracing::debug!("the live view could not be loaded again: {}", e.message);
        }
    }

    // What the user does -------------------------------------------------------------------------

    pub async fn change(&self, c: Change) -> tools::Result<()> {
        let refit = c.room.is_some() || c.quiet.is_some();
        {
            let mut face = held(&self.face);
            face.room = c.room.unwrap_or(face.room);
            face.quiet = c.quiet.unwrap_or(face.quiet);
            if let Some(page) = &c.page {
                face.wanted = Some(Which::read(page));
            }
            if c.conversation_id.is_some() {
                face.conversation = c.conversation_id;
            }
        }
        let done = if refit { self.fit().await } else { Ok(()) };
        self.nudge.notify_one();
        done
    }

    /// Goes to what the user typed, on their own page.
    pub async fn go(&self, text: &str) -> tools::Result<()> {
        let to = address(text, self.site.as_deref())?;
        {
            let mut face = held(&self.face);
            (face.wanted, face.trouble, face.used) = (Some(Which::Own), None, Some(Instant::now()));
        }
        let done = self.own(Some(to)).await;
        if let Err(e) = &done {
            let mut face = held(&self.face);
            if face.view.is_none() {
                face.trouble = Some(e.message.clone());
            }
        }
        self.film.tell();
        done
    }

    /// Loads the page again. One that broke down gets a new browser.
    pub async fn reload(&self) -> tools::Result<()> {
        let view = {
            let mut face = held(&self.face);
            face.trouble = None;
            face.view.clone()
        };
        match view {
            Some(view) if view.is_gone() && view.is_own() => self.go(&view.shown().url).await,
            Some(view) => {
                self.loaded();
                view.reload().await
            }
            None => {
                self.nudge.notify_one();
                Ok(())
            }
        }
    }

    pub async fn step(&self, by: i64) -> tools::Result<()> {
        self.view()?.step(by).await
    }

    pub fn stop(&self) -> tools::Result<()> {
        self.view().map(|v| v.stop())
    }

    pub async fn act(&self, acts: &[Act]) -> tools::Result<Done> {
        if acts.iter().any(|a| !matches!(a, Act::Move { .. })) {
            held(&self.face).used = Some(Instant::now());
        }
        self.view()?.act(acts).await
    }

    pub async fn pick(&self, entry: usize) -> tools::Result<()> {
        self.view()?.pick(entry).await
    }

    pub fn answer(&self, yes: bool, text: &str) -> tools::Result<()> {
        self.view()?.answer(yes, text)
    }

    pub async fn marked(&self, take: bool) -> tools::Result<String> {
        self.view()?.marked(take).await
    }

    pub fn dismiss(&self) -> tools::Result<()> {
        self.view().map(|v| v.dismiss())
    }

    /// What is under the pointer: its name and its place.
    pub async fn at(&self, x: f64, y: f64) -> tools::Result<Option<Value>> {
        Ok(self.view()?.at(x, y, false).await)
    }

    /// Keeps what the user points at, so that it can go along with a question like a file.
    pub async fn point(&self, x: f64, y: f64) -> tools::Result<Artifact> {
        let found = self.view()?.at(x, y, true).await;
        let mut found = found.ok_or_else(|| Failure::invalid("There is nothing here that an agent could find."))?;
        found["file"] = json!(found["url"].as_str().and_then(|u| self.file_of(u)));
        let kept = self.desk.shelf.add(&Owner::default(), &label(&found), POINTED, found.to_string().as_bytes());
        kept.map_err(|e| Failure::failed(e.to_string()))
    }
}

/// button "Buy now"
fn label(found: &Value) -> String {
    let word = |key: &str| short(found[key].as_str().unwrap_or(""), 60);
    match word("name") {
        name if name.is_empty() => word("kind"),
        name => format!("{} \"{name}\"", word("kind")),
    }
}

/// What the user points at, for a model. Everything in it comes from the page, so each part stays on its own line.
pub fn in_words(bytes: &[u8]) -> String {
    let v: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let word = |key: &str, most: usize| short(v[key].as_str().unwrap_or(""), most);
    let number = |key: &str| v[key].as_f64().unwrap_or(0.0).round();
    let titled = |text: String, title: String| if title.is_empty() { text } else { format!("{text} (\"{title}\")") };
    let looks = v["looks"].as_object().into_iter().flatten();
    let looks: Vec<String> = looks.map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or(""))).collect();
    let size = format!("{} x {} pixels, on a page {} wide", number("width"), number("height"), number("page"));
    [
        ("Page", titled(word("url", 1_000), word("title", 200))),
        ("File of the page", word("file", 500)),
        ("Element", format!("{}, {size}", label(&v))),
        ("Place in the page", word("trail", 700)),
        ("Its words", word("words", 400)),
        ("Its look", short(&looks.join("; "), 1_200)),
        ("Its HTML", word("html", 2_000)),
    ]
    .into_iter()
    .filter(|(_, text)| !text.is_empty())
    .map(|(what, text)| format!("{what}: {text}"))
    .collect::<Vec<_>>()
    .join("\n")
}

/// Whether a program answers there.
async fn answers(url: &Url) -> bool {
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return false };
    let host = host.trim_matches(['[', ']']).to_string();
    let Ok(Ok(all)) = timeout(PATIENCE, tokio::net::lookup_host((host, port))).await else { return false };
    // Side by side, because "localhost" has two addresses and Windows takes long to say that nobody is at one of them.
    let mut tries = JoinSet::new();
    for there in all.take(4) {
        tries.spawn(async move { timeout(PATIENCE, TcpStream::connect(there)).await.is_ok_and(|t| t.is_ok()) });
    }
    while let Some(done) = tries.join_next().await {
        if done.unwrap_or(false) {
            return true;
        }
    }
    false
}

/// Pages on this computer that a program says it has.
fn addresses(output: &str) -> Vec<String> {
    let name = r"(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]|(?:[a-z0-9-]+\.)+(?:localhost|test))";
    let whole = regex::Regex::new(&format!(r"(?i)\bhttps?://{name}(?::\d+)?(?:/[^\s\x22'<>)\]]*)?"));
    let port =
        regex::Regex::new(r"(?i)\bport:?\s+(\d{2,5})\b|(?:^|\s)(?:localhost|127\.0\.0\.1|0\.0\.0\.0):(\d{2,5})\b");
    let (Ok(whole), Ok(port)) = (whole, port) else { return vec![] };
    let mut said: Vec<String> = whole.find_iter(output).map(|m| m.as_str().to_string()).collect();
    if said.is_empty() {
        let ports = port.captures_iter(output).filter_map(|c| c.get(1).or(c.get(2)));
        said = ports.map(|p| format!("http://localhost:{}/", p.as_str())).collect();
    }
    let mut out: Vec<String> = Vec::new();
    for text in said {
        // A program that listens everywhere says so. A browser needs a name.
        let mut text = text.trim_end_matches(['.', ',', ';', ':']).to_string();
        for everywhere in ["0.0.0.0", "[::]", "127.0.0.1"] {
            text = text.replacen(everywhere, "localhost", 1);
        }
        if let Some(url) = Url::parse(&text).ok().map(String::from).filter(|u| !out.contains(u)) {
            out.push(url);
        }
    }
    out.truncate(4);
    out
}

/// What the user typed, as an address. The short ways are understood too: "5173", "about.html", "example.com".
fn address(text: &str, site: Option<&Site>) -> tools::Result<Url> {
    let wrong = || Failure::invalid("This is no address. Write one like localhost:3000, about.html or example.com.");
    let text = text.trim().trim_matches('"').trim();
    let read = |text: &str| {
        let url = Url::parse(text).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
        let url = url.ok_or_else(wrong)?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Failure::refused("An address with a user name or password in it is not opened."));
        }
        Ok(url)
    };
    if let Some((kind, _)) = text.split_once("://")
        && !kind.eq_ignore_ascii_case("file")
    {
        return read(text);
    }
    if let Some(port) = text.trim_start_matches(':').parse::<u16>().ok().filter(|p| *p > 0) {
        return read(&format!("http://localhost:{port}/"));
    }
    if let Some(page) = site.and_then(|s| s.address_of(text)) {
        return Ok(page);
    }
    if text.is_empty()
        || text.contains(char::is_whitespace)
        || text.starts_with(['/', '\\', '.'])
        || text.contains('\\')
    {
        return Err(wrong());
    }
    let url = read(&format!("http://{text}"))?;
    let named = url.host_str().is_some_and(|h| h.contains(['.', ':'])) || url.host_str() == Some("localhost");
    match is_local(&url) {
        // One word alone is rather a mistake than a computer.
        true if named || url.port().is_some() => Ok(url),
        true => Err(wrong()),
        false => read(&format!("https://{text}")),
    }
}

// The way to the window ----------------------------------------------------------------------------

pub enum Piece {
    Picture(Arc<Picture>),
    State(Value),
    /// Nothing new, only a sign that somebody is still there.
    Alive,
}

/// Somebody who looks on. The page is closed a while after the last one left.
pub struct Reader {
    pub pane: Arc<Pane>,
    pictures: watch::Receiver<Option<Arc<Picture>>>,
    news: watch::Receiver<u64>,
    last: Value,
}

impl Reader {
    fn new(pane: &Arc<Pane>) -> Self {
        held(&pane.face).readers += 1;
        let mut pictures = pane.film.pictures();
        // The one that is there already is new to whoever comes now.
        pictures.mark_changed();
        Self { pane: pane.clone(), pictures, news: pane.film.news(), last: Value::Null }
    }

    /// None: it is over.
    pub async fn next(&mut self) -> Option<Piece> {
        loop {
            if self.pane.end.is_cancelled() {
                return None;
            }
            let state = self.pane.state();
            if state != self.last {
                self.last = state.clone();
                return Some(Piece::State(state));
            }
            tokio::select! {
                _ = self.pane.end.cancelled() => return None,
                news = self.news.changed() => news.ok()?,
                picture = self.pictures.changed() => {
                    picture.ok()?;
                    let picture = self.pictures.borrow_and_update().clone();
                    if let Some(picture) = picture {
                        return Some(Piece::Picture(picture));
                    }
                }
                _ = sleep(Duration::from_secs(15)) => return Some(Piece::Alive),
            }
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut face = held(&self.pane.face);
        face.readers -= 1;
        face.left = Instant::now();
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
