//! The way to the app from elsewhere: a bot of the user's own at Telegram or Discord. The app fetches what is written to
//! it, asks it as if it had been typed here, and sends the answer back, so nobody has to be able to reach this computer.
//!
//! Only one account is listened to. And because a telephone gets into other hands more easily than a computer, less can be
//! done from there: no administrator rights, nothing deleted without a yes in the app, no project the user did not open.

mod answer;
mod talk;
mod words;

use crate::desk::Desk;
use crate::runs::Runs;
use bots::discord::{self, Discord, Heard, Session, number_at};
use bots::telegram::{self, Telegram};
use bots::text::{Block, for_discord, for_telegram};
use bots::{Button, File, Letter, Person, Place, Trouble, What};
use domain::brand::brand;
use domain::clock::{DAY, MINUTE};
use domain::ids::new_secret;
use domain::route::Sensitivity;
use domain::task::Mode;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use store::{Error, Result, SecretStore, optional, params};
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

/// How long a code for a new owner holds, and how often it can be tried.
const CODE: i64 = 10 * MINUTE;
const TRIES: u8 = 5;
/// Seconds of one question to Telegram whether there is something new.
const POLL: u64 = 50;
/// The longest pause between two tries to reach a service.
const PAUSE: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Service {
    Telegram,
    Discord,
}

impl Service {
    pub const ALL: [Self; 2] = [Self::Telegram, Self::Discord];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Telegram => "telegram",
            Self::Discord => "discord",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Telegram => "Telegram",
            Self::Discord => "Discord",
        }
    }
    /// The entry of its token in the credential manager.
    fn slot(self) -> String {
        format!("bot:{}", self.as_str())
    }
}

impl FromStr for Service {
    type Err = ();
    fn from_str(text: &str) -> std::result::Result<Self, ()> {
        Self::ALL.into_iter().find(|s| s.as_str() == text).ok_or(())
    }
}

/// Where the services are.
#[derive(Debug, Clone)]
pub struct Addresses {
    pub telegram: String,
    pub discord: String,
}

impl Default for Addresses {
    fn default() -> Self {
        Self { telegram: telegram::ADDRESS.into(), discord: discord::ADDRESS.into() }
    }
}

enum Line {
    Telegram(Telegram),
    Discord(Discord),
}

impl Line {
    fn parts(&self, blocks: Vec<Block>) -> Vec<Vec<Block>> {
        match self {
            Self::Telegram(_) => for_telegram(blocks),
            Self::Discord(_) => for_discord(blocks),
        }
    }
    async fn send(
        &self,
        place: &Place,
        blocks: &[Block],
        buttons: &[Vec<Button>],
        silent: bool,
    ) -> std::result::Result<i64, Trouble> {
        match self {
            Self::Telegram(t) => t.send(place, blocks, buttons, silent).await,
            Self::Discord(d) => d.send(place, blocks, buttons, silent).await,
        }
    }
    async fn edit(&self, place: &Place, message: i64, blocks: &[Block]) -> std::result::Result<(), Trouble> {
        match self {
            Self::Telegram(t) => t.edit(place, message, blocks, &[]).await,
            Self::Discord(d) => d.edit(place, message, blocks, &[]).await,
        }
    }
    async fn fetch(&self, file: &File, most: usize) -> std::result::Result<Option<Vec<u8>>, Trouble> {
        match self {
            Self::Telegram(t) => t.fetch(file, most).await,
            Self::Discord(d) => d.fetch(file, most).await,
        }
    }
    async fn send_file(&self, place: &Place, name: &str, mime: &str, bytes: &[u8]) -> std::result::Result<(), Trouble> {
        match self {
            Self::Telegram(t) => t.send_file(place, name, mime, bytes, true).await,
            Self::Discord(d) => d.send_file(place, name, mime, bytes, true).await,
        }
    }
}

/// What the next chat of a place begins with.
#[derive(Debug, Clone, Default)]
struct Fresh {
    title: Option<String>,
    /// The topic has only a guessed name, so it gets the one of the chat.
    unnamed: bool,
    mode: Option<Mode>,
    project: Option<String>,
}

/// Whoever sends it to the bot becomes the one it listens to.
struct Code {
    text: String,
    until: i64,
    tries: u8,
    /// Chats in which was said what to do.
    hinted: HashSet<String>,
}

struct Now {
    open: bool,
    trouble: Option<String>,
    /// Chats with the bot can be divided into topics.
    topics: bool,
    /// Others could add the bot to a server of their own.
    public: bool,
    /// Seconds until the next try.
    wait: u64,
    /// When the next preview may go out.
    turn: Instant,
    fresh: HashMap<Place, Fresh>,
    /// Chats for which a question is being put together.
    busy: HashSet<String>,
    /// Letters whose sender knows that they wait.
    told: HashSet<i64>,
    /// Which answer a preview belongs to.
    drafts: HashMap<i64, String>,
    code: Option<Code>,
}

struct Bot {
    service: Service,
    /// Its number at the service.
    id: String,
    handle: String,
    line: Line,
    stop: CancellationToken,
    /// Something came, or something is done that others wait for.
    news: Notify,
    now: Mutex<Now>,
}

impl Bot {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits so long. False: it is over.
    async fn rest(&self, time: Duration) -> bool {
        tokio::select! {
            _ = self.stop.cancelled() => false,
            _ = sleep(time) => true,
        }
    }

    /// When the next preview may go out. All answers take turns, because a service only takes so many messages.
    fn turn(&self) -> Instant {
        let gap = match self.service {
            Service::Telegram => 1_100,
            Service::Discord => 2_500,
        };
        let mut now = self.now();
        let at = now.turn.max(Instant::now());
        now.turn = at + Duration::from_millis(gap);
        at
    }

    fn pause(&self, seconds: u64) {
        let mut now = self.now();
        now.turn = now.turn.max(Instant::now() + Duration::from_secs(seconds));
    }

    /// Tries until it has arrived, or until there is no sense in it.
    async fn surely<T, F>(&self, send: impl Fn() -> F) -> std::result::Result<T, Trouble>
    where
        F: Future<Output = std::result::Result<T, Trouble>>,
    {
        let mut pause = 2;
        loop {
            let trouble = match send().await {
                Err(t @ (Trouble::Away(_) | Trouble::Wait(_))) => t,
                said => return said,
            };
            if let Trouble::Wait(s) = trouble {
                pause = pause.max(s);
            }
            if !self.rest(Duration::from_secs(pause)).await {
                return Err(trouble);
            }
            pause = (pause * 2).min(PAUSE);
        }
    }

    /// Says something. Returns the number of its last message.
    async fn say(&self, place: &Place, blocks: Vec<Block>, buttons: &[Vec<Button>], silent: bool) -> Option<i64> {
        let all = self.line.parts(blocks);
        let mut last = None;
        for (n, part) in all.iter().enumerate() {
            if self.stop.is_cancelled() {
                return None;
            }
            let buttons = if n + 1 == all.len() { buttons } else { &[] };
            match self.surely(|| self.line.send(place, part, buttons, silent || n > 0)).await {
                Ok(id) => last = Some(id),
                Err(t) => {
                    tracing::info!("a message at {} did not arrive: {t}", self.service.name());
                    return None;
                }
            }
        }
        last
    }
}

/// What is written down about a bot.
#[derive(Debug, Clone, Default)]
struct Kept {
    bot_id: String,
    name: String,
    handle: String,
    hint: String,
    owner: Option<Person>,
    chat: Option<String>,
    last: Option<i64>,
    last_at: i64,
}

pub struct Away {
    desk: Arc<Desk>,
    runs: Arc<Runs>,
    secrets: Arc<dyn SecretStore>,
    user_agent: String,
    addresses: Addresses,
    bots: Mutex<BTreeMap<Service, Arc<Bot>>>,
    /// Bots are connected and taken away one at a time.
    one: tokio::sync::Mutex<()>,
}

/// Something chosen from a list, or a button. Its number says nothing about which messages were read.
fn is_press(letter: &Letter) -> bool {
    matches!(letter.what, What::Pressed { .. } | What::Words { press: Some(_), .. })
}

impl Away {
    pub fn new(runs: Arc<Runs>, secrets: Arc<dyn SecretStore>, user_agent: &str, addresses: Addresses) -> Arc<Self> {
        Arc::new(Self {
            desk: runs.desk.clone(),
            runs,
            secrets,
            user_agent: user_agent.into(),
            addresses,
            bots: Mutex::default(),
            one: Default::default(),
        })
    }

    fn line(&self, service: Service, token: &str) -> std::result::Result<Line, Trouble> {
        Ok(match service {
            Service::Telegram => Line::Telegram(Telegram::new(&self.user_agent, &self.addresses.telegram, token)?),
            Service::Discord => {
                // Discord wants to be told in exactly this way who asks.
                let version = self.user_agent.split('/').nth(1).unwrap_or("0");
                let agent = format!("DiscordBot ({}, {version})", brand().website);
                Line::Discord(Discord::new(&agent, &self.addresses.discord, token)?)
            }
        })
    }

    fn all(&self) -> MutexGuard<'_, BTreeMap<Service, Arc<Bot>>> {
        self.bots.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bot(&self, service: Service) -> Option<Arc<Bot>> {
        self.all().get(&service).cloned()
    }

    /// True if messages from elsewhere are answered here.
    pub fn is_on(&self) -> bool {
        !self.all().is_empty()
    }

    fn kept(&self, service: Service) -> Result<Option<Kept>> {
        self.desk.db.read(|c| {
            let mut s = c.prepare_cached("SELECT * FROM bots WHERE service = ?1")?;
            optional(s.query_row([service.as_str()], |r| {
                let name: String = r.get("owner_name")?;
                Ok(Kept {
                    bot_id: r.get("bot_id")?,
                    name: r.get("name")?,
                    handle: r.get("handle")?,
                    hint: r.get("hint")?,
                    owner: r.get::<_, Option<String>>("owner_id")?.map(|id| Person { id, name }),
                    chat: r.get("chat")?,
                    last: r.get("last_letter")?,
                    last_at: r.get("last_at")?,
                })
            }))
        })
    }

    // Connecting ---------------------------------------------------------------------------------

    /// Begins to read for every bot that is connected.
    pub fn start(self: &Arc<Self>) {
        for service in Service::ALL {
            let began = || -> std::result::Result<(), String> {
                let Some(kept) = self.kept(service).map_err(|e| e.to_string())? else { return Ok(()) };
                let token = self.secrets.get(&service.slot()).map_err(|e| e.to_string())?;
                let token = token.ok_or("its token is gone")?;
                self.desk.redactor.learn(&token);
                let line = self.line(service, &token).map_err(|t| t.to_string())?;
                self.set_up(service, &kept, line);
                Ok(())
            };
            if let Err(why) = began() {
                tracing::warn!("the bot at {} was not started: {why}", service.name());
            }
        }
    }

    fn set_up(self: &Arc<Self>, service: Service, kept: &Kept, line: Line) -> Arc<Bot> {
        let now = Now {
            open: false,
            trouble: None,
            topics: false,
            public: false,
            wait: 2,
            turn: Instant::now(),
            fresh: HashMap::new(),
            busy: HashSet::new(),
            told: HashSet::new(),
            drafts: HashMap::new(),
            code: None,
        };
        let bot = Arc::new(Bot {
            service,
            id: kept.bot_id.clone(),
            handle: kept.handle.clone(),
            line,
            stop: CancellationToken::new(),
            news: Notify::new(),
            now: Mutex::new(now),
        });
        self.all().insert(service, bot.clone());
        tokio::spawn(self.clone().read(bot.clone()));
        tokio::spawn(self.clone().work(bot.clone()));
        bot
    }

    fn take_down(&self, service: Service) {
        if let Some(bot) = self.all().remove(&service) {
            bot.stop.cancel();
        }
    }

    /// The app is closing. What was not answered yet is answered after the next start.
    pub fn close(&self) {
        self.all().values().for_each(|b| b.stop.cancel());
    }

    /// Takes a bot over after its service has accepted the token. Until then the one from before stays.
    pub async fn connect(self: &Arc<Self>, service: Service, token: &str) -> std::result::Result<(), String> {
        let _one = self.one.lock().await;
        let token = token.trim();
        if token.is_empty() {
            return Err("Paste the token first.".into());
        }
        // Whatever goes wrong now, no word about it may hold the token.
        self.desk.redactor.learn(token);
        let wrong = |t: Trouble| words::trouble(service, &t);
        let line = self.line(service, token).map_err(wrong)?;
        let mut kept = Kept { hint: token[token.len() - 4..].into(), ..Default::default() };
        let (mut topics, mut public) = (false, false);
        match &line {
            Line::Telegram(t) => {
                let list: Vec<_> = words::COMMANDS.iter().map(|c| (c.0, c.1)).collect();
                let me = t.prepare(&list, &words::about()).await.map_err(wrong)?;
                (kept.bot_id, kept.name, kept.handle, topics) = (me.id, me.name, me.handle, me.topics);
            }
            Line::Discord(d) => {
                let me = d.me().await.map_err(wrong)?;
                d.prepare(&me, &words::COMMANDS).await.map_err(wrong)?;
                (kept.bot_id, kept.name, public) = (me.id, me.name, me.public);
                kept.owner = Some(me.owner);
            }
        }
        self.write_down(service, &kept, token).map_err(|e| e.to_string())?;
        self.take_down(service);
        let bot = self.set_up(service, &kept, line);
        {
            let mut now = bot.now();
            (now.topics, now.public) = (topics, public);
        }
        if service == Service::Discord
            && let Err(why) = self.greet(&bot).await
        {
            tracing::info!("the first message at Discord did not arrive: {why}");
        }
        self.desk.hub.changed("bots");
        Ok(())
    }

    fn write_down(&self, service: Service, new: &Kept, token: &str) -> Result<()> {
        let now = self.desk.clock.now();
        self.secrets.set(&service.slot(), token)?;
        self.desk.db.write(|tx| {
            // Another bot knows neither its owner nor how far it was read.
            tx.execute("DELETE FROM bots WHERE service = ?1 AND bot_id <> ?2", [service.as_str(), &new.bot_id])?;
            tx.execute(
                "INSERT INTO bots(service, bot_id, name, handle, hint, last_letter, last_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
                 ON CONFLICT(service) DO UPDATE SET name = excluded.name, handle = excluded.handle, hint = excluded.hint",
                params![service.as_str(), new.bot_id, new.name, new.handle, new.hint, new.last, now],
            )?;
            if let Some(owner) = &new.owner {
                tx.execute(
                    "UPDATE bots SET chat = CASE WHEN owner_id = ?2 THEN chat END, owner_id = ?2, owner_name = ?3 WHERE service = ?1",
                    [service.as_str(), &owner.id, &owner.name],
                )?;
            }
            Ok(())
        })?;
        let what =
            json!({ "service": service.as_str(), "bot": new.name, "owner": new.owner.as_ref().map(|o| &o.name) });
        self.desk.db.audit(now, "bot_connected", &what)
    }

    /// Takes a bot away with its token. The chats stay in the app.
    pub async fn disconnect(&self, service: Service) -> Result<()> {
        let _one = self.one.lock().await;
        self.take_down(service);
        if let Some(token) = self.secrets.get(&service.slot())? {
            self.secrets.delete(&service.slot())?;
            self.desk.redactor.forget(&token);
        }
        self.desk.db.write(|tx| Ok(tx.execute("DELETE FROM bots WHERE service = ?1", [service.as_str()])?))?;
        self.desk.db.audit(self.desk.clock.now(), "bot_removed", &json!({ "service": service.as_str() }))?;
        self.desk.hub.changed("bots");
        Ok(())
    }

    /// Makes a code that says to Telegram's bot who its owner is.
    pub fn code(&self) -> std::result::Result<(), String> {
        let bot = self.bot(Service::Telegram).ok_or("Connect the bot first.")?;
        let text = new_secret("")[..10].to_string();
        bot.now().code = Some(Code { text, until: self.desk.clock.now() + CODE, tries: 0, hinted: HashSet::new() });
        self.desk.hub.changed("bots");
        Ok(())
    }

    /// Tries once more to write to the owner at Discord. False: the bot and they have no server in common yet.
    pub async fn hello(&self) -> std::result::Result<bool, String> {
        let _one = self.one.lock().await;
        let bot = self.bot(Service::Discord).ok_or("Connect the bot first.")?;
        self.greet(&bot).await
    }

    async fn greet(&self, bot: &Bot) -> std::result::Result<bool, String> {
        let kept = self.kept(bot.service).map_err(|e| e.to_string())?.unwrap_or_default();
        let (Line::Discord(line), Some(owner)) = (&bot.line, kept.owner) else { return Ok(false) };
        if kept.chat.is_some() {
            return Ok(true);
        }
        let said = async {
            let place = line.place_of(&owner.id).await?;
            let message = line.send(&place, &words::hello(bot.service, false), &[], false).await?;
            Ok((place, message))
        };
        match said.await {
            Ok((place, message)) => {
                // What was written before that was not for the app. The number tells it by Discord's clock, which this
                // computer's may not agree with.
                let sql = "UPDATE bots SET chat = ?2, last_letter = coalesce(last_letter, ?3) WHERE service = ?1";
                let row = params![bot.service.as_str(), place.chat, message];
                let done = self.desk.db.write(|tx| Ok(tx.execute(sql, row)?));
                done.map_err(|e| e.to_string())?;
                self.desk.hub.changed("bots");
                Ok(true)
            }
            Err(Trouble::Closed) => Ok(false),
            Err(t) => Err(words::trouble(bot.service, &t)),
        }
    }

    /// For the window.
    pub fn state(&self) -> Result<Value> {
        let mut out = json!({});
        for service in Service::ALL {
            out[service.as_str()] = match self.kept(service)? {
                Some(kept) => self.state_of(service, kept)?,
                None => Value::Null,
            };
        }
        Ok(out)
    }

    fn state_of(&self, service: Service, k: Kept) -> Result<Value> {
        let chats: i64 = self.desk.db.read(|c| {
            let sql = "SELECT count(*) FROM bot_chats WHERE service = ?1 AND bot_id = ?2";
            Ok(c.query_row(sql, [service.as_str(), &k.bot_id], |r| r.get(0))?)
        })?;
        let link = match service {
            Service::Telegram => format!("https://t.me/{}", k.handle),
            Service::Discord => format!("https://discord.com/oauth2/authorize?client_id={}&scope=bot", k.bot_id),
        };
        let mut out = json!({
            "name": k.name, "handle": k.handle, "hint": k.hint, "owner": k.owner.map(|o| o.name), "reached": k.chat.is_some(),
            "chats": chats, "link": link, "open": false, "topics": false, "public": false, "code": null,
            "trouble": "The app no longer has its token, or could not read it. Paste it once more.",
        });
        if let Some(bot) = self.bot(service) {
            let now = bot.now();
            out["open"] = now.open.into();
            out["trouble"] = json!(now.trouble);
            out["topics"] = now.topics.into();
            out["public"] = now.public.into();
            let code = now.code.as_ref().filter(|c| c.until > self.desk.clock.now());
            out["code"] = json!(code.map(|c| {
                json!({ "text": format!("{}-{}", &c.text[..5], &c.text[5..]), "link": format!("{link}?start={}", c.text), "until": c.until,
                    "lost": c.tries >= TRIES })
            }));
        }
        Ok(out)
    }

    /// Why what is said in this chat may not go through a messenger, which can read it. None: it may.
    fn closed(&self, service: Service, project: Option<&str>, conversation: Option<&str>) -> Option<String> {
        if !self.is_open(project) {
            return Some(talk::closed(service));
        }
        // One that cannot be looked at is not told either.
        let home = conversation.is_some_and(|c| self.desk.chats.get(c).map_or(true, |c| c.at_home));
        home.then(|| {
            "This chat has used private notes, so it stays on your PCs. Go on with it in the app. /new starts another one."
                .into()
        })
    }

    /// Whether what is said in this project may go through a messenger, which can read it.
    fn is_open(&self, project: Option<&str>) -> bool {
        let Some(id) = project else { return true };
        self.desk.settings.get().away.projects.iter().any(|p| p == id)
            && self.desk.projects.get(id).is_ok_and(|p| p.sensitivity == Sensitivity::Normal && !p.archived)
    }

    // Reading ------------------------------------------------------------------------------------

    /// Fetches what is written to the bot, until it is taken away.
    async fn read(self: Arc<Self>, bot: Arc<Bot>) {
        let mut session = None;
        loop {
            let ended = match &bot.line {
                Line::Telegram(line) => self.read_telegram(&bot, line).await,
                Line::Discord(line) => self.read_discord(&bot, line, &mut session).await,
            };
            let trouble = match ended {
                Err(trouble) if !bot.stop.is_cancelled() => trouble,
                _ => return,
            };
            tracing::warn!("the bot at {}: {trouble}", bot.service.name());
            let pause = {
                let mut now = bot.now();
                now.open = false;
                now.trouble = Some(words::trouble(bot.service, &trouble));
                let wait = now.wait;
                now.wait = (wait * 2).min(PAUSE);
                match trouble {
                    // Without a new token, or a change at the service, it would be the same every time.
                    Trouble::Token | Trouble::Refused(_) => None,
                    Trouble::Elsewhere => Some(30),
                    Trouble::Wait(s) => Some(s.max(wait)),
                    _ => Some(wait),
                }
            };
            self.desk.hub.changed("bots");
            let Some(pause) = pause else { return };
            if !bot.rest(Duration::from_secs(pause)).await {
                return;
            }
        }
    }

    fn went_well(&self, bot: &Bot) {
        let mut now = bot.now();
        now.wait = 2;
        if !now.open {
            (now.open, now.trouble) = (true, None);
            drop(now);
            self.desk.hub.changed("bots");
        }
    }

    async fn read_telegram(&self, bot: &Bot, line: &Telegram) -> std::result::Result<(), Trouble> {
        let own = |e: Error| Trouble::Away(e.to_string());
        let me = line.me().await?;
        bot.now().topics = me.topics;
        loop {
            let kept = self.kept(bot.service).map_err(own)?.unwrap_or_default();
            // After a week without news its numbers begin somewhere else, so an old one says nothing about new letters.
            let young = self.desk.clock.now() - kept.last_at < 2 * DAY;
            let from = kept.last.filter(|_| young).map(|n| n + 1);
            // The first look does not wait, so that the window knows at once whether it works.
            let wait = if bot.now().open { POLL } else { 0 };
            let (letters, last) = tokio::select! {
                _ = bot.stop.cancelled() => return Ok(()),
                got = line.letters(from, wait) => got?,
            };
            self.went_well(bot);
            let mut mine = Vec::new();
            for letter in letters {
                if self.owns(bot, &letter.from).map_err(own)? {
                    mine.push(letter);
                } else {
                    self.stranger(bot, &letter).await.map_err(own)?;
                }
            }
            self.take(bot, &mine, last).map_err(own)?;
        }
    }

    async fn read_discord(
        &self,
        bot: &Bot,
        line: &Discord,
        session: &mut Option<Session>,
    ) -> std::result::Result<(), Trouble> {
        let me = line.me().await?;
        bot.now().public = me.public;
        let (hear, mut heard) = mpsc::channel(1_000);
        let listening = async {
            // Gone when it ends, and then the other half ends too.
            let hear = hear;
            line.listen(session, &hear, &bot.stop).await
        };
        let reading = async {
            while let Some(news) = heard.recv().await {
                if let Err(e) = self.hear(bot, line, news).await {
                    tracing::warn!("what came from Discord could not be kept: {e}");
                }
            }
        };
        tokio::join!(listening, reading).0
    }

    async fn hear(&self, bot: &Bot, line: &Discord, news: Heard) -> Result<()> {
        let kept = self.kept(bot.service)?.unwrap_or_default();
        let letters = match news {
            Heard::Letter(letter) => vec![letter],
            Heard::Open { again } => {
                self.went_well(bot);
                let Some(chat) = kept.chat.filter(|_| !again) else { return Ok(()) };
                // As long ago as Telegram keeps them. Who asked before that does not wait any more.
                let after = kept.last.unwrap_or(0).max(number_at(self.desk.clock.now() - DAY));
                let missed = line.missed(&Place { chat, topic: None }, after).await;
                missed.map_err(|t| Error::other(t.to_string()))?
            }
        };
        let new: Vec<Letter> = letters.into_iter().filter(|l| is_press(l) || Some(l.id) > kept.last).collect();
        let last = new.iter().filter(|l| !is_press(l)).map(|l| l.id).max();
        self.take(bot, &new, last)
    }

    fn owns(&self, bot: &Bot, person: &Person) -> Result<bool> {
        Ok(self.kept(bot.service)?.and_then(|k| k.owner).is_some_and(|o| o.id == person.id))
    }

    /// Writes down what the owner sent, together with how far everything was read. So nothing gets lost, and nothing is
    /// asked twice.
    fn take(&self, bot: &Bot, letters: &[Letter], last: Option<i64>) -> Result<()> {
        let (now, service) = (self.desk.clock.now(), bot.service.as_str());
        let new = self.desk.db.write(|tx| {
            let sql = "SELECT owner_id FROM bots WHERE service = ?1 AND bot_id = ?2";
            let owner: Option<Option<String>> = optional(tx.query_row(sql, [service, &bot.id], |r| r.get(0)))?;
            let mut new = 0;
            for l in letters.iter().filter(|l| owner.as_ref().is_some_and(|o| o.as_ref() == Some(&l.from.id))) {
                new += tx.execute(
                    "INSERT OR IGNORE INTO bot_letters(service, id, place, what_json, sent_at, came_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![service, l.id, l.place.to_string(), serde_json::to_string(&l.what)?, l.sent, now],
                )?;
                tx.execute(
                    "UPDATE bots SET chat = coalesce(chat, ?2) WHERE service = ?1",
                    [service, &l.place.chat],
                )?;
            }
            if let Some(last) = last {
                tx.execute(
                    "UPDATE bots SET last_letter = ?3, last_at = ?4 WHERE service = ?1 AND bot_id = ?2",
                    params![service, bot.id, last, now],
                )?;
            }
            Ok(new)
        })?;
        if new > 0 {
            bot.news.notify_one();
        }
        Ok(())
    }

    /// Somebody the bot does not know. They get no answer, unless they have the code or the app waits for it.
    async fn stranger(&self, bot: &Bot, letter: &Letter) -> Result<()> {
        let What::Words { text, .. } = &letter.what else { return Ok(()) };
        let start = text.strip_prefix("/start");
        let said = start.unwrap_or(text).chars().filter(char::is_ascii_alphanumeric);
        let said = said.collect::<String>().to_ascii_lowercase();
        let (right, hint) = {
            let mut now = bot.now();
            let Some(code) = now.code.as_mut().filter(|c| c.until > self.desk.clock.now() && c.tries < TRIES) else {
                return Ok(());
            };
            let (right, tried) = (said == code.text, said.len() == code.text.len());
            // Somebody who only says hello has not tried it, and hears once what to do.
            code.tries += u8::from(tried);
            let hint = tried || start.is_some() && code.hinted.insert(letter.place.chat.clone());
            if right {
                now.code = None;
            }
            (right, hint)
        };
        if !right {
            if hint {
                let hint = words::say("Send me the code that the app on your computer shows.");
                bot.say(&letter.place, hint, &[], true).await;
                self.desk.hub.changed("bots");
            }
            return Ok(());
        }
        self.desk.db.write(|tx| {
            // Nothing of the one before goes on in the name of the new one.
            tx.execute("DELETE FROM bot_letters WHERE service = ?1", [bot.service.as_str()])?;
            tx.execute(
                "UPDATE bots SET owner_id = ?2, owner_name = ?3, chat = ?4 WHERE service = ?1",
                [bot.service.as_str(), &letter.from.id, &letter.from.name, &letter.place.chat],
            )?;
            Ok(())
        })?;
        let what = json!({ "service": bot.service.as_str(), "owner": letter.from.name });
        self.desk.db.audit(self.desk.clock.now(), "bot_owner", &what)?;
        self.desk.hub.changed("bots");
        let topics = bot.now().topics;
        bot.say(&letter.place, words::hello(bot.service, topics), &[], false).await;
        Ok(())
    }
}
