//! Errands: questions that go to a chat website by hand. The app writes the text, the user takes it there and brings the
//! answer back. One conversation here can go on in many chats there, one after the other, and each of them gets to know what
//! it needs. A new one is begun because the old one is full or no longer fits. It is never a way around a limit.

use crate::agent::stopped;
use crate::brain::Note;
use crate::chats::{Conversation, KEPT, Origin, Stored, put};
use crate::context::turns;
use crate::crew::{Crew, own};
use crate::desk::Desk;
use crate::library::Hit;
use crate::live::{POINTED, in_words};
use crate::modes::Ending;
use crate::projects::Project;
use crate::skills::{CALLED, for_a_website};
use crate::websites::{self, SIGN, Website};
use domain::chat::{Message, Part, Role};
use domain::clock::HOUR;
use domain::error::{ErrorKind, ProviderError};
use domain::ids::new_id;
use domain::route::Sensitivity;
use domain::task::{ErrandStatus, Mode};
use domain::tokens::estimate_text;
use local::tune::grouped;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use store::{Connection, Db, Error, Result, Row, Transaction, optional, params};
use tools::{document_text, hash, middle_cut, short};

/// An answer may have so many letters.
const LONGEST: usize = 400_000;
/// A new chat there is filled so far by what comes along. The rest is for the answer and the next questions.
const BEGINS_WITH: f64 = 0.6;
/// Tokens for the beginnings of what has no room.
const BEGINNINGS: u32 = 800;
/// Letters of the last question and its answer, and of each one before them.
const LAST: usize = 12_000;
const EARLIER: usize = 3_000;
/// Nobody waits longer than this for a summary of what has no room.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Attach {
    pub id: String,
    pub name: String,
    pub mime: String,
}

/// What goes along with a question.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    /// Why a new chat is begun there although there was one. Empty: it is the first one, or the old one goes on.
    pub why: String,
    pub instructions: bool,
    pub summary: bool,
    /// So many earlier questions go along with their answers, of so many only the beginnings do, and so many have no room.
    pub turns: usize,
    pub beginnings: usize,
    pub left_out: usize,
    pub notes: usize,
    /// Parts of the project's files, such as "src/shop.rs:1-40".
    pub places: Vec<String>,
    /// Attached files whose text stands in the text.
    pub files: Vec<String>,
    /// What the user has to attach there by hand.
    pub attach: Vec<Attach>,
    /// Marks of the notes and places, so that a chat there is told nothing twice.
    pub things: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Errand {
    pub id: String,
    pub run_id: String,
    pub conversation_id: String,
    pub website: String,
    /// The chat there that goes on. None: the user begins a new one.
    pub web_chat_id: Option<String>,
    /// Exactly what is to be pasted there. It never changes.
    pub text: String,
    pub tokens: u32,
    pub about: About,
    /// The last message of the conversation when it was written. The answer belongs behind this one.
    #[serde(skip)]
    pub head: i64,
    #[serde(skip)]
    told: String,
    pub status: ErrandStatus,
    #[serde(skip)]
    answer_hash: Option<String>,
    pub message_id: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub ended_at: Option<i64>,
}

/// A chat on a website that belongs to a conversation here.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WebChat {
    pub id: String,
    #[serde(skip)]
    pub conversation_id: String,
    pub website: String,
    pub number: i64,
    /// As the user gave it. The app never opens it.
    pub address: String,
    /// Up to which message it knows the conversation, and what that beginning was made of.
    #[serde(skip)]
    pub seen: i64,
    #[serde(skip)]
    knows: String,
    /// What the instructions were when it was begun.
    #[serde(skip)]
    told: String,
    #[serde(skip)]
    things: Vec<String>,
    /// By our own careful guess. A website says nothing about it.
    pub tokens: u32,
    pub first_message_id: Option<String>,
    pub why: String,
    /// Why it is not used any more.
    pub closed: Option<String>,
    pub created_at: i64,
    pub used_at: i64,
}

/// What the user brings back. Everything but the text is what they say about it, and nobody checks it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Brought {
    pub text: String,
    /// The answer broke off there.
    pub partial: bool,
    pub model: String,
    pub address: String,
}

/// An errand that is over, without its text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Past {
    pub id: String,
    pub conversation_id: String,
    /// How the question began.
    pub question: String,
    pub website: String,
    pub status: ErrandStatus,
    pub tokens: u32,
    /// What stands below the answer: the website, and the model if the user named one.
    pub label: Option<String>,
    pub partial: bool,
    pub created_at: i64,
    pub ended_at: Option<i64>,
}

pub struct Errands {
    db: Arc<Db>,
}

fn errand(r: &store::rusqlite::Row) -> store::rusqlite::Result<Errand> {
    Ok(Errand {
        id: r.get("id")?,
        run_id: r.get("run_id")?,
        conversation_id: r.get("conversation_id")?,
        website: r.get("website")?,
        web_chat_id: r.get("web_chat_id")?,
        text: r.get("text")?,
        tokens: r.get("tokens")?,
        about: r.json("about_json")?,
        head: r.get("head")?,
        told: r.get("told")?,
        status: r.get::<_, String>("status")?.parse().unwrap_or(ErrandStatus::Cancelled),
        answer_hash: r.get("answer_hash")?,
        message_id: r.get("message_id")?,
        created_at: r.get("created_at")?,
        expires_at: r.get("expires_at")?,
        ended_at: r.get("ended_at")?,
    })
}

fn web_chat(r: &store::rusqlite::Row) -> store::rusqlite::Result<WebChat> {
    let website: String = r.get("website")?;
    // The table may have come with a backup that somebody else made, and this becomes a link.
    let address: String = r.get("address")?;
    let good = websites::find(&website).is_some_and(|w| w.fits(&address));
    Ok(WebChat {
        id: r.get("id")?,
        conversation_id: r.get("conversation_id")?,
        website,
        number: r.get("number")?,
        address: if good { address } else { String::new() },
        seen: r.get("seen")?,
        knows: r.get("knows")?,
        told: r.get("told")?,
        things: r.json("things_json")?,
        tokens: r.get("tokens")?,
        first_message_id: r.get("first_message_id")?,
        why: r.get("why")?,
        closed: r.get("closed")?,
        created_at: r.get("created_at")?,
        used_at: r.get("used_at")?,
    })
}

/// What the conversation is made of up to this message. A message never changes, so their names are enough. The numbers are
/// given out again after something was taken back.
fn made_of(c: &Connection, conversation_id: &str, upto: i64) -> Result<String> {
    let mut s = c.prepare_cached("SELECT id FROM messages WHERE conversation_id = ?1 AND n <= ?2 ORDER BY n")?;
    let ids = s.query_map(params![conversation_id, upto], |r| r.get::<_, String>(0))?;
    Ok(hash(ids.collect::<std::result::Result<Vec<_>, _>>()?.join("\n").as_bytes()))
}

/// Whatever a run was still waiting for is settled this way.
pub(crate) fn settle(tx: &Transaction, run_id: &str, status: ErrandStatus, now: i64) -> Result<usize> {
    let sql = "UPDATE errands SET status = ?2, ended_at = ?3 WHERE run_id = ?1 AND status = 'OPEN'";
    Ok(tx.prepare_cached(sql)?.execute(params![run_id, status.as_str(), now])?)
}

/// From the next question on, a new chat is begun there.
pub(crate) fn close_chats(tx: &Transaction, e: &Errand, why: &str) -> Result<()> {
    tx.execute(
        "UPDATE web_chats SET closed = ?3 WHERE conversation_id = ?1 AND website = ?2 AND closed IS NULL",
        params![e.conversation_id, e.website, why],
    )?;
    Ok(())
}

impl Errands {
    pub fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    pub fn get(&self, id: &str) -> Result<Errand> {
        let sql = "SELECT * FROM errands WHERE id = ?1";
        let found = self.db.read(|c| optional(c.prepare_cached(sql)?.query_row([id], errand)))?;
        found.ok_or_else(|| Error::other("This text is no longer there. Ask the question again."))
    }

    /// Everything that waits for the user, the oldest first.
    pub fn open(&self) -> Result<Vec<Errand>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT * FROM errands WHERE status = 'OPEN' ORDER BY created_at, rowid")?;
            Ok(s.query_map([], errand)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn open_of(&self, run_id: &str) -> Result<Option<Errand>> {
        let sql = "SELECT * FROM errands WHERE run_id = ?1 AND status = 'OPEN'";
        self.db.read(|c| optional(c.prepare_cached(sql)?.query_row([run_id], errand)))
    }

    /// The chats there that belong to a conversation, in the order in which they were begun.
    pub fn chats(&self, conversation_id: &str) -> Result<Vec<WebChat>> {
        self.db.read(|c| {
            let sql = "SELECT * FROM web_chats WHERE conversation_id = ?1 ORDER BY created_at, rowid";
            Ok(c.prepare_cached(sql)?.query_map([conversation_id], web_chat)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// The last errands that are over, the newest first. `website`: only of this one.
    pub fn past(&self, website: Option<&str>, limit: usize) -> Result<Vec<Past>> {
        let sql = "SELECT e.id, e.conversation_id, r.objective, e.website, e.status, e.tokens, m.route_label, m.status AS came, e.created_at, e.ended_at
            FROM errands e JOIN runs r ON r.id = e.run_id LEFT JOIN messages m ON m.id = e.message_id
            WHERE e.status <> 'OPEN' AND (?1 IS NULL OR e.website = ?1) ORDER BY e.ended_at DESC, e.rowid DESC LIMIT ?2";
        self.db.read(|c| {
            let mut s = c.prepare_cached(sql)?;
            let rows = s.query_map(params![website, limit as i64], |r| {
                Ok(Past {
                    id: r.get("id")?,
                    conversation_id: r.get("conversation_id")?,
                    question: short(&r.get::<_, String>("objective")?, 120),
                    website: r.get("website")?,
                    status: r.get::<_, String>("status")?.parse().unwrap_or(ErrandStatus::Cancelled),
                    tokens: r.get("tokens")?,
                    label: r.get("route_label")?,
                    partial: r.get::<_, Option<String>>("came")?.as_deref() == Some("partial"),
                    created_at: r.get("created_at")?,
                    ended_at: r.get("ended_at")?,
                })
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// In how many chats at each website conversations of the app go on.
    pub fn known_chats(&self) -> Result<Vec<(String, u32)>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT website, count(*) FROM web_chats GROUP BY website")?;
            Ok(s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Lets go of all chats at this website. The next question begins a new one there. The chats themselves are in the
    /// user's account, and only the user can delete them.
    pub fn forget_chats(&self, website: &str) -> Result<usize> {
        self.db.write(|tx| {
            let waits: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM errands WHERE website = ?1 AND status = 'OPEN')",
                [website],
                |r| r.get(0),
            )?;
            if waits {
                // Its text may only make sense in one of them.
                return Err(Error::other("A question still waits there. Bring its answer or stop it first."));
            }
            Ok(tx.execute("DELETE FROM web_chats WHERE website = ?1", [website])?)
        })
    }

    fn newest(&self, conversation_id: &str, website: &str) -> Result<Option<WebChat>> {
        Ok(self.chats(conversation_id)?.into_iter().rfind(|w| w.website == website))
    }

    /// Why this chat cannot go on. None: it can, as far as there is room in it.
    fn trouble(&self, w: &WebChat, told: &str) -> Result<Option<String>> {
        if w.closed.is_some() {
            return Ok(w.closed.clone());
        }
        if w.told != told {
            return Ok(Some("The instructions were changed since the last chat there was begun.".into()));
        }
        if w.knows != self.db.read(|c| made_of(c, &w.conversation_id, w.seen))? {
            return Ok(Some("Something was taken back here that the last chat there still knows.".into()));
        }
        Ok(None)
    }

    fn add(&self, e: &Errand) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO errands(id, run_id, conversation_id, website, web_chat_id, text, tokens, about_json, head, told, status, created_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    e.id, e.run_id, e.conversation_id, e.website, e.web_chat_id, e.text, e.tokens,
                    serde_json::to_string(&e.about)?, e.head, e.told, e.status.as_str(), e.created_at, e.expires_at
                ],
            )?;
            Ok(())
        })
    }

    /// Looks at what was brought before anything is written. None: exactly this answer is there already.
    pub(crate) fn check(&self, e: &Errand, b: &Brought) -> Result<Option<Brought>> {
        let text = b.text.replace("\r\n", "\n").trim().to_string();
        match e.status {
            ErrandStatus::Open => {}
            ErrandStatus::Answered if e.answer_hash.as_deref() == Some(&hash(text.as_bytes())) => return Ok(None),
            ErrandStatus::Answered => {
                let why = "This question has its answer already. Ask it again if you want to use another one.";
                return Err(Error::conflict(why));
            }
            ErrandStatus::Cancelled => {
                return Err(Error::conflict("This question was taken back, so its answer has no place any more."));
            }
            ErrandStatus::Expired => {
                return Err(Error::conflict(
                    "This text has waited too long and was given up. Ask again to get a new one.",
                ));
            }
        }
        let site = websites::find(&e.website);
        let site = site.ok_or_else(|| Error::other("This website is no longer on the list of the app."))?;
        let name = &site.name;
        if text.is_empty() {
            return Err(Error::other(format!("Paste the answer from {name} first.")));
        }
        if text.chars().count() > LONGEST {
            return Err(Error::other(format!(
                "An answer may have up to {LONGEST} letters. Bring the part that you need."
            )));
        }
        // Whoever presses "Paste" without having copied the answer still has the question in the clipboard.
        if text == e.text.trim() {
            return Err(Error::other(format!("This is the text that goes to {name}, not its answer.")));
        }
        let last = self.db.read(|c| {
            let sql = "SELECT text FROM messages WHERE conversation_id = ?1 AND n <= ?2 AND role = 'assistant' AND text <> '' ORDER BY n DESC LIMIT 1";
            optional(c.query_row(sql, params![e.conversation_id, e.head], |r| r.get::<_, String>(0)))
        })?;
        if text.chars().count() > 200 && last.is_some_and(|l| l.trim() == text) {
            return Err(Error::other("This is the answer from before. Copy the new one and paste it again."));
        }
        let address = b.address.trim();
        if !address.is_empty() && !site.fits(address) {
            return Err(Error::other(format!(
                "This is not the address of a chat at {name}. Copy it from your browser, or leave it empty."
            )));
        }
        let model = short(&b.model.replace(char::is_control, " "), 60);
        Ok(Some(Brought { text, partial: b.partial, model, address: address.into() }))
    }
}

/// Writes the answer into the conversation, and what the chat there knows from now on. All of it or nothing.
pub(crate) fn take(tx: &Transaction, e: &Errand, b: &Brought, now: i64) -> Result<String> {
    let (status, head): (String, Option<i64>) = tx.query_row(
        "SELECT status, (SELECT max(n) FROM messages WHERE conversation_id = e.conversation_id) FROM errands e WHERE id = ?1",
        [&e.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if status != ErrandStatus::Open.as_str() || head != Some(e.head) {
        let why = "Something else has happened in this conversation since the text was written, so its answer has no place here any more. Ask again.";
        return Err(Error::conflict(why));
    }
    let name = websites::find(&e.website).map_or(e.website.as_str(), |w| w.name.as_str());
    let label = if b.model.is_empty() { format!("{name}, by hand") } else { format!("{name} ({}), by hand", b.model) };
    let origin = Origin {
        run_id: Some(e.run_id.clone()),
        route_id: Some(format!("{SIGN}{}", e.website)),
        route_label: Some(label),
        partial: b.partial,
        ..Default::default()
    };
    let message = put(tx, &e.conversation_id, &Message::assistant(&b.text), &origin, now)?;
    let n: i64 = tx.query_row("SELECT n FROM messages WHERE id = ?1", [&message], |r| r.get(0))?;
    tx.execute(
        "UPDATE conversations SET updated_at = ?2, outside = coalesce(outside, ?3) WHERE id = ?1",
        params![e.conversation_id, now, "It comes from a chat with an answer from a website."],
    )?;
    let knows = made_of(tx, &e.conversation_id, n)?;
    let tokens = e.tokens.saturating_add(estimate_text(&b.text));
    let old: Option<String> = match &e.web_chat_id {
        Some(id) => optional(tx.query_row("SELECT things_json FROM web_chats WHERE id = ?1", [id], |r| r.get(0)))?,
        None => None,
    };
    let chat = match (&e.web_chat_id, old) {
        (Some(id), Some(old)) => {
            let mut things: Vec<String> = serde_json::from_str(&old).unwrap_or_default();
            things.extend(e.about.things.iter().cloned());
            tx.execute(
                "UPDATE web_chats SET seen = ?2, knows = ?3, things_json = ?4, tokens = tokens + ?5, used_at = ?6,
                   address = CASE WHEN ?7 = '' THEN address ELSE ?7 END WHERE id = ?1",
                params![id, n, knows, serde_json::to_string(&things)?, tokens, now, b.address],
            )?;
            id.clone()
        }
        _ => {
            close_chats(tx, e, &e.about.why)?;
            let id = new_id("web");
            tx.execute(
                "INSERT INTO web_chats(id, conversation_id, website, number, address, seen, knows, told, things_json, tokens, first_message_id, why, created_at, used_at)
                 VALUES (?1, ?2, ?3, (SELECT coalesce(max(number), 0) + 1 FROM web_chats WHERE conversation_id = ?2 AND website = ?3),
                   ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
                params![
                    id, e.conversation_id, e.website, b.address, n, knows, e.told,
                    serde_json::to_string(&e.about.things)?, tokens, message, e.about.why, now
                ],
            )?;
            id
        }
    };
    tx.execute(
        "UPDATE errands SET status = 'ANSWERED', answer_hash = ?2, message_id = ?3, web_chat_id = ?4, ended_at = ?5 WHERE id = ?1",
        params![e.id, hash(b.text.as_bytes()), message, chat, now],
    )?;
    Ok(message)
}

impl Desk {
    /// The website that stands behind this choice. When the question may not go there, the error says why.
    pub fn website(
        &self,
        route_id: &str,
        mode: Mode,
        project: Option<&Project>,
        through: &str,
    ) -> Result<&'static Website> {
        let id = route_id.strip_prefix(SIGN).unwrap_or(route_id);
        let site = websites::find(id);
        let site = site.ok_or_else(|| Error::other(format!("There is no website called \"{id}\" on the list.")))?;
        let name = &site.name;
        let why = match () {
            _ if self.settings.get().by_hand.off.contains(&site.id) => {
                format!("{name} is switched off. You can switch it on again on the page By hand.")
            }
            _ if !through.is_empty() => {
                format!("This chat goes on at {name}, by hand. Go on with it in the app, or pick another model there.")
            }
            _ if mode == Mode::DeepWork => {
                format!(
                    "A team of agents works with the tools of the app, and {name} cannot use them. Pick a model, or choose Smart."
                )
            }
            _ if project.is_some_and(|p| p.sensitivity != Sensitivity::Normal) => format!(
                "This project's text may only go where nobody learns from it, and {} does not promise that for its website.",
                site.maker
            ),
            _ => return Ok(site),
        };
        Err(Error::other(why))
    }

    /// So many tokens a chat there is trusted to hold.
    pub fn holds(&self, site: &Website) -> u32 {
        self.settings.get().by_hand.holds.get(&site.id).copied().unwrap_or(site.holds)
    }
}

/// How full a chat there may be before the next answer comes.
fn room(holds: u32, full: f64, answer: u32) -> u32 {
    let most = (f64::from(holds) * full) as u32;
    most.saturating_sub(answer.min(holds / 4)).max(holds / 4)
}

fn waits_for_you(site: &Website, until: i64) -> ProviderError {
    let what = format!("Take the text to {} and bring the answer back.", site.name);
    ProviderError { retry_at: Some(until), ..ProviderError::not_sent(ErrorKind::InterventionRequired, what) }
}

fn place(h: &Hit) -> String {
    format!("{}:{}-{}", h.path, h.first_line, h.last_line)
}

/// Something with the same name and other words is something else.
fn mark(name: &str, text: &str) -> String {
    format!("{name}#{}", hash(text.as_bytes()).chars().take(12).collect::<String>())
}

/// How earlier questions and their answers began, the newest ones that have room. Returns how many those are.
fn beginnings(turns: &[Vec<Stored>], room: u32) -> (String, usize) {
    let words = |t: &[Stored], role: Role| {
        let mut said = t.iter().filter(|m| m.message.role == role).map(|m| m.message.text());
        let said = if role == Role::User { said.next() } else { said.rfind(|t| !t.trim().is_empty()) };
        short(&said.unwrap_or_default(), 160)
    };
    let (mut out, mut left) = (Vec::new(), room);
    for t in turns.iter().rev() {
        let line = format!("- Me: {}\n  Assistant: {}", words(t, Role::User), words(t, Role::Assistant));
        let cost = estimate_text(&line);
        if cost > left {
            break;
        }
        left -= cost;
        out.push(line);
    }
    out.reverse();
    (out.join("\n"), out.len())
}

/// What a text is made of.
struct Load<'a> {
    before: &'a [Stored],
    /// The question itself, with the attached files that can go along as text.
    question: String,
    about: About,
    notes: Vec<Note>,
    hits: Vec<Hit>,
}

impl Crew {
    /// The question goes to a website, and the user takes it there. That is where the work of the app ends for now, so an
    /// "error" comes back, which says that it waits for them.
    pub async fn by_hand(self: &Arc<Self>, route_id: &str) -> std::result::Result<Ending, ProviderError> {
        let desk = &self.desk;
        let settings = desk.settings.get();
        let no = |why: &str| ProviderError::not_sent(ErrorKind::InvalidRequest, why);
        let site = desk.website(route_id, self.mode, self.project.as_deref(), "").map_err(|e| no(&e.to_string()))?;
        if self.stays_home() {
            return Err(no("This chat has used private notes, so it stays on your PCs."));
        }
        let id = self.conversation_id.as_ref().ok_or_else(|| no("There is no conversation for this question."))?;
        if let Some(open) = desk.errands.open_of(&self.run_id).map_err(own)? {
            return Err(waits_for_you(site, open.expires_at));
        }
        let all = desk.chats.messages(id, None, usize::MAX >> 1).map_err(own)?;
        // An older question that never got its answer is part of what was said before.
        let other = |m: &Stored| m.message.role != Role::User || m.run_id.as_ref() != Some(&self.run_id);
        let begins = all.iter().rposition(other).map_or(0, |i| i + 1);
        let (before, question) = all.split_at(begins);
        let head = question.last().map(|m| m.n).ok_or_else(|| no("There is no open question here. Ask again."))?;

        let holds = desk.holds(site);
        let most = room(holds, settings.by_hand.full, settings.context.answer_tokens);
        let (text, about) = self.carried(question, most / 3).map_err(own)?;
        if estimate_text(&text) > most {
            let why = format!(
                "This question is longer than what the app trusts {} to hold, which is about {} tokens with everything around it. Put the long part into a file and attach it there yourself, or change the number on the page By hand.",
                site.name,
                grouped(holds)
            );
            return Err(ProviderError::not_sent(ErrorKind::ContextTooLong, why));
        }
        let words = question.iter().map(|m| m.message.text()).collect::<Vec<_>>().join("\n");
        let notes = self.notes(&words, true).await?;
        let hits = match (&self.project, &self.workspace) {
            (Some(p), Some(w)) if self.mode != Mode::Instant => desk.look_up(p, w, &words, &self.control.cancel).await,
            _ => vec![],
        };
        let load = Load { before, question: text, about, notes, hits };
        let told = self.told();
        let newest = desk.errands.newest(id, &site.id).map_err(own)?;
        let trouble = match &newest {
            Some(w) => desk.errands.trouble(w, &told).map_err(own)?,
            None => Some(String::new()),
        };
        let (web_chat_id, text, about) = match (newest, trouble) {
            (Some(w), None) => {
                let (text, about) = self.more(&load, &w).map_err(own)?;
                if w.tokens.saturating_add(estimate_text(&text)) <= most {
                    (Some(w.id), text, about)
                } else {
                    let why = format!(
                        "The last chat there is nearly full: about {} of the {} tokens that it is trusted to hold.",
                        grouped(w.tokens),
                        grouped(holds)
                    );
                    let (text, about) = self.anew(id, &load, most, why).await?;
                    (None, text, about)
                }
            }
            (_, why) => {
                let (text, about) = self.anew(id, &load, most, why.unwrap_or_default()).await?;
                (None, text, about)
            }
        };
        if self.control.cancel.is_cancelled() {
            return Err(stopped());
        }
        let text = desk.redactor.clean(&text);
        let now = desk.clock.now();
        let new = Errand {
            id: new_id("errand"),
            run_id: self.run_id.clone(),
            conversation_id: id.clone(),
            website: site.id.clone(),
            web_chat_id,
            tokens: estimate_text(&text),
            text,
            about,
            head,
            told,
            status: ErrandStatus::Open,
            answer_hash: None,
            message_id: None,
            created_at: now,
            expires_at: now + i64::from(settings.by_hand.hours) * HOUR,
            ended_at: None,
        };
        desk.errands.add(&new).map_err(own)?;
        Err(waits_for_you(site, new.expires_at))
    }

    /// What the user and the project want in every answer. When that changes, a chat there that was told something else is
    /// not used any more.
    fn told(&self) -> String {
        let own = self.desk.settings.get().data.instructions.trim().to_string();
        let project = self.project.as_ref().map(|p| [p.name.trim(), p.description.trim(), p.instructions.trim()]);
        hash(format!("{own}\0{}", project.unwrap_or_default().join("\0")).as_bytes())
    }

    /// The question as it is carried. Attached files go along as text up to `room` tokens. All others are for the user to
    /// attach there.
    fn carried(&self, question: &[Stored], room: u32) -> Result<(String, About)> {
        let desk = &self.desk;
        let (mut out, mut about, mut left) = (Vec::new(), About::default(), room);
        for part in question.iter().flat_map(|m| &m.message.parts) {
            let data = match part {
                Part::Text { text } => {
                    out.push(text.trim().to_string());
                    continue;
                }
                Part::Image { data, .. } | Part::Audio { data, .. } | Part::File { data, .. } => data,
            };
            let Some(kept) = data.strip_prefix(KEPT).and_then(|id| desk.shelf.get(id).ok()) else { continue };
            if let Part::File { name, mime, .. } = part {
                let bytes = desk.shelf.bytes(&kept.id)?;
                if mime == POINTED {
                    out.push(desk.words().texts.fill("pointed", &[("text", &in_words(&bytes))]).trim().to_string());
                    continue;
                }
                if mime == CALLED {
                    out.push(for_a_website(&desk.words().texts, &bytes).trim().to_string());
                    continue;
                }
                let text = document_text(name, bytes).unwrap_or_default();
                let cost = estimate_text(&text);
                if !text.trim().is_empty() && cost <= left {
                    left -= cost;
                    out.push(format!("[Attached file {name}]\n{}\n[End of {name}]", text.trim_end()));
                    about.files.push(name.clone());
                    continue;
                }
            }
            out.push(format!("[I attach the file {} to this message.]", kept.name));
            about.attach.push(Attach { id: kept.id, name: kept.name, mime: kept.mime });
        }
        Ok((out.join("\n\n"), about))
    }

    /// Earlier questions and answers in words, the newest ones that fit into `room`. Returns how many those are.
    fn talk(&self, turns: &[Vec<Stored>], room: u32) -> Result<(String, usize)> {
        let (mut out, mut left) = (Vec::new(), room);
        for turn in turns.iter().rev() {
            let mut most = if out.is_empty() { LAST } else { EARLIER };
            let mut words = self.desk.in_words(turn, "Me", most)?;
            // Most questions are about the last answer, so it goes along even when there is only room for a part of it.
            while out.is_empty() && estimate_text(&words) > left && most > 400 {
                most /= 2;
                words = self.desk.in_words(turn, "Me", most)?;
            }
            let cost = estimate_text(&words);
            if cost > left {
                break;
            }
            left -= cost;
            out.push(words);
        }
        out.reverse();
        Ok((out.concat().trim().to_string(), out.len()))
    }

    /// Notes and parts of files as far as there is room for them, written down in `about`.
    fn things(&self, notes: &[&Note], hits: &[&Hit], room: u32, about: &mut About) -> [String; 2] {
        let texts = &self.desk.words().texts;
        let mut left = room.min(self.desk.settings.get().context.retrieve_tokens);
        let mut parts = Vec::new();
        for h in hits {
            let text = format!("--- {}\n{}", place(h), h.text.trim_end());
            let cost = estimate_text(&text);
            if cost > left {
                break;
            }
            left -= cost;
            parts.push(text);
            about.places.push(place(h));
            about.things.push(mark(&place(h), &h.text));
        }
        about.notes = notes.len();
        about.things.extend(notes.iter().map(|n| mark(&n.id, &n.text)));
        let notes = notes.iter().map(|n| format!("- {}", n.text)).collect::<Vec<_>>().join("\n");
        let fill = |key: &str, text: &str| match text {
            "" => String::new(),
            text => texts.fill(key, &[("text", text)]),
        };
        [fill("carry_notes", &notes), fill("carry_places", &parts.join("\n\n"))]
    }

    /// For a chat there that knows the rest: the question, and what is new since then.
    fn more(&self, load: &Load, chat: &WebChat) -> Result<(String, About)> {
        let texts = &self.desk.words().texts;
        let mut about = load.about.clone();
        let new = |name: &str, text: &str| !chat.things.contains(&mark(name, text));
        let notes: Vec<&Note> = load.notes.iter().filter(|n| new(&n.id, &n.text)).collect();
        let hits: Vec<&Hit> = load.hits.iter().filter(|h| new(&place(h), &h.text)).collect();
        let [notes, places] = self.things(&notes, &hits, u32::MAX, &mut about);
        let since = turns(load.before.iter().filter(|m| m.n > chat.seen).cloned().collect());
        let (talk, n) = self.talk(&since, u32::MAX)?;
        about.turns = n;
        let talk = if n > 0 { texts.fill("carry_meanwhile", &[("text", &talk)]) } else { String::new() };
        let before = [notes, talk, places].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
        let text = match before.as_str() {
            // Nothing but what the user typed.
            "" => load.question.clone(),
            before => texts.fill("carry_more", &[("before", before), ("question", &load.question)]),
        };
        Ok((text, about))
    }

    /// For a new chat there: everything that matters, as far as there is room. What has none is summed up by a model that
    /// may read this conversation and is free right now. Without one, the beginnings have to do.
    async fn anew(
        &self,
        id: &str,
        load: &Load<'_>,
        most: u32,
        why: String,
    ) -> std::result::Result<(String, About), ProviderError> {
        let desk = &self.desk;
        let room = (f64::from(most) * BEGINS_WITH) as u32;
        let mut c = desk.chats.get(id).map_err(own)?;
        let mut made = self.packet(load, &c, room).map_err(own)?;
        // One summary covers about half of what is new.
        for _ in 0..3 {
            if made.1.beginnings + made.1.left_out == 0 {
                break;
            }
            let job = desk.job_around(&c).map_err(own)?;
            let done = tokio::select! {
                biased;
                _ = self.control.cancel.cancelled() => return Err(stopped()),
                done = tokio::time::timeout(PATIENCE, desk.summarize(id, &job, true)) => done,
            };
            if !matches!(done, Ok(Ok(true))) {
                break;
            }
            c = desk.chats.get(id).map_err(own)?;
            made = self.packet(load, &c, room).map_err(own)?;
        }
        made.1.why = why;
        Ok(made)
    }

    fn packet(&self, load: &Load, c: &Conversation, room: u32) -> Result<(String, About)> {
        let texts = &self.desk.words().texts;
        let mut about = load.about.clone();
        let mut left = room.saturating_sub(estimate_text(&load.question));
        let mut takes = |text: String| {
            left = left.saturating_sub(estimate_text(&text));
            text
        };
        let own = self.desk.settings.get().data.instructions.trim().to_string();
        let project = self.project.as_deref();
        let wishes = [own.as_str(), project.map_or("", |p| p.instructions.trim())];
        let wishes = wishes.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join("\n\n");
        about.instructions = !wishes.is_empty();
        let mut parts = Vec::new();
        if about.instructions {
            parts.push(takes(texts.fill("carry_instructions", &[("text", &middle_cut(&wishes, 8_000))])));
        }
        if let Some(p) = project.filter(|p| !p.description.trim().is_empty()) {
            let values = [("name", p.name.trim()), ("text", &middle_cut(p.description.trim(), 4_000))];
            parts.push(takes(texts.fill("carry_project", &values)));
        }
        let summary = if load.before.is_empty() { "" } else { c.summary.trim() };
        about.summary = !summary.is_empty();
        let summary =
            if about.summary { takes(texts.fill("carry_summary", &[("text", summary)])) } else { String::new() };
        let third = left / 3;
        let [notes, places] = self.things(
            &load.notes.iter().collect::<Vec<_>>(),
            &load.hits.iter().collect::<Vec<_>>(),
            third,
            &mut about,
        );
        left = left.saturating_sub(estimate_text(&notes) + estimate_text(&places));

        let later = turns(load.before.iter().filter(|m| m.n > c.summary_upto).cloned().collect());
        let (talk, n) = self.talk(&later, left)?;
        let gone = &later[..later.len() - n];
        let (began, m) = beginnings(gone, BEGINNINGS.min(room / 6));
        (about.turns, about.beginnings, about.left_out) = (n, m, gone.len() - m);
        parts.extend([notes, summary]);
        if m > 0 {
            parts.push(texts.fill("carry_beginnings", &[("text", &began)]));
        }
        if n > 0 {
            parts.push(texts.fill("carry_talk", &[("text", &talk)]));
        }
        parts.push(places);
        let before = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
        let begun = if load.before.is_empty() { String::new() } else { texts.fill("carry_begun", &[]) };
        let text = match before.as_str() {
            "" => load.question.clone(),
            before => texts.fill("carry", &[("begun", &begun), ("before", before), ("question", &load.question)]),
        };
        Ok((text, about))
    }
}
