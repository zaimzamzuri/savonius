//! A browser for agents. It runs the scripts of a page and uses the page as a person would, which reading alone cannot do.
//!
//! It is the Edge or Chrome of this computer, but always with an empty profile that is deleted afterwards: nobody is signed
//! in there, and nothing of the user's is in it. Every connection of a page goes through `gate`, and what the browser wants
//! on its own account goes nowhere. The page never changes to another site by itself: that is a new question to the user.

mod gate;
mod line;
pub mod site;
#[cfg(test)]
mod tests;
pub mod view;
#[cfg(test)]
mod view_tests;

use crate::process::{Launch, Started, alone};
use crate::web::{check, is_local, listed, may_lead};
use crate::{Access, Ctx, Failure, FailureKind, Output, Plan, Result, middle_cut, short, text_of};
use base64::Engine;
use line::{Event, Line};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};
use site::Site;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use view::{Asks, Drawn, Screen};

const SCRIPT: &str = include_str!("page.js");
/// Runs in every page before its own scripts do. A page can ask for another program with an address such as "mailto:", and
/// the browser opens the user's mail without a question. This keeps the page as it is and tells us. It also tells what the
/// page is called, because the browser itself says so only now and then.
const GUARD: &str = r#"self.navigation?.addEventListener("navigate", (e) => {
  const to = e.destination.url;
  if (/^(https?|about|blob|data|javascript):/i.test(to)) return;
  if (e.cancelable) e.preventDefault();
  stopped(to.slice(0, 2_000));
});
if (self === top) addEventListener("DOMContentLoaded", () => {
  let last;
  const tell = () => last !== document.title && titled((last = document.title).slice(0, 2_000));
  tell();
  if (document.head) new MutationObserver(tell).observe(document.head, { subtree: true, childList: true, characterData: true });
});"#;
/// Settings the empty profile begins with. The list says it once more, for frames and windows our script does not reach:
/// only pages of the web are opened. And nothing is connected to ahead of time.
const SETTINGS: &str = r#"{"net":{"network_prediction_options":2},"policy":{"url_blocklist":["*"],"url_allowlist":["http://*","https://*","about:*","blob:*","data:*"]}}"#;
/// Each takes about half a gigabyte with a large page in it.
const MOST_AT_ONCE: usize = 3;
const LEFT_ALONE: Duration = Duration::from_secs(10 * 60);
const TO_START: Duration = Duration::from_secs(20);
const TO_LOAD: Duration = Duration::from_secs(25);
const TO_ANSWER: Duration = Duration::from_secs(15);
/// The longest address that is shown and kept. A page can make its own as long as it likes.
const ADDRESS: usize = 4_000;
/// For all steps of one call together. The rest of the tool's time is for the answer.
const FOR_STEPS: Duration = Duration::from_secs(70);

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// Which browser --------------------------------------------------------------------------------

/// The browser that is used: the one from Settings, or the first that is there.
pub fn find(wanted: &str) -> Option<PathBuf> {
    let wanted = wanted.trim().trim_matches('"');
    if !wanted.is_empty() {
        let program = |p: &PathBuf| !cfg!(windows) || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        return Some(in_app(PathBuf::from(wanted))).filter(|p| p.is_absolute() && program(p) && p.is_file());
    }
    places().into_iter().find(|p| p.is_file())
}

/// On a Mac a program is a folder, and what runs lies inside it under the same name.
fn in_app(path: PathBuf) -> PathBuf {
    match (path.extension(), path.file_stem()) {
        (Some(e), Some(name)) if cfg!(target_os = "macos") && e == "app" => path.join("Contents/MacOS").join(name),
        _ => path,
    }
}

#[cfg(target_os = "macos")]
fn places() -> Vec<PathBuf> {
    const NAMES: [&str; 5] = ["Google Chrome", "Microsoft Edge", "Brave Browser", "Vivaldi", "Chromium"];
    let own = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
    let folders: Vec<PathBuf> = std::iter::once("/Applications".into()).chain(own).collect();
    NAMES.iter().flat_map(|n| folders.iter().map(move |f| in_app(f.join(format!("{n}.app"))))).collect()
}

#[cfg(not(target_os = "macos"))]
fn places() -> Vec<PathBuf> {
    const PLACES: [(&str, &str); 8] = [
        ("ProgramFiles(x86)", r"Microsoft\Edge\Application\msedge.exe"),
        ("ProgramFiles", r"Microsoft\Edge\Application\msedge.exe"),
        ("ProgramFiles", r"Google\Chrome\Application\chrome.exe"),
        ("ProgramFiles(x86)", r"Google\Chrome\Application\chrome.exe"),
        ("LOCALAPPDATA", r"Google\Chrome\Application\chrome.exe"),
        ("ProgramFiles", r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ("LOCALAPPDATA", r"Vivaldi\Application\vivaldi.exe"),
        ("LOCALAPPDATA", r"Chromium\Application\chrome.exe"),
    ];
    let place = |(base, rest): &(&str, &str)| Some(PathBuf::from(std::env::var_os(base)?).join(rest));
    PLACES.iter().filter_map(place).collect()
}

/// Its name for the user.
pub fn title(program: &Path) -> String {
    let stem = program.file_stem().unwrap_or_default().to_string_lossy();
    match stem.to_lowercase().as_str() {
        "msedge" => "Microsoft Edge".into(),
        "chrome" if program.to_string_lossy().contains("Chromium") => "Chromium".into(),
        "chrome" => "Google Chrome".into(),
        "brave" => "Brave".into(),
        "vivaldi" => "Vivaldi".into(),
        _ => stem.into(),
    }
}

// The browsers that are open -------------------------------------------------------------------

pub struct Browsers {
    folder: PathBuf,
    all: Mutex<HashMap<String, Arc<Session>>>,
    starting: tokio::sync::Mutex<()>,
}

impl Browsers {
    /// `folder`: only for the empty profiles.
    pub fn new(folder: PathBuf) -> Self {
        // What is there comes from an app that was ended by force.
        let left: Vec<PathBuf> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
        if !left.is_empty() {
            std::thread::spawn(move || left.iter().for_each(|p| clear(p)));
        }
        Self { folder, all: Mutex::default(), starting: tokio::sync::Mutex::default() }
    }

    fn get(&self, key: &str) -> Option<Arc<Session>> {
        let mut all = held(&self.all);
        let session = all.get(key).cloned()?;
        if session.line.gone.is_cancelled() || held(&session.state).lost {
            all.remove(key);
            return None;
        }
        Some(session)
    }

    async fn open(self: &Arc<Self>, ctx: &Ctx, inside: bool) -> Result<Arc<Session>> {
        let _one = self.starting.lock().await;
        let key = key_of(&ctx.owner, &ctx.agent);
        if let Some(session) = self.get(&key) {
            // What a page of the internet has started can go on after it, such as a worker of its site. So this computer is
            // only opened to a browser that has never been out there.
            if !inside || !held(&session.state).been_outside {
                return Ok(session);
            }
            held(&self.all).remove(&key);
            session.close();
        }
        if held(&self.all).values().filter(|s| !held(&s.state).user).count() >= MOST_AT_ONCE {
            return Err(Failure::failed(format!(
                "{MOST_AT_ONCE} browsers are already open for other agents. Try again in a moment, or use fetch_url."
            )));
        }
        let program = find(&ctx.browser).ok_or_else(|| Failure::refused(NONE))?;
        let profile = self.folder.join(domain::ids::new_id("tab"));
        let session = Arc::new(Session::start(&program, profile, &ctx.owner, false).await?);
        {
            let mut all = held(&self.all);
            // Its run may have ended while it was starting. Then nobody would close it any more.
            if ctx.cancel.is_cancelled() {
                return Err(Failure::new(FailureKind::Cancelled, "Stopped."));
            }
            all.insert(key.clone(), session.clone());
        }
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let Some(me) = me.upgrade() else { return };
                let Some(session) = me.get(&key) else { return };
                if session.left_alone(LEFT_ALONE) {
                    held(&me.all).remove(&key);
                    session.close();
                    return;
                }
            }
        });
        Ok(session)
    }

    /// Keeps the page open as long as the user thinks about a question that is about it.
    pub fn hold(&self, owner: &str, agent: &str) -> Option<Hold> {
        let session = self.get(&key_of(owner, agent))?;
        session.holds.fetch_add(1, Ordering::SeqCst);
        Some(Hold(session))
    }

    /// When an agent has done its task, its page is not needed any more.
    pub fn stop(&self, owner: &str, agent: &str) {
        let session = held(&self.all).remove(&key_of(owner, agent));
        if let Some(session) = session {
            session.close();
        }
    }

    /// When a run ends, so do its browsers.
    pub fn stop_all_of(&self, owner: &str) {
        held(&self.all).retain(|_, s| {
            let stays = s.owner != owner;
            if !stays {
                s.close();
            }
            stays
        });
    }

    /// At the end of the app. Waits a moment, so that nothing of the pages is left on the disk.
    pub fn stop_all(&self) {
        let all: Vec<Arc<Session>> = held(&self.all).drain().map(|(_, s)| s).collect();
        let clearing: Vec<JoinHandle<()>> = all.iter().filter_map(|s| s.close()).collect();
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end && !clearing.iter().all(JoinHandle::is_finished) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// As long as this is there, the page stays open.
pub struct Hold(Arc<Session>);

impl Hold {
    /// How many others hold the same page.
    pub fn others(&self) -> usize {
        self.0.holds.load(Ordering::SeqCst).saturating_sub(1)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        *held(&self.0.used) = Instant::now();
        self.0.holds.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What to say when there is none.
pub const NONE: &str = "No Edge, Chrome or similar browser was found. One can be named under Settings > Tools.";

/// Every agent has a page of its own, so that two of them never use the same one.
fn key_of(owner: &str, agent: &str) -> String {
    format!("{owner}/{agent}")
}

/// Removes a profile. The browser holds its files for a moment after its end.
fn clear(folder: &Path) {
    for _ in 0..40 {
        if std::fs::remove_dir_all(folder).is_ok() || !folder.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    tracing::warn!("a browser profile could not be removed: {}", folder.display());
}

// One browser with one page --------------------------------------------------------------------

/// Something on the page that can be used, as it was when the page was last looked at.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Thing {
    n: u32,
    kind: String,
    name: String,
    /// Where a link leads.
    to: String,
    /// A field for a password, a code or a card number.
    secret: bool,
    /// Pressing it only opens a page, and choosing something only fills in a form. Anything else can send something.
    safe: bool,
    /// There are others of the same kind with the same name.
    twin: bool,
    /// What stands beside it, to tell it from those.
    near: String,
}

#[derive(Default)]
struct State {
    /// The id of the page, which is also the id of its outermost frame.
    page: String,
    url: String,
    /// The address the user agreed to. Its site is what may be shown.
    site: Option<Url>,
    /// Pages of the internet were shown.
    been_outside: bool,
    loading: bool,
    loaded: bool,
    idle: bool,
    /// The page has broken down.
    lost: bool,
    /// Where our script is, until the next page.
    world: Option<i64>,
    things: HashMap<u32, Thing>,
    /// What had the keyboard when the page was last looked at.
    focus: Option<u32>,
    /// Numbers are never used twice, so that an old one cannot mean something new.
    next: u32,
    lines: Vec<String>,
    /// What happened besides the text of the page.
    notes: Vec<String>,
    /// The page wanted another window with this address.
    window: Option<String>,
    messages: VecDeque<String>,
    errors: usize,
    /// Questions of the page are answered with OK.
    agree: bool,
    title: String,
    drawn: Drawn,
    // The rest only counts for the page of the user.
    /// It belongs to the user and not to an agent.
    user: bool,
    /// The address the user asked for. When nothing came of it, the browser shows something of its own.
    wish: String,
    asks: Option<Asks>,
    leads: Option<String>,
    trouble: Option<String>,
    waits: bool,
    /// Whether there is a page before this one, and one after it.
    way: (bool, bool),
    /// Counts how often that was asked.
    turn: u64,
    /// Counts how often the page got a new size.
    sized: u64,
    /// The page has opened a line to a program on this computer.
    connected: bool,
}

impl State {
    /// Whether the page may be this one now.
    fn agreed_on(&self, address: &str, rules: &gate::Shared) -> bool {
        match self.user {
            true => view::follows(self.site.as_ref(), address),
            false => may_show(address, self.site.as_ref(), &held(rules).hosts),
        }
    }

    /// On one line, because the words of a page in it must not look like a note of ours.
    fn note(&mut self, text: String) {
        let text = short(&text, 2_500);
        if self.notes.len() < 12 && !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }
    fn message(&mut self, text: String) {
        self.messages.push_back(middle_cut(&text, 1_200));
        if self.messages.len() > 200 {
            self.messages.pop_front();
        }
    }
}

struct Session {
    owner: String,
    line: Arc<Line>,
    /// The name under which the browser knows our connection to the page.
    page: String,
    state: Arc<Mutex<State>>,
    rules: gate::Shared,
    /// Where its picture goes, as long as somebody looks at it.
    screen: Screen,
    /// One call at a time.
    turn: tokio::sync::Mutex<()>,
    /// The place for the page of the user, and whether its pictures have just as many points as that.
    size: tokio::sync::Mutex<Option<(view::Room, bool)>>,
    used: Mutex<Instant>,
    /// Questions to the user that are about this page.
    holds: AtomicUsize,
    end: CancellationToken,
    started: Mutex<Option<(Started, PathBuf)>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

/// What may be shown where the user agreed to `site`.
fn may_show(address: &str, site: Option<&Url>, hosts: &[String]) -> bool {
    let (Ok(url), Some(site)) = (Url::parse(address), site) else { return false };
    match url.scheme() {
        "http" | "https" => may_lead(site, &url, hosts),
        // Made by the page itself.
        "about" | "blob" => true,
        _ => false,
    }
}

/// A page of the web, and not another program with an address of its own kind.
fn of_the_web(address: &str) -> bool {
    Url::parse(address).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

/// Where something leads that is not followed.
fn elsewhere(address: &str) -> String {
    let shown = short(address, 1_000);
    if of_the_web(address) {
        format!("This leads to another site: {shown} Call browser_open with that address if you need it.")
    } else {
        format!("This would start another program on this computer, which is not done from here: {shown}")
    }
}

impl Session {
    async fn start(program: &Path, profile: PathBuf, owner: &str, user: bool) -> Result<Self> {
        let name = title(program);
        let broken = |e: std::io::Error| Failure::failed(format!("{name} could not be started: {e}"));
        std::fs::create_dir_all(profile.join("Default")).map_err(broken)?;
        std::fs::write(profile.join("Default").join("Preferences"), SETTINGS).map_err(broken)?;
        let end = CancellationToken::new();
        // Whatever goes wrong from here on, the way out closes again.
        let guard = end.clone().drop_guard();
        let rules = gate::Shared::default();
        let port = gate::open(rules.clone(), end.clone()).await.map_err(broken)?;
        // Pages get a way of their own. This one is for the browser itself, which likes to ask its maker for news and to
        // report the addresses it is shown. It never opens.
        let own = gate::open(gate::Shared::default(), end.clone()).await.map_err(broken)?;
        let (mut started, ours_in, ours_out) = {
            let alone = alone();
            let (theirs_in, ours_out) = std::io::pipe().map_err(broken)?;
            let (ours_in, theirs_out) = std::io::pipe().map_err(broken)?;
            let mut launch = Launch::new(program.to_path_buf(), SWITCHES, &profile);
            launch.args.extend(
                [format!("--user-data-dir={}", profile.display()), format!("--proxy-server=socks5://127.0.0.1:{own}")]
                    .map(Into::into),
            );
            if cfg!(target_os = "macos") {
                // Otherwise macOS asks the user whether it may have the key to the passwords of their own browser.
                launch.args.push("--use-mock-keychain".into());
            }
            (line::start(&alone, launch, theirs_in, theirs_out)?, ours_in, ours_out)
        };
        if let Some(mut out) = started.child.stdout.take() {
            tokio::spawn(async move { tokio::io::copy(&mut out, &mut tokio::io::sink()).await });
        }
        if let Some(mut out) = started.child.stderr.take() {
            tokio::spawn(async move { tokio::io::copy(&mut out, &mut tokio::io::sink()).await });
        }
        let (line, events) = Line::open(ours_in, ours_out);
        let line = Arc::new(line);
        let state = Arc::new(Mutex::new(State { next: 1, user, ..Default::default() }));
        let screen = Screen::default();
        tokio::spawn(listen(events, line.clone(), state.clone(), rules.clone(), screen.clone()));
        let mut session = Self {
            owner: owner.to_string(),
            line,
            page: String::new(),
            state,
            rules,
            screen,
            turn: tokio::sync::Mutex::default(),
            size: tokio::sync::Mutex::default(),
            used: Mutex::new(Instant::now()),
            holds: AtomicUsize::new(0),
            end,
            started: Mutex::new(Some((started, profile))),
        };
        guard.disarm();
        session.prepare(port).await.map_err(|e| {
            Failure::failed(format!(
                "{name} could not be used: {} Only Edge, Chrome and browsers built like them work.",
                e.message
            ))
        })?;
        Ok(session)
    }

    async fn prepare(&mut self, port: u16) -> Result<()> {
        let browser = |method: &'static str, params: Value| self.line.ask("", method, params, TO_START);
        // A context like a private window. In it, Edge does not sign in with the account of Windows.
        let way = json!({ "proxyServer": format!("socks5://127.0.0.1:{port}"), "proxyBypassList": "<-loopback>" });
        let context = browser("Target.createBrowserContext", way).await?["browserContextId"].take();
        let made = json!({ "url": "about:blank", "browserContextId": context });
        let id = browser("Target.createTarget", made).await?["targetId"].as_str().unwrap_or("").to_string();
        held(&self.state).page.clone_from(&id);
        // From now on every other window is known, and closed.
        browser("Target.setDiscoverTargets", json!({ "discover": true })).await?;
        let no = json!({ "behavior": "deny", "browserContextId": context, "eventsEnabled": true });
        browser("Browser.setDownloadBehavior", no).await?;
        for name in ["clipboard-read", "geolocation", "notifications", "camera", "microphone"] {
            let order = json!({ "permission": { "name": name }, "setting": "denied", "browserContextId": context });
            // Not every browser knows every one of them, and without an answer the page gets a no as well.
            let _ = browser("Browser.setPermission", order).await;
        }
        let to = json!({ "targetId": id, "flatten": true });
        self.page = browser("Target.attachToTarget", to).await?["sessionId"].as_str().unwrap_or("").to_string();
        self.comes_by_us().await?;
        for (method, params) in [
            ("Page.enable", json!({})),
            ("Runtime.enable", json!({})),
            // Without what was said about our own question to the gate.
            ("Log.clear", json!({})),
            ("Log.enable", json!({})),
            ("Page.setLifecycleEventsEnabled", json!({ "enabled": true })),
            ("Page.setInterceptFileChooserDialog", json!({ "enabled": true })),
            // Every page that is to be shown waits for our word. Pictures and scripts only go through the gate.
            ("Fetch.enable", json!({ "patterns": [{ "urlPattern": "*", "resourceType": "Document" }] })),
            // A worker of the site would answer before we are asked.
            ("Network.enable", json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0 })),
            ("Network.setBypassServiceWorker", json!({ "bypass": true })),
            // Requests for a passkey end here. Otherwise Windows would ask the user for a finger or a PIN.
            ("WebAuthn.enable", json!({ "enableUI": false })),
            ("Runtime.addBinding", json!({ "name": "stopped", "executionContextName": "guard" })),
            ("Runtime.addBinding", json!({ "name": "titled", "executionContextName": "guard" })),
            (
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": GUARD, "worldName": "guard", "runImmediately": true }),
            ),
        ] {
            self.ask(method, params, TO_START).await?;
        }
        Ok(())
    }

    /// A company can decide for its computers which way a browser goes, whatever it was started with. Then the gate would
    /// see nothing, so this browser is not used. It is asked for a name that nobody has, and the gate has to hear of it.
    async fn comes_by_us(&self) -> Result<()> {
        let sign = format!("{}.invalid", crate::hash(domain::ids::new_id("way").as_bytes()).split_at(24).0);
        let ask = format!("fetch('http://{sign}/').then(() => 1, () => 0)");
        self.ask("Runtime.evaluate", json!({ "expression": ask, "awaitPromise": true }), TO_START).await?;
        if held(&self.rules).refused.contains_key(&sign) {
            return Ok(());
        }
        Err(Failure::failed(
            "A rule on this computer sends it to the internet another way, past the checks of this app.",
        ))
    }

    /// Returns who clears up behind it.
    fn close(&self) -> Option<JoinHandle<()>> {
        self.end.cancel();
        let (started, profile) = held(&self.started).take()?;
        started.job.kill();
        drop(started);
        Some(std::thread::spawn(move || clear(&profile)))
    }

    fn left_alone(&self, most: Duration) -> bool {
        self.holds.load(Ordering::SeqCst) == 0 && held(&self.used).elapsed() > most
    }

    /// After the answer, everything is known that the browser had said before it.
    async fn ask(&self, method: &str, params: Value, wait: Duration) -> Result<Value> {
        let answer = self.line.ask(&self.page, method, params, wait).await;
        self.line.caught_up().await;
        answer
    }

    /// Before every call.
    fn begin(&self, ctx: &Ctx, agree: bool) {
        *held(&self.used) = Instant::now();
        {
            // Not both at once: whoever holds the state may ask for the rules, never the other way round.
            let mut rules = held(&self.rules);
            rules.hosts.clone_from(&ctx.hosts);
            rules.site.clone_from(&ctx.site);
            rules.refused.clear();
        }
        let mut state = held(&self.state);
        state.agree = agree;
        state.window = None;
    }

    // Our script in the page -------------------------------------------------------------------

    async fn world(&self) -> Result<i64> {
        let (page, next) = {
            let state = held(&self.state);
            if let Some(world) = state.world {
                return Ok(world);
            }
            (state.page.clone(), state.next)
        };
        let order = json!({ "frameId": page, "worldName": "agent" });
        let made = self.ask("Page.createIsolatedWorld", order, TO_ANSWER).await?;
        let id = made["executionContextId"].as_i64().unwrap_or(0);
        let put = format!("globalThis.agent = ({SCRIPT})({next}); 1");
        self.ask("Runtime.evaluate", json!({ "expression": put, "contextId": id }), TO_ANSWER).await?;
        held(&self.state).world = Some(id);
        Ok(id)
    }

    async fn script(&self, expression: &str) -> Result<Value> {
        let mut tries = 0;
        loop {
            if held(&self.state).lost {
                return Err(Failure::failed("The page is no longer there. Open it again."));
            }
            let answer = match self.world().await {
                Ok(world) => {
                    let order = json!({ "expression": expression, "contextId": world, "returnByValue": true, "awaitPromise": true });
                    self.ask("Runtime.evaluate", order, TO_ANSWER).await
                }
                Err(e) => Err(e),
            };
            match answer {
                Ok(v) if v["exceptionDetails"].is_object() => {
                    let e = &v["exceptionDetails"];
                    let why = e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("");
                    return Err(Failure::failed(format!("The page could not be read: {}", middle_cut(why, 300))));
                }
                Ok(mut v) => return Ok(v["result"]["value"].take()),
                // A page that is busy with itself for so long gives no other page a chance either.
                // The user sees that for themselves, and may want to wait.
                Err(e) if e.kind == FailureKind::Timeout && !held(&self.state).user => {
                    held(&self.state).lost = true;
                    return Err(Failure::new(e.kind, "The page does not answer and was closed. Open it again."));
                }
                // The page has changed to another one in the meantime.
                Err(e) if e.kind == FailureKind::Failed && tries < 5 && !self.line.gone.is_cancelled() => {
                    held(&self.state).world = None;
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
                Err(e) => return Err(e),
            }
        }
    }

    // Going somewhere and waiting --------------------------------------------------------------

    async fn go(&self, url: &Url) -> Result<()> {
        let before = held(&self.state).site.clone();
        self.agreed(Some(url.clone()));
        let done = self.navigate(url).await;
        if let Err(e) = &done {
            if e.kind == FailureKind::Timeout {
                let _ = self.ask("Page.stopLoading", json!({}), TO_ANSWER).await;
            }
            // The page that was there before may still be there, and it belongs to what was agreed on before.
            self.agreed(before);
        }
        done
    }

    /// What may be shown from now on, and what the gate lets through for it.
    fn agreed(&self, site: Option<Url>) {
        let inside = site.as_ref().is_some_and(is_local);
        {
            let mut rules = held(&self.rules);
            rules.open = site.is_some();
            rules.inside = inside;
        }
        let mut state = held(&self.state);
        state.been_outside |= site.is_some() && !inside;
        state.site = site;
    }

    async fn navigate(&self, url: &Url) -> Result<()> {
        {
            let mut state = held(&self.state);
            (state.loading, state.loaded, state.idle) = (true, false, false);
        }
        let answer = self.ask("Page.navigate", json!({ "url": url.as_str() }), TO_LOAD).await;
        let answer = answer.map_err(|e| match e.kind {
            FailureKind::Timeout => Failure::new(FailureKind::Timeout, "The site did not answer in time."),
            _ => e,
        })?;
        let Some(why) = answer["errorText"].as_str().filter(|e| !e.is_empty()) else {
            // Another part of the same page: nothing is loaded.
            if answer["loaderId"].is_null() {
                let mut state = held(&self.state);
                (state.loading, state.loaded, state.idle) = (false, true, true);
            }
            self.settle(TO_LOAD).await;
            return Ok(());
        };
        held(&self.state).loading = false;
        // The reason, such as a file that was offered instead of a page, can come a moment later. A busy computer needs longer.
        for _ in 0..240 {
            if !why.contains("ABORTED") || !held(&self.state).notes.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let notes = std::mem::take(&mut held(&self.state).notes);
        if !notes.is_empty() {
            return Err(Failure::failed("No page was opened.").with(notes.join("\n")));
        }
        let refused = held(&self.rules).reason(url.as_str());
        Err(Failure::failed(match refused {
            Some((_, why)) => why,
            None if why.contains("CERT") => format!("The certificate of this site is not valid ({why})."),
            None if why.contains("HTTP_RESPONSE_CODE") => "The site answered with an error and without a page.".into(),
            None => format!("The page could not be opened ({why})."),
        }))
    }

    /// Until the page has loaded and stands still for a moment.
    async fn settle(&self, most: Duration) {
        let end = Instant::now() + most;
        let until = async |end: Instant, ready: fn(&State) -> bool| {
            while Instant::now() < end && !self.line.gone.is_cancelled() {
                let done = {
                    let state = held(&self.state);
                    state.lost || ready(&state)
                };
                if done {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        };
        until(end, |s| s.loaded || !s.loading).await;
        if !held(&self.state).loaded {
            held(&self.state).note("The page was still loading.".into());
        }
        // Many pages fill themselves only now.
        until(end.min(Instant::now() + Duration::from_millis(2_500)), |s| s.idle).await;
        let _ = self.script("agent.quiet(250, 1500)").await;
    }

    /// After something was used. It may lead to another page, now or in a moment.
    async fn settle_again(&self) -> Result<()> {
        tokio::time::sleep(Duration::from_millis(100)).await;
        for _ in 0..4 {
            if held(&self.state).loading {
                self.settle(Duration::from_secs(20)).await;
            } else {
                let _ = self.script("agent.quiet(200, 1200)").await;
            }
            if !held(&self.state).loading {
                break;
            }
        }
        let window = held(&self.state).window.take();
        if let Some(address) = window {
            let (site, hosts) = (held(&self.state).site.clone(), held(&self.rules).hosts.clone());
            match Url::parse(&address) {
                Ok(url) if of_the_web(&address) && may_show(&address, site.as_ref(), &hosts) => {
                    self.go(&url).await?;
                    // The agreement was about the first site, wherever a window leads.
                    self.agreed(site);
                }
                _ => held(&self.state).note(elsewhere(&address)),
            }
        }
        Ok(())
    }

    // Looking ----------------------------------------------------------------------------------

    async fn look(&self) -> Result<Seen> {
        let mut tries = 0;
        loop {
            let mut v = self.script("agent.look()").await?;
            let lines: Vec<String> = serde_json::from_value(v["lines"].take()).unwrap_or_default();
            // A page that is made by scripts can be empty at first.
            if lines.len() < 2 && tries < 5 {
                tries += 1;
                let _ = self.script("agent.quiet(300, 900)").await;
                continue;
            }
            let things: Vec<Thing> = serde_json::from_value(v["things"].take()).unwrap_or_default();
            let mut state = held(&self.state);
            state.next = v["next"].as_u64().unwrap_or(1) as u32;
            state.things = things.into_iter().map(|t| (t.n, t)).collect();
            state.focus = v["focus"].as_u64().map(|n| n as u32).filter(|n| state.things.contains_key(n));
            state.url = v["url"].as_str().unwrap_or("").to_string();
            return Ok(Seen {
                url: state.url.clone(),
                title: v["title"].as_str().unwrap_or("").to_string(),
                status: v["status"].as_u64().unwrap_or(0),
                lines,
            });
        }
    }

    /// What there is to say before the text of the page.
    fn head(&self, seen: &Seen) -> String {
        let mut state = held(&self.state);
        let mut out = String::new();
        for note in std::mem::take(&mut state.notes) {
            out.push_str(&format!("Note: {note}\n"));
        }
        if seen.status >= 400 {
            out.push_str(&format!("Note: The site answered with the error {}.\n", seen.status));
        }
        let local = Url::parse(&seen.url).is_ok_and(|u| is_local(&u));
        if local && state.errors > 0 {
            let many = if state.errors == 1 { "an error".to_string() } else { format!("{} errors", state.errors) };
            out.push_str(&format!(
                "Note: The page reported {many}. browser_inspect with what = \"messages\" shows more.\n"
            ));
            state.errors = 0;
        }
        out.push_str(&format!("Page: {}\n{}\n\n", seen.title, short(&seen.url, 2_000)));
        out
    }

    fn whole(&self, seen: &Seen, start: usize, room: usize) -> String {
        let text =
            if seen.lines.is_empty() { "(There is no text on this page.)".into() } else { seen.lines.join("\n") };
        let total = text.chars().count();
        let mut part: String = text.chars().skip(start).take(room).collect();
        let end = start + part.chars().count();
        if end < total {
            part.push_str(&format!(
                "\n\n[Characters {start} to {end} of {total}. Go on with browser_inspect and start = {end}.]"
            ));
        }
        held(&self.state).lines.clone_from(&seen.lines);
        format!("{}{part}", self.head(seen))
    }

    /// Only what is new, because the rest was read before.
    fn news(&self, seen: &Seen, before: &str, room: usize) -> String {
        let old = held(&self.state).lines.clone();
        let mut count: HashMap<&str, usize> = HashMap::new();
        old.iter().for_each(|l| *count.entry(l).or_default() += 1);
        let fresh: Vec<&str> = seen
            .lines
            .iter()
            .map(String::as_str)
            .filter(|l| match count.get_mut(l) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .collect();
        let gone: usize = count.values().sum();
        let page = |url: &str| url.split('#').next().unwrap_or("").to_string();
        let mostly_new = fresh.len() * 10 > seen.lines.len() * 6;
        if page(before) != page(&seen.url) || old.is_empty() || (mostly_new && seen.lines.len() > 5) {
            return self.whole(seen, 0, room);
        }
        held(&self.state).lines.clone_from(&seen.lines);
        let mut out = self.head(seen);
        match (fresh.is_empty(), gone) {
            (true, 0) => out.push_str("Nothing changed on the page that can be read here."),
            (true, _) => {}
            _ => out.push_str(&format!("New on the page:\n{}", middle_cut(&fresh.join("\n"), room))),
        }
        if gone > 0 {
            out.push_str(&format!("\n[{gone} lines are gone or different now.]"));
        }
        out
    }

    // Using ------------------------------------------------------------------------------------

    async fn mouse(&self, kind: &str, x: f64, y: f64) -> Result<()> {
        let (button, pressed) = match kind {
            "mouseMoved" => ("none", 0),
            "mousePressed" => ("left", 1),
            _ => ("left", 0),
        };
        let clicks = i32::from(kind != "mouseMoved");
        let order = json!({ "type": kind, "x": x, "y": y, "button": button, "buttons": pressed, "clickCount": clicks });
        self.ask("Input.dispatchMouseEvent", order, TO_LOAD).await.map(|_| ())
    }

    async fn click(&self, n: u32, exactly: bool) -> Result<()> {
        let mut tries = 0;
        loop {
            let at = self.script(&format!("agent.place({n})")).await?;
            self.problem(n, &at)?;
            let (x, y) = (at["x"].as_f64().unwrap_or(0.0), at["y"].as_f64().unwrap_or(0.0));
            self.mouse("mouseMoved", x, y).await?;
            // With the mouse on it, something else can have come up in its place, or it can have become something else.
            let now = self.script(&format!("agent.under({n}, {x}, {y})")).await?;
            if now["error"].is_string() && tries < 3 {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(80)).await;
                continue;
            }
            self.problem(n, &now)?;
            if exactly {
                self.as_it_was(n, &now)?;
            }
            self.mouse("mousePressed", x, y).await?;
            self.mouse("mouseReleased", x, y).await?;
            if let Some(wrong) = at["wrong"].as_str().filter(|w| !w.is_empty()) {
                held(&self.state).note(format!("The page did not take it. The {wrong}"));
            }
            return Ok(());
        }
    }

    /// The user said yes to what stood there. If it is something else now, that yes does not count.
    fn as_it_was(&self, n: u32, now: &Value) -> Result<()> {
        let was = held(&self.state).things.get(&n).cloned().unwrap_or_default();
        let word = |key: &str| now[key].as_str().unwrap_or("");
        let same = word("kind") == was.kind
            && word("name") == was.name
            && now["secret"] == was.secret
            && now["safe"] == was.safe
            && (word("near") == was.near || !(was.twin || was.name.is_empty()));
        if same {
            return Ok(());
        }
        let beside = if word("near").is_empty() { String::new() } else { format!(" at \"{}\"", word("near")) };
        Err(Failure::failed(format!("[{n}] has changed since the page was read. Look at the page again."))
            .with(format!("Now it is the {} \"{}\"{beside}.", word("kind"), word("name"))))
    }

    /// `open`: it was not known as a field for a password.
    async fn write(&self, n: u32, text: &str, open: bool) -> Result<()> {
        let v = self.script(&format!("agent.fill({n}, {}, {open})", json!(text))).await?;
        self.problem(n, &v)
    }

    async fn key(&self, name: &str) -> Result<()> {
        let (key, code, number, text) = key(name).ok_or_else(|| {
            Failure::invalid(format!("There is no key \"{name}\". Use Enter, Tab, Escape, Space, Backspace, Delete, an arrow such as ArrowDown, Home, End, PageUp, PageDown or one letter."))
        })?;
        let mut order = json!({ "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": code, "windowsVirtualKeyCode": number });
        if !text.is_empty() {
            order["text"] = text.into();
        }
        self.ask("Input.dispatchKeyEvent", order.clone(), TO_LOAD).await?;
        order["type"] = "keyUp".into();
        order.as_object_mut().map(|o| o.remove("text"));
        self.ask("Input.dispatchKeyEvent", order, TO_LOAD).await?;
        Ok(())
    }

    /// What the script said, in words that help to go on.
    fn problem(&self, n: u32, v: &Value) -> Result<()> {
        let Some(error) = v["error"].as_str() else { return Ok(()) };
        let list = v["list"].as_str().unwrap_or("");
        Err(match error {
            "gone" => Failure::new(FailureKind::NotFound, format!("[{n}] is no longer on the page.")),
            "hidden" => Failure::failed(format!("[{n}] cannot be seen at the moment.")),
            "covered" => {
                let by = v["by"].as_str().unwrap_or("");
                Failure::failed(format!("[{n}] is covered by something else on the page. Deal with that first."))
                    .with(format!("What covers it: \"{by}\""))
            }
            "keyboard" => Failure::failed(format!(
                "[{n}] does not get the keyboard: the page keeps it or gives it to something else. Nothing was typed."
            )),
            "secret" => Failure::failed(format!(
                "[{n}] has become a field for a password or a code. Nothing was typed. Look at the page again."
            )),
            "locked" => Failure::failed(format!("[{n}] is switched off or cannot be changed.")),
            "form" => Failure::invalid(format!(
                "[{n}] does not take that. It wants a form like {}.",
                v["wants"].as_str().unwrap_or("")
            )),
            "several" => Failure::invalid(format!("Several entries of [{n}] fit. Give the whole text of one."))
                .with(format!("These fit: {list}")),
            "none" => Failure::invalid(format!("[{n}] has no such entry.")).with(format!("It has: {list}")),
            _ => Failure::invalid(format!(
                "[{n}] cannot be used in this way. Click it, and look at what the page shows then."
            )),
        })
    }

    async fn step(&self, step: &Step, exactly: bool) -> Result<()> {
        if exactly && let Some(n) = step.on {
            let now = self.script(&format!("agent.now({n})")).await?;
            self.problem(n, &now)?;
            self.as_it_was(n, &now)?;
        }
        let need = || step.on.ok_or_else(|| Failure::invalid("This step needs \"on\", the number of the thing."));
        match step.act.as_str() {
            "click" => self.click(need()?, exactly).await,
            "type" => {
                let n = need()?;
                let known = held(&self.state).things.get(&n).is_some_and(|t| t.secret);
                self.write(n, &step.text, exactly && !known).await
            }
            "choose" => {
                let n = need()?;
                let v = self.script(&format!("agent.choose({n}, {})", json!(step.text))).await?;
                self.problem(n, &v)
            }
            "press" => {
                if let Some(n) = step.on {
                    let v = self.script(&format!("agent.focus({n})")).await?;
                    self.problem(n, &v)?;
                } else if exactly && !moves_only(&step.text) {
                    // The user was told that the key goes to the page as such.
                    let v = self.script("agent.focused()").await?;
                    if v["kind"].is_string() || v["frame"] == true {
                        let what = format!(
                            "The {} \"{}\"",
                            v["kind"].as_str().unwrap_or("frame"),
                            v["name"].as_str().unwrap_or("")
                        );
                        return Err(Failure::failed(
                            "The keyboard is not on the page as such now. Say with \"on\" where the key belongs.",
                        )
                        .with(what + " has it."));
                    }
                }
                self.key(&step.text).await
            }
            "scroll" => {
                let to = if step.text.is_empty() { "down" } else { step.text.as_str() };
                let v = self.script(&format!("agent.scroll({}, {})", json!(to), step.on.unwrap_or(0))).await?;
                self.problem(step.on.unwrap_or(0), &v)?;
                if v["end"] == true {
                    held(&self.state).note("This is the end of the page.".into());
                }
                Ok(())
            }
            "back" => self.back().await,
            // Asked for again as an address, so that a form is not sent a second time.
            "reload" => {
                let (url, site) = {
                    let state = held(&self.state);
                    (state.url.clone(), state.site.clone())
                };
                let url = Url::parse(&url).map_err(|e| Failure::failed(e.to_string()))?;
                self.go(&url).await?;
                self.agreed(site);
                Ok(())
            }
            _ => self.wait(&step.text).await,
        }
    }

    async fn back(&self) -> Result<()> {
        let v = self.ask("Page.getNavigationHistory", json!({}), TO_ANSWER).await?;
        let now = v["currentIndex"].as_u64().unwrap_or(0) as usize;
        let before = now.checked_sub(1).map(|i| &v["entries"][i]);
        match before.filter(|e| e["url"].as_str().is_some_and(|u| u.starts_with("http"))) {
            Some(entry) => {
                {
                    let mut state = held(&self.state);
                    (state.loading, state.loaded, state.idle) = (true, false, false);
                }
                self.ask("Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] }), TO_ANSWER).await?;
                Ok(())
            }
            None => Err(Failure::invalid("There is no page before this one.")),
        }
    }

    async fn wait(&self, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            tokio::time::sleep(Duration::from_secs(2)).await;
            return Ok(());
        }
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if self.script(&format!("agent.has({})", json!(text))).await? == true {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(Failure::new(FailureKind::Timeout, format!("\"{text}\" did not appear within 20 seconds.")))
    }
}

/// How the page looked when it was read.
struct Seen {
    url: String,
    title: String,
    status: u64,
    lines: Vec<String>,
}

const SWITCHES: &[&str] = &[
    "--headless=new",
    "--remote-debugging-pipe",
    "--no-startup-window",
    "--no-first-run",
    "--no-default-browser-check",
    "--no-service-autorun",
    "--no-pings",
    "--enable-automation",
    "--window-size=1280,800",
    "--disable-gpu",
    "--mute-audio",
    "--password-store=basic",
    // Everything through the gate, this computer included, and nothing around it. Names are not even looked up here.
    "--proxy-bypass-list=<-loopback>",
    "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
    "--webrtc-ip-handling-policy=disable_non_proxied_udp",
    // Edge and Chrome may start themselves a second time and would then lose the line to us.
    "--edge-skip-compat-layer-relaunch",
    "--do-not-de-elevate",
    // Going back asks for the page again, so that it passes by us like every other one.
    "--disable-back-forward-cache",
    // Nothing on its own account: no updates, no reports, no extensions, no account.
    "--disable-background-networking",
    "--disable-breakpad",
    "--disable-client-side-phishing-detection",
    "--disable-component-extensions-with-background-pages",
    "--disable-component-update",
    "--disable-default-apps",
    "--disable-domain-reliability",
    "--disable-extensions",
    "--disable-field-trial-config",
    "--disable-hang-monitor",
    "--disable-search-engine-choice-screen",
    "--disable-sync",
    "--metrics-recording-only",
    // Two questions would go out by the way of the pages: which fields a form has, and whether there is an AI search here.
    "--disable-features=AimEnabled,AutofillServerCommunication,AutoDeElevate,DialMediaRouteProvider,HttpsUpgrades,MediaRouter,OptimizationHints,Translate,msForceBrowserSignIn,msImplicitSignin",
];

// What the browser tells -----------------------------------------------------------------------

async fn listen(
    mut events: mpsc::UnboundedReceiver<Event>,
    line: Arc<Line>,
    state: Arc<Mutex<State>>,
    rules: gate::Shared,
    screen: Screen,
) {
    while let Some(event) = events.recv().await {
        hear(event, &line, &state, &rules, &screen);
        line.done_with_one();
    }
}

fn hear(event: Event, line: &Arc<Line>, shared: &Arc<Mutex<State>>, rules: &gate::Shared, screen: &Screen) {
    let Event { session, name, data } = event;
    let film = view::film_of(screen);
    if name == "Page.screencastFrame" {
        if let Some(film) = film {
            let (new, echo) = {
                let mut state = held(shared);
                let (size, echo) = view::drawn(&data, state.user.then_some(state.drawn), &film);
                (std::mem::replace(&mut state.drawn, size) != size, echo)
            };
            view::taken(&film, line, &session, &data, echo);
            if new {
                film.tell();
            }
        }
        return;
    }
    let word = |key: &str| data[key].as_str().unwrap_or("").to_string();
    let mut state = held(shared);
    let ours = data["frameId"].as_str() == Some(&state.page);
    // A page that has come has to be seen soon.
    match (name.as_str(), &film) {
        ("Page.frameNavigated", Some(film)) if data["frame"]["id"].as_str() == Some(&state.page) => film.begin(),
        ("Page.domContentEventFired", Some(film)) => film.expect(),
        ("Page.frameStoppedLoading", Some(film)) if ours => film.expect(),
        _ => {}
    }
    match name.as_str() {
        "Page.frameStartedLoading" if ours => {
            (state.loading, state.loaded, state.idle) = (true, false, false);
        }
        "Page.frameStoppedLoading" if ours => state.loading = false,
        "Page.lifecycleEvent" if ours => match data["name"].as_str() {
            Some("load") => state.loaded = true,
            Some("networkAlmostIdle") => state.idle = true,
            _ => {}
        },
        "Page.frameNavigated" if data["frame"]["id"].as_str() == Some(&state.page) => {
            state.world = None;
            state.connected = false;
            state.title.clear();
            state.url = data["frame"]["url"].as_str().unwrap_or("").to_string();
            // A link led to nothing. The browser shows a page of its own then, and the user gets our words instead.
            let missed = data["frame"]["unreachableUrl"].as_str().filter(|u| !u.is_empty());
            if let Some(missed) = missed.filter(|_| state.user && state.trouble.is_none()) {
                let host =
                    Url::parse(missed).ok().and_then(|u| u.host_str().map(str::to_lowercase)).unwrap_or_default();
                let refused = held(rules).refused.get(&host).map(|why| (host.clone(), why.clone()));
                if let Some((why, waits)) = view::missing(missed, "", refused) {
                    (state.wish, state.trouble, state.waits) = (missed.to_string(), Some(why), waits);
                }
            }
            // Whichever way it came here: a page that nobody agreed to is not read or used.
            if of_the_web(&state.url) && !state.agreed_on(&state.url, rules) {
                let why = elsewhere(&state.url);
                state.note(why);
                state.lost = true;
            }
            find_way(shared, line, &session, screen, &mut state);
        }
        "Page.navigatedWithinDocument" if ours => {
            state.url = word("url");
            find_way(shared, line, &session, screen, &mut state);
        }
        // A server that is made for this tells the page by it when a file has changed.
        "Network.webSocketCreated" => {
            state.connected |= Url::parse(&word("url").replacen("ws", "http", 1)).is_ok_and(|u| is_local(&u));
        }
        "Runtime.bindingCalled" if data["name"] == "titled" => state.title = word("payload"),
        "Runtime.executionContextsCleared" => state.world = None,
        "Fetch.requestPaused" => {
            let id = &data["requestId"];
            let address = data["request"]["url"].as_str().unwrap_or("");
            // A frame inside the page may show what it wants: nothing in it can be read or used from here.
            if !ours || state.agreed_on(address, rules) {
                line.send(&session, "Fetch.continueRequest", json!({ "requestId": id }));
            } else {
                if !state.user {
                    state.note(elsewhere(address));
                } else if state.site.as_ref().is_some_and(is_local) {
                    state.leads = Some(short(address, ADDRESS));
                } else {
                    state.note("A page of the internet wanted to open one on this computer. That was stopped.".into());
                }
                line.send(&session, "Fetch.failRequest", json!({ "requestId": id, "errorReason": "Aborted" }));
            }
        }
        // The user sees one page. What would open beside it opens in its place, if it may.
        "Page.windowOpen" if state.user => {
            if of_the_web(&word("url")) {
                line.send(&session, "Page.navigate", json!({ "url": word("url") }));
            }
        }
        "Page.windowOpen" => state.window = Some(word("url")),
        "Runtime.bindingCalled" if data["name"] == "stopped" => state.note(format!(
            "The page wanted to start another program on this computer. That was stopped: {}",
            short(&word("payload"), 300)
        )),
        "Target.targetCreated" => {
            let target = &data["targetInfo"];
            if target["type"] == "page" && target["targetId"].as_str() != Some(&state.page) {
                line.send("", "Target.closeTarget", json!({ "targetId": target["targetId"] }));
            }
        }
        "Target.targetDestroyed" | "Target.targetCrashed" if data["targetId"].as_str() == Some(&state.page) => {
            state.lost = true;
        }
        "Inspector.targetCrashed" => state.lost = true,
        "Page.javascriptDialogOpening" if state.user && data["type"] != "beforeunload" => {
            state.asks =
                Some(Asks { kind: word("type"), text: short(&word("message"), 4_000), value: word("defaultPrompt") });
        }
        "Page.javascriptDialogClosed" => state.asks = None,
        "Page.javascriptDialogOpening" => {
            let asks = matches!(data["type"].as_str(), Some("confirm" | "prompt"));
            let yes = !asks || state.agree;
            if data["type"] != "beforeunload" {
                let said = short(&word("message"), 600);
                let end = match (asks, yes) {
                    (false, _) => "",
                    (_, true) => " It was answered with OK.",
                    _ => " It was answered with Cancel. For OK, do it again with agree = true.",
                };
                state.note(format!("The page showed a box: \"{said}\".{end}"));
            }
            let order = json!({ "accept": yes, "promptText": data["defaultPrompt"].as_str().unwrap_or("") });
            line.send(&session, "Page.handleJavaScriptDialog", order);
        }
        "Page.fileChooserOpened" => state.note("The page asked for a file. Files cannot be sent from here.".into()),
        "Browser.downloadWillBegin" => state.note(format!(
            "The page offered the file \"{}\" for download ({}). It was not downloaded.",
            short(&word("suggestedFilename"), 200),
            short(&word("url"), 500)
        )),
        "Runtime.consoleAPICalled" => {
            let level = word("type");
            let said: Vec<String> = data["args"].as_array().into_iter().flatten().map(shown).collect();
            state.errors += usize::from(level == "error");
            state.message(format!("{level}: {}", said.join(" ")));
        }
        "Runtime.exceptionThrown" => {
            let e = &data["exceptionDetails"];
            let what = e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("");
            let place = match e["url"].as_str().filter(|u| !u.is_empty()) {
                Some(url) => format!(" ({url}:{})", e["lineNumber"].as_u64().unwrap_or(0) + 1),
                None => String::new(),
            };
            state.errors += 1;
            state.message(format!("error: {what}{place}"));
        }
        "Log.entryAdded" if data["entry"]["level"] != "verbose" => {
            let e = &data["entry"];
            // The browser asks for this picture by itself. That a page has none is no fault.
            if e["url"].as_str().is_some_and(|u| u.ends_with("/favicon.ico")) {
                return;
            }
            let (level, text) = (e["level"].as_str().unwrap_or(""), e["text"].as_str().unwrap_or(""));
            let url = e["url"].as_str().map(|u| format!(" ({u})")).unwrap_or_default();
            state.errors += usize::from(level == "error");
            state.message(format!("{level}: {text}{url}"));
        }
        _ => {}
    }
    drop(state);
    if let Some(film) = film
        && ["Page.", "Target.", "Inspector.", "Browser.", "Fetch.", "Runtime.binding"]
            .iter()
            .any(|k| name.starts_with(k))
    {
        film.tell();
    }
}

/// Whether there is a page to go back to, and one to go on to.
fn find_way(shared: &Arc<Mutex<State>>, line: &Arc<Line>, session: &str, screen: &Screen, state: &mut State) {
    if !state.user {
        return;
    }
    state.turn += 1;
    let turn = state.turn;
    let (shared, line, session, screen) = (shared.clone(), line.clone(), session.to_string(), screen.clone());
    tokio::spawn(async move {
        let mut tries = 0;
        let v = loop {
            match line.ask(&session, "Page.getNavigationHistory", json!({}), TO_ANSWER).await {
                Ok(v) => break v,
                // Between two pages there is a moment without one, and then nobody can be asked.
                Err(e) if e.kind == FailureKind::Failed && tries < 60 && !line.gone.is_cancelled() => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(_) => return,
            }
        };
        let at = v["currentIndex"].as_u64().unwrap_or(0) as usize;
        let web = |i: Option<usize>| i.is_some_and(|i| v["entries"][i]["url"].as_str().is_some_and(of_the_web));
        {
            let mut state = held(&shared);
            // The next page has come in the meantime, and there is a question of its own about that.
            if state.turn != turn {
                return;
            }
            state.way = (web(at.checked_sub(1)), web(at.checked_add(1)));
        }
        if let Some(film) = view::film_of(&screen) {
            film.tell();
        }
    });
}

/// A value that a script wrote to the console.
fn shown(arg: &Value) -> String {
    match &arg["value"] {
        Value::Null => {
            arg["description"].as_str().or(arg["unserializableValue"].as_str()).unwrap_or("null").to_string()
        }
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Name, place on the keyboard, number for Windows, and what it writes. No key together with Ctrl: that could paste what
/// the user has just copied.
fn key(name: &str) -> Option<(String, String, u32, String)> {
    let known = |key: &str, code: &str, number, text: &str| Some((key.into(), code.into(), number, text.into()));
    match name.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" => known("Enter", "Enter", 13, "\r"),
        "tab" => known("Tab", "Tab", 9, ""),
        "escape" | "esc" => known("Escape", "Escape", 27, ""),
        "backspace" => known("Backspace", "Backspace", 8, ""),
        "delete" => known("Delete", "Delete", 46, ""),
        "space" => known(" ", "Space", 32, " "),
        "arrowleft" | "left" => known("ArrowLeft", "ArrowLeft", 37, ""),
        "arrowup" | "up" => known("ArrowUp", "ArrowUp", 38, ""),
        "arrowright" | "right" => known("ArrowRight", "ArrowRight", 39, ""),
        "arrowdown" | "down" => known("ArrowDown", "ArrowDown", 40, ""),
        "home" => known("Home", "Home", 36, ""),
        "end" => known("End", "End", 35, ""),
        "pageup" => known("PageUp", "PageUp", 33, ""),
        "pagedown" => known("PageDown", "PageDown", 34, ""),
        _ => {
            let mut letters = name.trim().chars();
            let (Some(c), None) = (letters.next(), letters.next()) else { return None };
            let up = c.to_ascii_uppercase();
            let code = match up {
                'A'..='Z' => format!("Key{up}"),
                '0'..='9' => format!("Digit{up}"),
                _ => String::new(),
            };
            let number = if up.is_ascii_alphanumeric() { up as u32 } else { 0 };
            Some((c.to_string(), code, number, c.to_string()))
        }
    }
}

// The three tools ------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Step {
    #[serde(rename = "do")]
    act: String,
    on: Option<u32>,
    text: String,
}

/// The steps as they will be done. A key without a place goes to where the step before it was, or to what had the keyboard
/// when the page was read: the user is told where, and so it has to be there.
fn steps_of(args: &Value, state: &State) -> Vec<Step> {
    let mut steps: Vec<Step> = serde_json::from_value(args["steps"].clone()).unwrap_or_default();
    let mut here = state.focus;
    for s in &mut steps {
        match s.act.as_str() {
            "press" => {
                s.on = s.on.or(here);
                here = s.on.filter(|_| !s.text.trim().eq_ignore_ascii_case("tab"));
            }
            "type" | "choose" => here = s.on,
            "click" => {
                here =
                    s.on.filter(|n| state.things.get(n).is_some_and(|t| matches!(t.kind.as_str(), "field" | "choice")))
            }
            "back" | "reload" => here = None,
            _ => {}
        }
    }
    steps
}

const NO_PAGE: &str = "No page is open. Open one with browser_open.";

/// The step in words for the user. `all`: also what is typed into a field for a password.
fn words(step: &Step, state: &State, all: bool) -> Result<String> {
    let thing = match step.on {
        None => None,
        Some(n) => Some(state.things.get(&n).ok_or_else(|| {
            Failure::invalid(format!(
                "There is no [{n}] on the page that is open. browser_inspect shows what is there."
            ))
        })?),
    };
    let its = thing.map(|t| {
        let kind = match t.kind.as_str() {
            "choice" | "list" => "list",
            "radio" => "option",
            "item" => "entry",
            "file" => "field for a file",
            "field" if t.secret => "secret field",
            other => other,
        };
        let named = if t.name.is_empty() { format!("the {kind}") } else { format!("the {kind} \"{}\"", t.name) };
        let which = if t.name.is_empty() || t.twin { format!(" [{}]", t.n) } else { String::new() };
        let beside = if t.near.is_empty() { String::new() } else { format!(" at \"{}\"", t.near) };
        format!("{named}{which}{beside}")
    });
    let need = || {
        its.clone().ok_or_else(|| Failure::invalid(format!("\"{}\" needs \"on\", the number of the thing.", step.act)))
    };
    Ok(match step.act.as_str() {
        "click" => format!("click {}", need()?),
        "type" => {
            let secret = thing.is_some_and(|t| t.secret) && !all;
            let what = if secret { "something secret".to_string() } else { format!("\"{}\"", step.text) };
            format!("type {what} into {}", need()?)
        }
        "choose" => format!("choose \"{}\" in {}", step.text, need()?),
        "press" => match its {
            Some(its) => format!("press {} in {its}", step.text),
            None => format!("press {} on the page", step.text),
        },
        "scroll" => match its {
            Some(its) => format!("scroll to {its}"),
            None => format!("scroll {}", if step.text.is_empty() { "down" } else { step.text.as_str() }),
        },
        "back" => "go back".into(),
        "reload" => "load the page again".into(),
        _ if step.text.is_empty() => "wait a moment".into(),
        _ => format!("wait for \"{}\"", step.text),
    })
}

/// Keys that send and change nothing, wherever they go.
fn moves_only(name: &str) -> bool {
    matches!(key(name), None | Some((_, _, 9 | 27 | 33 | 34, _)))
}

/// Everything a call wants to type. For whoever cannot tell which of it is a password.
pub fn typed(args: &Value) -> Vec<String> {
    let steps = args["steps"].as_array().into_iter().flatten().filter(|s| s["do"] == "type");
    steps.filter_map(|s| s["text"].as_str().map(str::to_string)).collect()
}

/// Why this step asks every time on a site that the user has not listed.
fn risk(step: &Step, state: &State) -> Option<&'static str> {
    let thing = step.on.and_then(|n| state.things.get(&n));
    let kind = thing.map_or("", |t| t.kind.as_str());
    match (step.act.as_str(), thing) {
        ("type", Some(t)) if t.secret => Some("Types a password, a code or payment details into this site."),
        // The script in the page says what only opens a page of the site or fills in a form. Anything else can do more.
        ("click" | "choose", Some(t)) if t.safe => None,
        ("click", _) => Some("Pressing this can send or change something on this site."),
        ("choose", _) => Some("Choosing this can send or change something on this site at once."),
        ("press", _) if !moves_only(&step.text) => {
            let quiet = match key(&step.text).map_or(0, |(_, _, number, _)| number) {
                // Backspace and Delete: in a field they only take away letters.
                8 | 46 => kind == "field",
                // Home, End and the arrows: they move, but in some things they also choose.
                35..=40 => thing.is_none_or(|t| t.safe || matches!(kind, "link" | "button" | "part")),
                _ => false,
            };
            (!quiet).then_some("This key can send or change something on this site.")
        }
        _ => None,
    }
}

/// The address, if it may be opened at all. The pages of the project are always among those, because no program answers
/// there: it is the folder the agent works in anyway.
fn address(text: &str, ctx: &Ctx) -> Result<Url> {
    match Url::parse(text.trim()) {
        Ok(url) if is_own(&url, ctx) => Ok(url),
        _ => check(text, &ctx.hosts),
    }
}

/// A page out of the folder of the project. Nobody else has anything to do with it: there is no shop and no account behind it.
fn is_own(url: &Url, ctx: &Ctx) -> bool {
    ctx.site.as_ref().is_some_and(|s| s.holds(url))
}

pub fn plan(name: &str, args: &Value, ctx: &Ctx) -> Result<Plan> {
    if name == "browser_open" {
        let url = address(text_of(args, "url"), ctx)?;
        let mut plan = Plan::new(Access::Network, format!("Open {} in a browser", short(url.as_str(), 300)));
        plan.subject = url.host_str().map(str::to_string);
        plan.details = json!({ "url": url.as_str() });
        if is_own(&url, ctx) {
            // The agent may have written it, and what a script sends out of it nobody sees.
            plan.why =
                Some("Runs a page of this project. Like any page, it can load and send things on the internet.".into());
        }
        return Ok(plan);
    }
    let session = ctx.browsers.get(&key_of(&ctx.owner, &ctx.agent)).ok_or_else(|| Failure::invalid(NO_PAGE))?;
    let state = held(&session.state);
    if !state.url.starts_with("http") {
        return Err(Failure::invalid(NO_PAGE));
    }
    if name == "browser_inspect" {
        // The user may have taken it off the list since it was opened.
        address(&state.url, ctx)?;
        let summary = match args["what"].as_str() {
            Some("picture") => "Take a picture of the page",
            Some("messages") => "Read what the scripts of the page reported",
            _ => "Look at the page",
        };
        return Ok(Plan::new(Access::Free, summary));
    }
    let url = address(&state.url, ctx)?;
    let mut plan = plan_steps(&state, args, &url, &ctx.hosts)?;
    if is_own(&url, ctx) {
        // Whatever it can do was agreed to when it was opened.
        (plan.access, plan.risk, plan.why) = (Access::Read, None, None);
    }
    Ok(plan)
}

fn plan_steps(state: &State, args: &Value, url: &Url, hosts: &[String]) -> Result<Plan> {
    let steps = steps_of(args, state);
    for step in &steps {
        if let Some(t) = step.on.and_then(|n| state.things.get(&n))
            && step.act == "click"
            && !t.to.is_empty()
            && !may_show(&t.to, state.site.as_ref(), hosts)
        {
            let why = if of_the_web(&t.to) {
                "leads to another site. Call browser_open with its address if you need it."
            } else {
                "would start another program on this computer, which is not done from here."
            };
            return Err(Failure::invalid(format!("[{}] {why}", t.n)).with(short(&t.to, 1_000)));
        }
        if step.act == "press" && key(&step.text).is_none() {
            return Err(Failure::invalid(format!("There is no key \"{}\".", step.text)));
        }
    }
    let said = steps.iter().map(|s| words(s, state, true)).collect::<Result<Vec<_>>>()?;
    let brief = steps.iter().map(|s| words(s, state, false)).collect::<Result<Vec<_>>>()?;
    let host = url.host_str().unwrap_or("").to_string();
    let mut plan = Plan::new(Access::Network, format!("On {host}: {}", middle_cut(&brief.join(", then "), 600)));
    plan.subject = Some(host);
    let agree = args["agree"] == true;
    plan.why = Some("Uses a page on the internet.".into());
    plan.details = json!({ "url": short(&state.url, ADDRESS), "steps": said, "agree": agree });
    let secret = |s: &&Step| s.act == "type" && s.on.and_then(|n| state.things.get(&n)).is_some_and(|t| t.secret);
    plan.hide = steps.iter().filter(secret).map(|s| s.text.clone()).filter(|t| !t.is_empty()).collect();
    let sends = steps.iter().find_map(|s| risk(s, state));
    if let Some(why) = sends.or(agree.then_some("Answers a question of the page with OK.")) {
        // Whoever puts a site on the list allows everything there, such as with a program that is being made on this
        // computer. Only a project where nothing may change wants to know it (see `decide`).
        if listed(url, hosts) {
            plan.details["sends"] = why.into();
        } else {
            plan.risk = Some(why.into());
        }
    }
    Ok(plan)
}

pub async fn run(name: &str, args: &Value, plan: &Plan, ctx: &Ctx) -> Result<Output> {
    let work = async {
        match name {
            "browser_open" => open(args, ctx).await,
            "browser_inspect" => inspect(args, ctx).await,
            _ => interact(args, plan, ctx).await,
        }
    };
    tokio::select! {
        _ = ctx.cancel.cancelled() => Err(Failure::new(FailureKind::Cancelled, "Stopped.")),
        done = work => done,
    }
}

fn room(ctx: &Ctx) -> usize {
    ctx.max_output * 3 / 4
}

async fn open(args: &Value, ctx: &Ctx) -> Result<Output> {
    let url = address(text_of(args, "url"), ctx)?;
    let session = ctx.browsers.open(ctx, is_local(&url)).await?;
    let _turn = session.turn.lock().await;
    session.begin(ctx, false);
    held(&session.state).notes.clear();
    let width = args["width"].as_u64().unwrap_or(1_280);
    let window = json!({ "width": width, "height": if width < 600 { 844 } else { 800 }, "deviceScaleFactor": 1, "mobile": width < 600 });
    session.ask("Emulation.setDeviceMetricsOverride", window, TO_ANSWER).await?;
    session.go(&url).await?;
    let seen = session.look().await?;
    let text = session.whole(&seen, 0, room(ctx));
    let title = if seen.title.is_empty() { seen.url.clone() } else { seen.title.clone() };
    Ok(Output {
        untrusted: true,
        data: json!({ "url": short(&seen.url, ADDRESS) }),
        ..Output::new(format!("Opened {}", middle_cut(&title, 200)), text)
    })
}

async fn inspect(args: &Value, ctx: &Ctx) -> Result<Output> {
    let session = ctx.browsers.get(&key_of(&ctx.owner, &ctx.agent)).ok_or_else(|| Failure::invalid(NO_PAGE))?;
    let _turn = session.turn.lock().await;
    session.begin(ctx, false);
    let find = text_of(args, "find").trim().to_lowercase();
    match args["what"].as_str() {
        Some("picture") => return picture(&session, args["whole"] == true, ctx).await,
        Some("messages") => {
            let mut state = held(&session.state);
            state.errors = 0;
            let fits = |m: &&String| find.is_empty() || m.to_lowercase().contains(&find);
            let lines: Vec<&str> = state.messages.iter().filter(fits).map(String::as_str).collect();
            let text =
                if lines.is_empty() { "The scripts of the page reported nothing.".into() } else { lines.join("\n") };
            let summary = match lines.len() {
                1 => "Read one message of the page".into(),
                n => format!("Read {n} messages of the page"),
            };
            let data = json!({ "url": short(&state.url, ADDRESS) });
            return Ok(Output { untrusted: true, data, ..Output::new(summary, text) });
        }
        _ => {}
    }
    let mut seen = session.look().await?;
    let text = if find.is_empty() {
        session.whole(&seen, args["start"].as_u64().unwrap_or(0) as usize, room(ctx))
    } else {
        let total = seen.lines.len();
        held(&session.state).lines.clone_from(&seen.lines);
        seen.lines.retain(|l| l.to_lowercase().contains(&find));
        let found = middle_cut(&seen.lines.join("\n"), room(ctx));
        format!("{}{} of {total} lines have these words:\n{found}", session.head(&seen), seen.lines.len())
    };
    Ok(Output {
        untrusted: true,
        data: json!({ "url": short(&seen.url, ADDRESS) }),
        ..Output::new(format!("Looked at {}", middle_cut(&seen.url, 200)), text)
    })
}

async fn picture(session: &Session, whole: bool, ctx: &Ctx) -> Result<Output> {
    let mut order = json!({ "format": "png" });
    if whole {
        let size = session.ask("Page.getLayoutMetrics", json!({}), TO_ANSWER).await?["cssContentSize"].take();
        let (width, height) = (size["width"].as_f64().unwrap_or(1_280.0), size["height"].as_f64().unwrap_or(800.0));
        order["captureBeyondViewport"] = true.into();
        // Longer ones are more than a graphics card, and a reader, can take.
        order["clip"] =
            json!({ "x": 0, "y": 0, "width": width.min(2_560.0), "height": height.min(8_000.0), "scale": 1 });
    }
    let v = session.ask("Page.captureScreenshot", order, Duration::from_secs(30)).await?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(v["data"].as_str().unwrap_or(""))
        .map_err(|_| Failure::failed("The browser gave no picture."))?;
    let url = held(&session.state).url.clone();
    let host = Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    let id = ctx.keep.keep(&format!("{host}.png"), "image/png", &bytes).map_err(Failure::failed)?;
    Ok(Output {
        data: json!({ "url": short(&url, ADDRESS), "picture": id }),
        ..Output::new(
            format!("Took a picture of {}", middle_cut(&url, 200)),
            format!(
                "The picture is kept as {id}. The user sees it in the chat. You cannot see it: read the page as text."
            ),
        )
    })
}

/// The OK to questions of the page holds for one call, also if that is stopped halfway.
struct Agreed<'a>(&'a Session);

impl Drop for Agreed<'_> {
    fn drop(&mut self) {
        held(&self.0.state).agree = false;
    }
}

async fn interact(args: &Value, plan: &Plan, ctx: &Ctx) -> Result<Output> {
    let session = ctx.browsers.get(&key_of(&ctx.owner, &ctx.agent)).ok_or_else(|| Failure::invalid(NO_PAGE))?;
    let _turn = session.turn.lock().await;
    let _agreed = Agreed(&session);
    session.begin(ctx, args["agree"] == true);
    let (steps, before, mut said, exactly) = {
        let state = held(&session.state);
        let steps = steps_of(args, &state);
        let all = steps.iter().map(|s| words(s, &state, true)).collect::<Result<Vec<_>>>()?;
        if plan.details["steps"] != json!(all) || plan.details["url"] != short(&state.url, ADDRESS).as_str() {
            return Err(Failure::failed("The page has changed since then. Look at it again."));
        }
        let listed_here = Url::parse(&state.url).is_ok_and(|u| listed(&u, &ctx.hosts) || is_own(&u, ctx));
        let brief = steps.iter().map(|s| words(s, &state, false)).collect::<Result<Vec<_>>>()?;
        (steps, state.url.clone(), brief, !listed_here)
    };
    let end = Instant::now() + FOR_STEPS;
    let mut stopped = None;
    for (i, step) in steps.iter().enumerate() {
        let late = || Failure::new(FailureKind::Timeout, "It took too long.");
        let done = if Instant::now() > end { Err(late()) } else { session.step(step, exactly).await };
        let done = match done {
            Ok(()) => session.settle_again().await,
            Err(e) => Err(e),
        };
        if let Err(e) = done {
            stopped = Some((i, e));
            break;
        }
    }
    let seen = session.look().await;
    let page = match &seen {
        Ok(seen) => session.news(seen, &before, room(ctx)),
        Err(e) => format!("The page cannot be read now: {}", e.message),
    };
    let url = seen.map(|s| short(&s.url, ADDRESS)).unwrap_or_default();
    let Some((at, why)) = stopped else {
        let all = said.join(", then ");
        let summary = format!("On the page: {}", middle_cut(&all, 400));
        return Ok(Output {
            untrusted: true,
            data: json!({ "url": url, "steps": said }),
            ..Output::new(summary, format!("Done: {all}.\n\n{page}"))
        });
    };
    // What the page says is not the word of the app, also where it explains why something did not work.
    let more = if why.outside.is_empty() { page } else { format!("{}\n\n{page}", why.outside) };
    if at == 0 {
        return Err(Failure::new(why.kind, why.message).with(more));
    }
    let failed = said.split_off(at);
    let text =
        format!("Done: {}.\nNot done: {}. {}\n\n{more}", said.join(", then "), failed.join(", then "), why.message);
    let summary = format!("Did {at} of {} steps, then stopped: {}", steps.len(), why.message);
    Ok(Output { untrusted: true, data: json!({ "url": url, "steps": said }), ..Output::new(summary, text) })
}
