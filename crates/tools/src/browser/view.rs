//! A page that the user sees beside the chat: its picture as it changes, and the way back for the mouse and the keys.
//!
//! One kind belongs to the user. It is a browser of its own that only they use. The other kind is the page of an agent, and
//! there the user looks on. The two are never the same one, so that no agent gets hold of a page the user has signed in to.

use super::*;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64};
use tokio::sync::watch;
use tokio::time::timeout;

/// For so long after something the user did, every picture is shown at once.
const LIVELY: Duration = Duration::from_millis(600);
/// For so long nothing moves before the page is shown sharp.
const CALM: Duration = Duration::from_millis(250);
/// A change that stays alone for so long was a small one, such as a cursor that blinks.
const ALONE: Duration = Duration::from_millis(35);
/// Between two pictures.
const PACE: Duration = Duration::from_millis(30);
/// The most time for a sharp picture.
const SHARP: Duration = Duration::from_secs(4);
/// So often it is asked for. After that, only something new on the page is a reason to ask again.
const TRIES: usize = 5;
/// So much longer it may take when something moves in the meantime.
const LAST_CALL: Duration = Duration::from_millis(150);
/// For so long after a sharp picture, its echo may still come. See `drawn`.
const ECHO: Duration = Duration::from_secs(1);
/// For what only decorates, such as the shape of the mouse pointer. A page that is busy must not hold up the next click.
const AT_ONCE: Duration = Duration::from_millis(700);
/// The page of a phone, and the least a page on a desktop is wide.
const PHONE: (f64, f64) = (390.0, 844.0);
const DESKTOP: f64 = 1_280.0;
/// The user's own page among all that are open.
const USER: &str = "user";

const CTRL: u8 = 2;
const META: u8 = 4;
const ALT: u8 = 1;
const SHIFT: u8 = 8;

pub struct Picture {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// What a page shows, on its way to whoever looks at it. It stays the same when another page is shown.
pub struct Film {
    /// The newest picture as the browser sent it.
    raw: watch::Sender<Arc<str>>,
    shown: watch::Sender<Option<Arc<Picture>>>,
    /// Counts what happened besides that.
    news: watch::Sender<u64>,
    lively: Mutex<Instant>,
    /// Until then a picture in another size is only an echo.
    echo: Mutex<Instant>,
    /// Somebody can see it.
    open: AtomicBool,
    /// How many pictures the browser has sent, also those that showed nothing new.
    count: AtomicU64,
    /// Where that stood when something began that the browser has to show.
    begun: AtomicU64,
    /// The same, told as soon as it is there.
    due: watch::Sender<u64>,
}

impl Film {
    pub fn new() -> Arc<Self> {
        let (lively, echo) = (Mutex::new(Instant::now()), Mutex::new(Instant::now()));
        Arc::new(Self {
            raw: watch::Sender::new("".into()),
            shown: watch::Sender::new(None),
            news: watch::Sender::new(0),
            lively,
            echo,
            open: AtomicBool::new(false),
            count: AtomicU64::new(0),
            begun: AtomicU64::new(0),
            due: watch::Sender::new(0),
        })
    }

    pub fn pictures(&self) -> watch::Receiver<Option<Arc<Picture>>> {
        self.shown.subscribe()
    }

    /// Wakes up whenever something about the page may be different: its address, its title, a question.
    pub fn news(&self) -> watch::Receiver<u64> {
        self.news.subscribe()
    }

    pub fn tell(&self) {
        self.news.send_modify(|n| *n += 1);
    }

    /// Nothing of the page before must be left when another one is shown.
    pub fn clear(&self) {
        self.raw.send_replace("".into());
        self.shown.send_replace(None);
    }

    pub(super) fn frame(&self, picture: &str) {
        // The browser likes to send the same one again.
        self.raw.send_if_modified(|last| {
            let new = **last != *picture;
            if new {
                *last = picture.into();
            }
            new
        });
    }

    fn stir(&self) {
        *held(&self.lively) = Instant::now() + LIVELY;
    }

    pub(super) fn echoes(&self) -> bool {
        Instant::now() < *held(&self.echo)
    }

    /// Something begins that the browser has to show: another page, another size, or the film itself.
    pub(super) fn begin(&self) {
        self.begun.store(self.count.load(Ordering::SeqCst), Ordering::SeqCst);
    }

    /// It is there. If the browser does not send a picture of it now, something is wrong.
    pub(super) fn expect(&self) {
        self.due.send_replace(self.begun.load(Ordering::SeqCst));
    }

    fn show(&self, mime: &'static str, picture: &str) {
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(picture)
            && !bytes.is_empty()
        {
            self.shown.send_replace(Some(Arc::new(Picture { mime, bytes })));
        }
    }
}

/// Where the pictures of a page go, with the number of the view that asked for them.
pub(super) type Screen = Arc<Mutex<Option<(u64, Arc<Film>)>>>;

pub(super) fn film_of(screen: &Screen) -> Option<Arc<Film>> {
    held(screen).as_ref().map(|s| s.1.clone())
}

/// How the browser draws the page now.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Drawn {
    pub width: f64,
    pub height: f64,
    /// A page that knows nothing of phones is drawn small on them.
    #[serde(skip)]
    pub zoom: f64,
    /// How many points of the picture one point of the page has. The mouse is told in those of the picture.
    #[serde(skip)]
    pub fine: f64,
}

impl Default for Drawn {
    fn default() -> Self {
        Self { width: 0.0, height: 0.0, zoom: 1.0, fine: 1.0 }
    }
}

impl Drawn {
    /// How large its picture is.
    fn picture(&self) -> (f64, f64) {
        ((self.width * self.fine).round(), (self.height * self.fine).round())
    }
}

/// A box of the page that waits for an answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Asks {
    /// "alert", "confirm" or "prompt".
    pub kind: String,
    pub text: String,
    /// What stands in its field at first.
    pub value: String,
}

/// What there is to say about a page besides its picture.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Shown {
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub size: Drawn,
    pub asks: Option<Asks>,
    /// Out on the internet, where a link of a page on this computer leads. It is only followed when the user says so.
    pub leads: Option<String>,
    /// Why the page is not there.
    pub trouble: Option<String>,
    /// Because nothing answers there yet. It may come by itself.
    pub waits: bool,
    /// Something it wanted that is not done here.
    pub note: Option<String>,
    /// It broke down.
    pub lost: bool,
    pub back: bool,
    pub forward: bool,
}

/// The place for the page in the window.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Room {
    pub width: f64,
    pub height: f64,
    /// How many points of the screen one point of the window has.
    pub ratio: f64,
    #[serde(default)]
    pub phone: bool,
}

impl Room {
    /// How large the page is, and how much of that size it is drawn in.
    fn page(&self) -> (f64, f64, f64) {
        let (width, height) = (self.width.clamp(100.0, 5_000.0), self.height.clamp(100.0, 5_000.0));
        if self.phone {
            let scale = (width / PHONE.0).min(height / PHONE.1).min(1.0);
            return (PHONE.0, PHONE.1, scale);
        }
        let scale = (width / DESKTOP).min(1.0);
        ((width / scale).round(), (height / scale).round(), scale)
    }
}

/// What the user does on the page. Places are counted from its top left corner, in points of the picture.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Act {
    Move {
        x: f64,
        y: f64,
        #[serde(default)]
        held: u8,
        #[serde(default)]
        with: u8,
    },
    Press {
        x: f64,
        y: f64,
        #[serde(default)]
        button: u8,
        #[serde(default)]
        held: u8,
        #[serde(default)]
        with: u8,
        /// Two for a double click.
        #[serde(default)]
        times: u8,
    },
    Release {
        x: f64,
        y: f64,
        #[serde(default)]
        button: u8,
        #[serde(default)]
        held: u8,
        #[serde(default)]
        with: u8,
        #[serde(default)]
        times: u8,
    },
    Wheel {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        #[serde(default)]
        with: u8,
    },
    Key {
        down: bool,
        key: String,
        #[serde(default)]
        code: String,
        #[serde(default)]
        number: u32,
        #[serde(default)]
        text: String,
        #[serde(default)]
        with: u8,
        #[serde(default)]
        again: bool,
    },
    Text {
        text: String,
    },
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Done {
    /// The mouse pointer that belongs there.
    pub cursor: Option<String>,
    /// A list that opened. The browser would draw it outside of the page, so the window draws it.
    pub list: Option<Value>,
}

/// An agent that has a page open.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentPage {
    pub owner: String,
    pub agent: String,
    pub url: String,
    pub title: String,
}

/// Somebody looks at a page. When this is gone, no more pictures are made.
pub struct View {
    number: u64,
    session: Arc<Session>,
    film: Arc<Film>,
    own: bool,
    phone: AtomicBool,
    /// A finger is on the page.
    touches: AtomicBool,
    /// What the user did last.
    last: Mutex<Option<line::Sent>>,
    end: CancellationToken,
}

impl Drop for View {
    fn drop(&mut self) {
        self.let_go();
    }
}

impl Browsers {
    /// A new browser for the user's own page. There is one at a time, and it does not count among those of the agents.
    pub async fn for_user(self: &Arc<Self>, wanted: &str, film: &Arc<Film>) -> Result<View> {
        let _one = self.starting.lock().await;
        self.end_for_user();
        let program = find(wanted).ok_or_else(|| Failure::refused(NONE))?;
        let profile = self.folder.join(domain::ids::new_id("tab"));
        let session = Arc::new(Session::start(&program, profile, USER, true).await?);
        held(&self.all).insert(USER.into(), session.clone());
        Ok(View::new(session, film, true))
    }

    /// The user's own page as they left it. None: there is none.
    pub fn again_for_user(&self, film: &Arc<Film>) -> Option<View> {
        let session = self.get(USER).filter(|s| !held(&s.state).lost)?;
        Some(View::new(session, film, true))
    }

    /// Closes the browser behind this view, if it is one of the user. A newer one stays.
    pub fn end(&self, view: &View) {
        view.let_go();
        if view.own {
            let mut all = held(&self.all);
            if all.get(USER).is_some_and(|s| Arc::ptr_eq(s, &view.session)) {
                all.remove(USER);
            }
            drop(all);
            view.session.close();
        }
    }

    pub fn end_for_user(&self) {
        let session = held(&self.all).remove(USER);
        if let Some(session) = session {
            session.close();
        }
    }

    /// The page of an agent, to look on. None: it has none.
    pub fn of_agent(&self, owner: &str, agent: &str, film: &Arc<Film>) -> Option<View> {
        let session = self.get(&key_of(owner, agent))?;
        Some(View::new(session, film, false))
    }

    pub fn agents(&self) -> Vec<AgentPage> {
        let all = held(&self.all);
        let open = all.iter().filter(|(key, s)| *key != USER && !s.line.gone.is_cancelled());
        let mut out: Vec<AgentPage> = open
            .filter_map(|(key, s)| {
                let state = held(&s.state);
                let agent = key.strip_prefix(&s.owner)?.strip_prefix('/')?.to_string();
                let page = || AgentPage {
                    owner: s.owner.clone(),
                    agent,
                    url: short(&state.url, ADDRESS),
                    title: short(&state.title, 200),
                };
                (state.url.starts_with("http") && !state.lost).then(page)
            })
            .collect();
        out.sort_by(|a, b| (&a.owner, &a.agent).cmp(&(&b.owner, &b.agent)));
        out
    }
}

/// Decides which pictures are shown. While something moves they have to be quick, and once it stands still they are sharp.
async fn project(session: std::sync::Weak<Session>, film: Arc<Film>, end: CancellationToken) {
    let (mut raw, mut due) = (film.raw.subscribe(), film.due.subscribe());
    raw.mark_changed();
    let (mut calm, mut tries) = (true, 0);
    loop {
        let moved = tokio::select! {
            _ = end.cancelled() => return,
            _ = due.changed() => {
                (calm, tries) = (false, 0);
                continue;
            }
            moved = async { if calm { raw.changed().await.map(|_| true) } else { match timeout(CALM, raw.changed()).await {
                Ok(done) => done.map(|_| true),
                Err(_) => Ok(false),
            } } } => moved,
        };
        let Ok(moved) = moved else { return };
        if moved {
            tries = 0;
            if raw.borrow_and_update().is_empty() {
                continue;
            }
            let quick = !calm || Instant::now() < *held(&film.lively);
            // One change alone is shown sharp at once. If a quick picture came first, all words of the page would look
            // different for a moment, twice a second, wherever a cursor blinks.
            if quick || timeout(ALONE, raw.changed()).await.is_ok() {
                let picture = raw.borrow_and_update().clone();
                film.show("image/jpeg", &picture);
                calm = false;
                continue;
            }
        }
        let Some(s) = session.upgrade() else { return };
        // A page that waits for an answer of the user gives no picture before that.
        if held(&s.state).asks.is_some() {
            (calm, tries) = (false, 0);
            continue;
        }
        if !film.open.load(Ordering::SeqCst) {
            calm = true;
            continue;
        }
        tries += 1;
        // When a page comes just as the film begins, the browser sometimes sends nothing, now or later. Then it is begun
        // again.
        let silent = film.count.load(Ordering::SeqCst) == *film.due.borrow();
        if silent {
            let _ = s.begin_film().await;
        }
        calm = (sharp(&s, &film, raw.clone()).await && !silent) || tries == TRIES;
    }
}

/// Shows the page point for point. False: it did not come, or something moved again before it was ready.
async fn sharp(s: &Arc<Session>, film: &Film, mut newer: watch::Receiver<Arc<str>>) -> bool {
    *held(&film.echo) = Instant::now() + SHARP + ECHO;
    let made = tokio::spawn(make_sharp(s.clone()));
    let done = tokio::select! {
        done = timeout(SHARP, made) => done.ok().and_then(|d| d.ok()).flatten(),
        // When another page comes in that moment, the browser sometimes never answers.
        _ = async { let _ = newer.changed().await; tokio::time::sleep(LAST_CALL).await } => None,
    };
    *held(&film.echo) = Instant::now() + ECHO;
    if let Some(v) = &done {
        film.show("image/png", v["data"].as_str().unwrap_or(""));
    }
    done.is_some()
}

/// Goes on to its end also when nobody waits for the picture any more. The browser gives the page another size for it, and
/// afterwards the one it had when this began. If that was changed in the meantime, the page gets the new one once more.
pub(super) async fn make_sharp(s: Arc<Session>) -> Option<Value> {
    let sized = held(&s.state).sized;
    let order = json!({ "format": "png", "optimizeForSpeed": true });
    let done = s.ask("Page.captureScreenshot", order, TO_LOAD).await.ok();
    if held(&s.state).sized == sized {
        return done;
    }
    s.size_again().await;
    None
}

/// The browser made a picture. The next one comes when this one was taken.
pub(super) fn taken(film: &Film, line: &Arc<Line>, page: &str, data: &Value, echo: bool) {
    film.count.fetch_add(1, Ordering::SeqCst);
    if !echo {
        film.frame(data["data"].as_str().unwrap_or(""));
    }
    let (line, page, id) = (line.clone(), page.to_string(), data["sessionId"].clone());
    tokio::spawn(async move {
        tokio::time::sleep(PACE).await;
        line.send(&page, "Page.screencastFrameAck", json!({ "sessionId": id }));
    });
}

/// How the page was drawn, and whether that is only an echo. `set`: the size it was given.
///
/// While a sharp picture is made, the browser may draw the page in another size, and that also goes into the stream.
/// Whoever takes it for news makes the next sharp picture because of it, and never comes to rest.
pub(super) fn drawn(data: &Value, set: Option<Drawn>, film: &Film) -> (Drawn, bool) {
    let number = |name: &str| data["metadata"][name].as_f64().unwrap_or(0.0);
    let differs = |set: Drawn| {
        let (width, height) = set.picture();
        (width - number("deviceWidth")).abs() >= 1.0 || (height - number("deviceHeight")).abs() >= 1.0
    };
    if let Some(set) = set.filter(|s| differs(*s) && film.echoes()) {
        return (set, true);
    }
    let zoom = Some(number("pageScaleFactor")).filter(|z| *z > 0.0).unwrap_or(1.0);
    let size =
        set.unwrap_or(Drawn { width: number("deviceWidth"), height: number("deviceHeight"), ..Drawn::default() });
    (Drawn { zoom, ..size }, false)
}

/// On the user's own page: a page on this computer may lead to any other one here, and one of the internet to any other one
/// there. From here to there it needs a click more, because nothing here can be reached from there again.
pub(super) fn follows(from: Option<&Url>, to: &str) -> bool {
    let (Ok(to), Some(from)) = (Url::parse(to), from) else { return false };
    match to.scheme() {
        "http" | "https" => is_local(from) == is_local(&to),
        "about" | "blob" => true,
        _ => false,
    }
}

/// Why there is no page at this address, in words for a person, and whether it may come by itself. None: something else
/// came in its place. `why`: what the browser says about it. `refused`: the host that our way to the net did not reach.
pub(super) fn missing(address: &str, why: &str, refused: Option<(String, String)>) -> Option<(String, bool)> {
    let words = match refused {
        Some((host, why)) if why.contains("cannot be reached") => {
            let url = Url::parse(address).ok();
            let at = url.as_ref().and_then(|u| u.port()).map_or(host.clone(), |p| format!("{host}:{p}"));
            return Some(match url.is_some_and(|u| is_local(&u)) {
                true => (format!("Nothing answers at {at}. The program behind it may not be running."), true),
                false => {
                    (format!("{at} cannot be reached. Check the address, and whether this computer is online."), false)
                }
            });
        }
        Some((_, why)) => why,
        // Another page was asked for, or a file came instead of a page. There is a word about that already.
        None if why.contains("ABORTED") => return None,
        None if why.contains("CERT") => format!("The certificate of this site is not valid ({why})."),
        None if why.is_empty() => "The page could not be opened.".into(),
        None => format!("The page could not be opened ({why})."),
    };
    Some((words, false))
}

impl Session {
    /// `exact`: every picture has just as many points as its place has on the screen. The browser does the same by itself
    /// for the moment in which it makes a sharp one, and a click in that moment would land somewhere else. When it is that
    /// way from the beginning, nothing changes. Without it nearly everything works too, and that is for the day on which a
    /// browser no longer knows how to set the visible size.
    pub(super) async fn give_size(&self, room: &Room, exact: bool) -> Result<()> {
        let mut size = self.size.lock().await;
        *size = Some((*room, exact));
        self.put_size(room, exact).await
    }

    async fn size_again(&self) {
        let size = self.size.lock().await;
        let film = film_of(&self.screen);
        if let Some(film) = &film {
            film.begin();
        }
        if let Some((room, exact)) = &*size {
            let _ = self.put_size(room, *exact).await;
        }
        if let Some(film) = &film {
            film.expect();
        }
    }

    /// From now on the browser sends pictures of the page. The first one shows how it looks now.
    async fn begin_film(&self) -> Result<()> {
        self.line.send(&self.page, "Page.stopScreencast", json!({}));
        let order =
            json!({ "format": "jpeg", "quality": 85, "maxWidth": 5_000, "maxHeight": 5_000, "everyNthFrame": 1 });
        self.ask("Page.startScreencast", order, TO_ANSWER).await.map(|_| ())
    }

    async fn put_size(&self, room: &Room, exact: bool) -> Result<()> {
        let (width, height, scale) = room.page();
        let points = scale * room.ratio.clamp(0.5, 4.0);
        let mut order = json!({ "width": width, "height": height, "mobile": room.phone, "deviceScaleFactor": points });
        let mut drawn = Drawn { width, height, ..Drawn::default() };
        if exact {
            drawn.fine = points;
            order["scale"] = points.into();
            order["dontSetVisibleSize"] = true.into();
        }
        // Counted before and after, so that a picture that was begun between the two orders knows of it as well.
        held(&self.state).sized += 1;
        self.ask("Emulation.setDeviceMetricsOverride", order, TO_ANSWER).await?;
        if exact {
            let (width, height) = drawn.picture();
            self.ask("Emulation.setVisibleSize", json!({ "width": width, "height": height }), TO_ANSWER).await?;
        }
        let mut state = held(&self.state);
        state.sized += 1;
        state.drawn = Drawn { zoom: state.drawn.zoom, ..drawn };
        Ok(())
    }
}

impl View {
    /// Let go of the view before it first, if it shows its pictures on the same film.
    pub(super) fn new(session: Arc<Session>, film: &Arc<Film>, own: bool) -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        film.clear();
        *held(&session.screen) = Some((number, film.clone()));
        let end = CancellationToken::new();
        tokio::spawn(project(Arc::downgrade(&session), film.clone(), end.clone()));
        film.tell();
        let (phone, touches, last) = Default::default();
        Self { number, session, film: film.clone(), own, phone, touches, last, end }
    }

    /// No more pictures from here, also when somebody still holds on to this.
    pub fn let_go(&self) {
        self.end.cancel();
        let mut screen = held(&self.session.screen);
        // Another view of the same page may have taken its place.
        if screen.as_ref().is_some_and(|s| s.0 == self.number) {
            *screen = None;
            self.session.line.send(&self.session.page, "Page.stopScreencast", json!({}));
        }
    }

    /// The user uses it. Otherwise they only look on.
    pub fn is_own(&self) -> bool {
        self.own
    }

    pub fn is_gone(&self) -> bool {
        self.session.line.gone.is_cancelled() || held(&self.session.state).lost
    }

    /// Pages of the internet were shown here. Then no page of this computer is, so that none of theirs gets to it.
    pub fn was_outside(&self) -> bool {
        held(&self.session.state).been_outside
    }

    /// The page keeps a connection to a program on this computer, which tells it when something changed.
    pub fn looks_after_itself(&self) -> bool {
        held(&self.session.state).connected
    }

    /// Makes the page fit its place, and begins to show it.
    pub async fn fit(&self, room: &Room) -> Result<()> {
        let s = &self.session;
        if self.own {
            match s.give_size(room, true).await {
                Err(e) if e.kind == FailureKind::Failed && !self.is_gone() => s.give_size(room, false).await?,
                done => done?,
            }
            self.film.tell();
            self.phone.store(room.phone, Ordering::SeqCst);
            let order = json!({ "enabled": room.phone, "maxTouchPoints": 5 });
            s.ask("Emulation.setTouchEmulationEnabled", order, TO_ANSWER).await?;
        }
        if self.end.is_cancelled() {
            return Ok(());
        }
        self.film.stir();
        self.film.open.store(true, Ordering::SeqCst);
        self.film.begin();
        s.begin_film().await?;
        self.film.expect();
        Ok(())
    }

    /// No pictures as long as nobody can see them. `fit` goes on with them.
    pub fn rest(&self) {
        if !self.end.is_cancelled() {
            self.film.open.store(false, Ordering::SeqCst);
            self.session.line.send(&self.session.page, "Page.stopScreencast", json!({}));
        }
    }

    pub fn shown(&self) -> Shown {
        let state = held(&self.session.state);
        let broken = state.trouble.is_some() || !of_the_web(&state.url);
        Shown {
            url: short(if self.own && broken { &state.wish } else { &state.url }, ADDRESS),
            title: short(&state.title, 300),
            loading: state.loading,
            size: state.drawn,
            asks: state.asks.clone(),
            leads: state.leads.clone(),
            trouble: state.trouble.clone(),
            waits: state.trouble.is_some() && state.waits,
            note: if self.own { state.notes.last().cloned() } else { None },
            lost: state.lost || self.session.line.gone.is_cancelled(),
            back: self.own && state.way.0,
            forward: self.own && state.way.1,
        }
    }

    /// Lets go of what was said about the page.
    pub fn dismiss(&self) {
        {
            let mut state = held(&self.session.state);
            state.notes.clear();
            state.leads = None;
        }
        self.film.tell();
    }

    fn only_own(&self) -> Result<()> {
        if self.own { Ok(()) } else { Err(Failure::refused("Only the agent uses this page. You can look on.")) }
    }

    // Going somewhere --------------------------------------------------------------------------

    /// The user wants to see this address. `hosts`: those on their list. `site`: the project whose folder has pages.
    pub async fn go(&self, url: &Url, hosts: &[String], site: Option<Arc<Site>>) -> Result<()> {
        self.only_own()?;
        let s = &self.session;
        {
            let mut rules = held(&s.rules);
            rules.hosts = hosts.to_vec();
            // What the user types themselves is as good as a line on that list, for this page.
            rules.hosts.extend(url.host_str().map(|h| format!("{h}:{}", url.port_or_known_default().unwrap_or(0))));
            rules.near = true;
            rules.site = site;
        }
        s.agreed(Some(url.clone()));
        held(&s.state).wish = url.to_string();
        self.visit("Page.navigate", json!({ "url": url.as_str() })).await
    }

    async fn visit(&self, method: &str, order: Value) -> Result<()> {
        let s = &self.session;
        self.clear_way();
        held(&s.rules).refused.clear();
        self.film.stir();
        self.film.tell();
        let answer = s.ask(method, order, TO_LOAD).await;
        let trouble = match &answer {
            Err(e) if e.kind == FailureKind::Timeout => Some(("The page did not answer in time.".to_string(), false)),
            Err(e) => return Err(e.clone()),
            Ok(v) => v["errorText"].as_str().filter(|e| !e.is_empty()).and_then(|why| {
                let wish = held(&s.state).wish.clone();
                let refused = held(&s.rules).refused.iter().next().map(|(host, why)| (host.clone(), why.clone()));
                missing(&wish, why, refused)
            }),
        };
        {
            let mut state = held(&s.state);
            state.loading &= trouble.is_none();
            (state.trouble, state.waits) = trouble.map_or((None, false), |(why, waits)| (Some(why), waits));
        }
        self.film.tell();
        Ok(())
    }

    /// Another page is on its way: nothing that belonged to the one before it counts any more.
    fn clear_way(&self) {
        let open = {
            let mut state = held(&self.session.state);
            state.notes.clear();
            (state.leads, state.trouble, state.waits) = (None, None, false);
            state.asks.take().is_some()
        };
        if open {
            let order = json!({ "accept": false });
            self.session.line.send(&self.session.page, "Page.handleJavaScriptDialog", order);
        }
    }

    /// `by`: -1 for the page before this one, 1 for the one after it.
    pub async fn step(&self, by: i64) -> Result<()> {
        self.only_own()?;
        let s = &self.session;
        let v = s.ask("Page.getNavigationHistory", json!({}), TO_ANSWER).await?;
        let to = v["currentIndex"].as_i64().unwrap_or(0) + by;
        let entry = usize::try_from(to).ok().map(|i| &v["entries"][i]);
        let Some(entry) = entry.filter(|e| e["url"].as_str().is_some_and(of_the_web)) else { return Ok(()) };
        let url = Url::parse(entry["url"].as_str().unwrap_or("")).ok();
        if url.as_ref().is_some_and(is_local) && self.was_outside() {
            return Err(Failure::refused(
                "That page is on this computer, and pages of the internet were open since then. Open it with its address.",
            ));
        }
        held(&s.state).wish = entry["url"].as_str().unwrap_or("").into();
        s.agreed(url);
        self.visit("Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] })).await
    }

    pub async fn reload(&self) -> Result<()> {
        self.only_own()?;
        let again = {
            let state = held(&self.session.state);
            // What a browser shows in place of a page is nothing that can be loaded again.
            (state.trouble.is_some() || !of_the_web(&state.url)).then(|| state.wish.clone())
        };
        match again {
            Some(url) => self.visit("Page.navigate", json!({ "url": url })).await,
            None => self.visit("Page.reload", json!({ "ignoreCache": true })).await,
        }
    }

    pub fn stop(&self) {
        if self.own {
            self.session.line.send(&self.session.page, "Page.stopLoading", json!({}));
        }
    }

    /// Answers a box of the page.
    pub fn answer(&self, yes: bool, text: &str) -> Result<()> {
        self.only_own()?;
        let open = held(&self.session.state).asks.take().is_some();
        if open {
            let order = json!({ "accept": yes, "promptText": text });
            self.session.line.send(&self.session.page, "Page.handleJavaScriptDialog", order);
            self.film.stir();
            self.film.tell();
        }
        Ok(())
    }

    // Using it ---------------------------------------------------------------------------------

    /// Asks our script in the page. None: the page has no time for it right now.
    async fn glance(&self, expression: &str) -> Option<Value> {
        let busy = {
            let state = held(&self.session.state);
            state.asks.is_some() || state.trouble.is_some() || state.lost || !of_the_web(&state.url)
        };
        if busy {
            return None;
        }
        timeout(AT_ONCE, self.session.script(expression)).await.ok()?.ok().filter(|v| !v.is_null())
    }

    /// Until the page has seen what the user did last. Our script would otherwise be there before a key that was pressed
    /// earlier, if the page is still busy with the one before that.
    async fn seen(&self) {
        let last = held(&self.last).take();
        if let Some(last) = last {
            let _ = self.session.line.answer(last, AT_ONCE).await;
        }
    }

    fn zoom(&self) -> f64 {
        held(&self.session.state).drawn.zoom
    }

    pub async fn act(&self, acts: &[Act]) -> Result<Done> {
        self.only_own()?;
        let Drawn { zoom, fine, .. } = held(&self.session.state).drawn;
        let mut done = Done::default();
        let mut at = None;
        self.film.stir();
        for act in acts {
            match act {
                Act::Move { x, y, .. } | Act::Press { x, y, .. } | Act::Release { x, y, .. } => {
                    at = Some((x / zoom, y / zoom));
                }
                _ => {}
            }
            let opens = match act {
                Act::Press { x, y, button: 0, .. } => Some(format!("agent.list({}, {})", x / zoom, y / zoom)),
                Act::Key { down: true, key, with, .. } => {
                    let opens = (*with & !SHIFT == 0 && matches!(key.as_str(), " " | "F4"))
                        || (*with & ALT != 0 && matches!(key.as_str(), "ArrowDown" | "ArrowUp"));
                    opens.then(|| "agent.list()".to_string())
                }
                _ => None,
            };
            if opens.is_some() && matches!(act, Act::Key { .. }) {
                self.seen().await;
            }
            if let Some(ask) = opens
                && let Some(mut list) = self.glance(&ask).await
            {
                for side in ["x", "y", "width", "height"] {
                    list[side] = json!(list[side].as_f64().unwrap_or(0.0) * zoom);
                }
                done.list = Some(list);
                continue;
            }
            self.send(act, fine / zoom);
        }
        if let Some((x, y)) = at.filter(|_| !self.phone.load(Ordering::SeqCst)) {
            let cursor = self.glance(&format!("agent.hand({x}, {y})")).await;
            done.cursor = cursor.and_then(|c| c.as_str().map(str::to_string));
        }
        Ok(done)
    }

    /// Without waiting for the page, so that what the user does stays in order and never stands in a queue. `by`: what the
    /// browser counts in, for each point that the window counts in.
    fn send(&self, act: &Act, by: f64) {
        let tell = |method: &str, order: Value| {
            *held(&self.last) = Some(self.session.line.put(&self.session.page, method, &order));
        };
        let button = |n: u8| ["left", "middle", "right", "back", "forward"].get(n as usize).copied().unwrap_or("none");
        // On a phone there is a finger instead of a mouse.
        if self.phone.load(Ordering::SeqCst) {
            let touch = |kind: &str, at: Option<(f64, f64)>| {
                let points: Vec<Value> = at.iter().map(|(x, y)| json!({ "x": x * by, "y": y * by })).collect();
                tell("Input.dispatchTouchEvent", json!({ "type": kind, "touchPoints": points }));
            };
            match act {
                Act::Press { x, y, button: 0, .. } => {
                    self.touches.store(true, Ordering::SeqCst);
                    return touch("touchStart", Some((*x, *y)));
                }
                Act::Move { x, y, .. } if self.touches.load(Ordering::SeqCst) => {
                    return touch("touchMove", Some((*x, *y)));
                }
                Act::Release { .. } if self.touches.swap(false, Ordering::SeqCst) => return touch("touchEnd", None),
                Act::Move { .. } | Act::Press { .. } | Act::Release { .. } => return,
                _ => {}
            }
        }
        match act {
            Act::Move { x, y, held, with } => {
                let pressed = if held & 1 != 0 { "left" } else { "none" };
                tell(
                    "Input.dispatchMouseEvent",
                    json!({ "type": "mouseMoved", "x": x * by, "y": y * by, "button": pressed, "buttons": held, "modifiers": with }),
                );
            }
            Act::Press { x, y, button: b, held, with, times } | Act::Release { x, y, button: b, held, with, times } => {
                let kind = if matches!(act, Act::Press { .. }) { "mousePressed" } else { "mouseReleased" };
                tell(
                    "Input.dispatchMouseEvent",
                    json!({ "type": kind, "x": x * by, "y": y * by, "button": button(*b), "buttons": held, "modifiers": with, "clickCount": times.max(&1) }),
                );
            }
            Act::Wheel { x, y, dx, dy, with } => tell(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": x * by, "y": y * by, "deltaX": dx, "deltaY": dy, "modifiers": with }),
            ),
            Act::Key { .. } => {
                if let Some(order) = key_order(act) {
                    tell("Input.dispatchKeyEvent", order);
                }
            }
            Act::Text { text } => tell("Input.insertText", json!({ "text": text })),
        }
    }

    /// Chooses an entry of the list that opened last.
    pub async fn pick(&self, entry: usize) -> Result<()> {
        self.only_own()?;
        self.film.stir();
        self.glance(&format!("agent.pick({entry})")).await;
        Ok(())
    }

    /// What is marked on the page, for the clipboard. `take`: it is cut out.
    pub async fn marked(&self, take: bool) -> Result<String> {
        self.only_own()?;
        self.film.stir();
        self.seen().await;
        let text = self.glance(&format!("agent.marked({take})")).await;
        Ok(text.and_then(|t| t.as_str().map(str::to_string)).unwrap_or_default())
    }

    /// What is at this point: its name and its place, and with `all` what an agent needs to find it. Nothing is changed by
    /// it, so it can also be asked of the page of an agent.
    pub async fn at(&self, x: f64, y: f64, all: bool) -> Option<Value> {
        let zoom = self.zoom();
        let mut found = self.glance(&format!("agent.at({}, {}, {all})", x / zoom, y / zoom)).await?;
        for side in ["x", "y", "width", "height"] {
            found[side] = json!(found[side].as_f64().unwrap_or(0.0) * zoom);
        }
        Some(found)
    }
}

/// A key as the browser wants it. None: it would take something from the clipboard or put something there. The window does
/// that itself, and only when the user means it.
fn key_order(act: &Act) -> Option<Value> {
    let Act::Key { down, key, code, number, text, with, again } = act else { return None };
    let letter = key.to_ascii_lowercase();
    let ctrl = with & (CTRL | META) != 0 && with & ALT == 0;
    if (ctrl && matches!(letter.as_str(), "c" | "v" | "x" | "insert"))
        || (with & SHIFT != 0 && matches!(letter.as_str(), "insert" | "delete"))
    {
        return None;
    }
    let mut order = json!({
        "type": match (down, text.is_empty()) { (false, _) => "keyUp", (true, true) => "rawKeyDown", _ => "keyDown" },
        "key": key, "code": code, "windowsVirtualKeyCode": number, "nativeVirtualKeyCode": number,
        "modifiers": with, "autoRepeat": again,
    });
    if *down && !text.is_empty() {
        order["text"] = text.as_str().into();
        order["unmodifiedText"] = text.as_str().into();
    }
    // On a Mac these are not known by their keys.
    let command = match letter.as_str() {
        "a" => "selectAll",
        "z" if with & SHIFT != 0 => "redo",
        "z" => "undo",
        "y" => "redo",
        _ => "",
    };
    if *down && ctrl && !command.is_empty() {
        order["commands"] = json!([command]);
    }
    Some(order)
}
