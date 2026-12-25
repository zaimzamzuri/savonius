//! The Brain: what the app keeps for later conversations. The models themselves never learn. The notebook beside them grows,
//! and whichever model answers gets the notes that fit. So it works with every model, and it moves to another computer as
//! one file.

pub mod carry;
pub mod learn;
pub mod meaning;
pub mod notebook;
#[cfg(test)]
mod tests;

use crate::chats::match_words;
use domain::clock::SharedClock;
use domain::ids::new_id;
use domain::redact::Redactor;
use domain::tokens::estimate_text;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use store::{Connection, Db, Error, Result, Transaction, optional, params};

pub const KINDS: [&str; 9] =
    ["fact", "decision", "lesson", "convention", "requirement", "constraint", "file", "bug", "note"];

/// Written by the user, or changed by them. Nothing takes its place by itself.
pub const YOU: &str = "you";
/// A model wrote it down with a tool, usually because the user asked for it.
pub const AGENT: &str = "agent";
/// The app found it in a conversation that had come to rest.
pub const LEARNED: &str = "learned";

/// In letters. A note is a sentence or two, and everything longer belongs in a file.
pub const LONGEST: usize = 2_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Models get it.
    #[default]
    On,
    /// The user has not said yes to it.
    Waiting,
    /// It is kept, and no model gets it.
    Off,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Waiting => "waiting",
            Self::Off => "off",
        }
    }
    fn of(text: &str) -> Self {
        // Something unknown is not given to anybody.
        [Self::On, Self::Waiting].into_iter().find(|s| s.as_str() == text).unwrap_or(Self::Off)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Note {
    pub id: String,
    /// None: it holds everywhere.
    pub project_id: Option<String>,
    pub kind: String,
    pub text: String,
    pub source: String,
    pub pinned: bool,
    /// Only models on the user's own computers get it.
    pub private: bool,
    pub state: State,
    /// Why it waits.
    pub why: Option<String>,
    /// The older note whose place it takes after a yes.
    pub instead_of: Option<String>,
    pub conversation_id: Option<String>,
    pub run_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NoteInput {
    pub kind: Option<String>,
    pub text: Option<String>,
    pub pinned: Option<bool>,
    pub private: Option<bool>,
    pub state: Option<State>,
    /// "" is "everywhere".
    pub project_id: Option<String>,
}

/// Which notes a request may get, and how much room there is for them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Want<'a> {
    pub project_id: Option<&'a str>,
    /// What it is about.
    pub text: &'a str,
    pub tokens: u32,
    /// Every model that will read it is on the user's own computers.
    pub at_home: bool,
    /// Room that is left goes to what else is known about the project.
    pub fill: bool,
    /// The user's general notes stay out of it, because another program asks.
    pub project_only: bool,
}

/// What the page asks for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// "" is "everywhere", nothing is "all of them".
    pub project_id: Option<String>,
    pub state: Option<State>,
    pub kind: Option<String>,
    pub source: Option<String>,
    pub private: Option<bool>,
    /// Without those that wait, because they are shown in their own place.
    pub settled: bool,
    pub words: String,
    pub skip: usize,
    pub limit: Option<usize>,
}

/// Conversations that nothing could be learned from yet: when each of them changed last, how often it was tried, and when
/// it is worth the next try.
type Later = HashMap<String, (i64, u32, i64)>;

pub struct Brain {
    db: Arc<Db>,
    clock: SharedClock,
    redactor: Arc<Redactor>,
    learning: tokio::sync::Mutex<()>,
    later: Mutex<Later>,
    /// Held while notes get their numbers.
    reading: tokio::sync::Mutex<()>,
    rests: AtomicI64,
    asked: Mutex<meaning::Asked>,
}

fn note(r: &store::rusqlite::Row) -> store::rusqlite::Result<Note> {
    Ok(Note {
        id: r.get("id")?,
        project_id: r.get("project_id")?,
        kind: r.get("kind")?,
        text: r.get("text")?,
        source: r.get::<_, Option<String>>("source")?.unwrap_or_else(|| YOU.into()),
        pinned: r.get("pinned")?,
        private: r.get("private")?,
        state: State::of(&r.get::<_, String>("state")?),
        why: r.get("why")?,
        instead_of: r.get("instead_of")?,
        conversation_id: r.get("conversation_id")?,
        run_id: r.get("run_id")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}

/// The words alone. Two notes that differ only in signs and capitals say the same.
fn plain(text: &str) -> String {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    words.map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

pub(crate) fn a_kind(kind: Option<&str>) -> Option<&str> {
    kind.filter(|k| KINDS.contains(k))
}

fn insert(tx: &Transaction, n: &Note) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO memories(id, project_id, kind, text, source, pinned, private, state, why, instead_of, conversation_id, run_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
    )?
    .execute(params![
        n.id, n.project_id, n.kind, n.text, n.source, n.pinned, n.private, n.state.as_str(), n.why, n.instead_of,
        n.conversation_id, n.run_id, n.created_at, n.updated_at
    ])?;
    Ok(())
}

fn get(c: &Connection, id: &str) -> Result<Option<Note>> {
    optional(c.prepare_cached("SELECT * FROM memories WHERE id = ?1")?.query_row([id], note))
}

/// One of the same place that says the same. One that is switched off counts as well, or it would come back again and again.
fn same(c: &Connection, project_id: Option<&str>, text: &str) -> Result<Option<Note>> {
    let words = plain(text);
    let mut s = c.prepare_cached("SELECT * FROM memories WHERE project_id IS ?1")?;
    let mut rows = s.query([project_id])?;
    while let Some(r) = rows.next()? {
        let n = note(r)?;
        if n.text == text || (!words.is_empty() && plain(&n.text) == words) {
            return Ok(Some(n));
        }
    }
    Ok(None)
}

/// Something that others wrote was read in this conversation. From now on its notes wait for a yes.
pub fn read_outside(db: &Db, conversation_id: &str, why: &str) -> Result<()> {
    db.write(|tx| {
        tx.execute("UPDATE conversations SET outside = ?2 WHERE id = ?1 AND outside IS NULL", [conversation_id, why])?;
        Ok(())
    })
}

impl Brain {
    pub fn new(db: Arc<Db>, clock: SharedClock, redactor: Arc<Redactor>) -> Self {
        Self {
            db,
            clock,
            redactor,
            learning: Default::default(),
            later: Default::default(),
            reading: Default::default(),
            rests: AtomicI64::new(0),
            asked: Default::default(),
        }
    }

    fn later(&self) -> MutexGuard<'_, Later> {
        self.later.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn asked(&self) -> MutexGuard<'_, meaning::Asked> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn rests_until(&self) -> i64 {
        self.rests.load(Ordering::Relaxed)
    }
    fn rest_until(&self, at: i64) {
        self.rests.store(at, Ordering::Relaxed);
    }
    /// How often it was tried since something was said there, and when the next try is due.
    fn tries(&self, conversation_id: &str, changed_at: i64) -> (u32, i64) {
        let known = self.later().get(conversation_id).copied();
        known.filter(|(at, ..)| *at == changed_at).map_or((0, 0), |(_, tries, next)| (tries, next))
    }
    fn try_later(&self, conversation_id: &str, changed_at: i64, tries: u32, at: i64) {
        self.later().insert(conversation_id.into(), (changed_at, tries, at));
    }
    fn forget_tries(&self, conversation_id: &str) {
        self.later().remove(conversation_id);
    }

    /// None: notes that hold everywhere.
    pub fn notes(&self, project_id: Option<&str>) -> Result<Vec<Note>> {
        self.db.read(|c| {
            let sql = "SELECT * FROM memories WHERE project_id IS ?1 ORDER BY pinned DESC, updated_at DESC, n DESC";
            Ok(c.prepare_cached(sql)?.query_map([project_id], note)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn note(&self, id: &str) -> Result<Note> {
        self.db.read(|c| get(c, id))?.ok_or_else(|| Error::other("This note is no longer there."))
    }

    /// Whether all of these are still what models may get to read.
    pub fn still(&self, notes: &[Note]) -> Result<bool> {
        self.db.read(|c| {
            for old in notes {
                let now = get(c, &old.id)?;
                if now.is_none_or(|n| (n.state, n.private, &n.text) != (State::On, old.private, &old.text)) {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    pub fn has(&self, id: &str) -> Result<bool> {
        Ok(self.db.read(|c| get(c, id))?.is_some())
    }

    /// Writes a new note down. One that says the same is given back instead, and a yes counts for that one, too.
    pub fn add(&self, new: Note) -> Result<Note> {
        let text = self.redactor.clean(new.text.trim());
        if text.is_empty() {
            return Err(Error::other("The note is empty."));
        }
        if text.chars().count() > LONGEST {
            return Err(Error::other(format!(
                "A note may have up to {LONGEST} letters. Put longer texts into a file."
            )));
        }
        let now = self.clock.now();
        let kind = a_kind(Some(&new.kind)).unwrap_or("note").to_string();
        let id = self.db.write(|tx| {
            if let Some(old) = same(tx, new.project_id.as_deref(), &text)? {
                if new.source == YOU && old.state != State::On {
                    tx.execute(
                        "UPDATE memories SET state = 'on', why = NULL, updated_at = ?2 WHERE id = ?1",
                        params![old.id, now],
                    )?;
                }
                return Ok(old.id);
            }
            let id = new_id("note");
            insert(tx, &Note { id: id.clone(), kind, text, created_at: now, updated_at: now, ..new })?;
            Ok(id)
        })?;
        self.note(&id)
    }

    /// What the user changes becomes their own. A yes to a note that waits also ends the one that it stands in for.
    pub fn change(&self, id: &str, input: &NoteInput) -> Result<Note> {
        let old = self.note(id)?;
        let text = input.text.as_deref().map(|t| self.redactor.clean(t.trim())).filter(|t| !t.is_empty());
        let text = text.unwrap_or_else(|| old.text.clone());
        if text.chars().count() > LONGEST {
            return Err(Error::other(format!(
                "A note may have up to {LONGEST} letters. Put longer texts into a file."
            )));
        }
        let project = match &input.project_id {
            Some(p) => Some(p.clone()).filter(|p| !p.is_empty()),
            None => old.project_id.clone(),
        };
        let state = input.state.unwrap_or(old.state);
        let reworded = text != old.text;
        self.db.write(|tx| {
            if state == State::On
                && let Some(before) = &old.instead_of
            {
                tx.execute("DELETE FROM memories WHERE id = ?1", [before])?;
            }
            tx.execute(
                "UPDATE memories SET text = ?2, kind = ?3, pinned = ?4, private = ?5, state = ?6, project_id = ?7, source = ?8,
                   why = CASE WHEN ?6 = 'waiting' THEN why END, instead_of = CASE WHEN ?6 = 'on' THEN NULL ELSE instead_of END,
                   updated_at = ?9 WHERE id = ?1",
                params![
                    id,
                    text,
                    a_kind(input.kind.as_deref()).unwrap_or(&old.kind),
                    input.pinned.unwrap_or(old.pinned),
                    input.private.unwrap_or(old.private),
                    state.as_str(),
                    project,
                    if reworded { YOU } else { &old.source },
                    self.clock.now()
                ],
            )?;
            Ok(())
        })?;
        self.note(id)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.db.write(|tx| {
            tx.execute("DELETE FROM memories WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Forgets what the app or a model wrote down in this conversation. What the user wrote or changed stays.
    pub fn forget(&self, conversation_id: &str) -> Result<usize> {
        self.db.write(|tx| {
            let sql = "DELETE FROM memories WHERE conversation_id = ?1 AND coalesce(source, 'you') <> 'you'";
            Ok(tx.execute(sql, [conversation_id])?)
        })
    }

    /// What was learned in this conversation, the oldest first.
    pub fn learned_in(&self, conversation_id: &str) -> Result<Vec<Note>> {
        self.db.read(|c| {
            let sql = "SELECT * FROM memories WHERE conversation_id = ?1 ORDER BY n";
            Ok(c.prepare_cached(sql)?.query_map([conversation_id], note)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// One page of them for the user, and how many there are of each sort.
    pub fn page(&self, f: &Filter) -> Result<Value> {
        let words = match_words(&f.words, true);
        let project = f.project_id.as_deref();
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT m.*, (SELECT title FROM conversations WHERE id = m.conversation_id) AS talk FROM memories m
                 WHERE (?1 IS NULL OR coalesce(m.project_id, '') = ?1) AND (?2 IS NULL OR m.state = ?2) AND (?3 IS NULL OR m.kind = ?3)
                   AND (?4 IS NULL OR m.private = ?4) AND (?5 IS NULL OR coalesce(m.source, 'you') = ?5)
                   AND (?6 = '' OR m.n IN (SELECT rowid FROM memories_fts WHERE memories_fts MATCH ?6))
                   AND (NOT ?9 OR m.state <> 'waiting')
                 ORDER BY m.state = 'waiting' DESC, m.pinned DESC, m.updated_at DESC, m.n DESC LIMIT ?7 OFFSET ?8",
            )?;
            let state = f.state.map(State::as_str);
            let most = f.limit.unwrap_or(100).clamp(1, 5_000);
            let args =
                params![project, state, f.kind, f.private, f.source, words, most as i64 + 1, f.skip as i64, f.settled];
            let rows = s.query_map(args, |r| Ok((note(r)?, r.get::<_, Option<String>>("talk")?)))?;
            let mut notes: Vec<Value> = Vec::new();
            for row in rows {
                let (note, talk) = row?;
                let mut note = json!(note);
                note["talk"] = json!(talk);
                notes.push(note);
            }
            let more = notes.len() > most;
            notes.truncate(most);
            Ok(json!({ "notes": notes, "more": more, "counts": counts(c)? }))
        })
    }

    pub fn waiting(&self) -> Result<i64> {
        self.db.read(|c| Ok(c.query_row("SELECT count(*) FROM memories WHERE state = 'waiting'", [], |r| r.get(0))?))
    }

    /// The notes that belong in a request: the pinned ones, then those that fit, then what else is known about the project,
    /// up to so many tokens. `meaning`: how close notes come to it in their meaning, the closest first.
    pub fn fitting(&self, w: &Want, meaning: &[String]) -> Result<Vec<Note>> {
        let all: Vec<Note> = self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT * FROM memories WHERE state = 'on' AND (project_id = ?1 OR (project_id IS NULL AND NOT ?3)) AND (private = 0 OR ?2)
                 ORDER BY project_id IS NULL, updated_at DESC, n DESC",
            )?;
            let rows = s.query_map(params![w.project_id, w.at_home, w.project_only], note)?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let by_words = self.db.read(|c| by_words(c, w.text, all.len()))?;
        let mut fits: HashMap<&str, f64> = HashMap::new();
        for list in [&by_words, &meaning.to_vec()] {
            for (place, id) in list.iter().enumerate() {
                if let Some(n) = all.iter().find(|n| n.id == *id) {
                    // Whoever is found both ways comes before whoever is found one way.
                    *fits.entry(&n.id).or_default() += 1.0 / (60 + place) as f64;
                }
            }
        }
        let fit = |n: &Note| fits.get(n.id.as_str()).copied().unwrap_or(0.0);
        // What the app has learned about other things than this project only comes along when it fits. So does everything
        // private, because it ties the conversation to the user's own computers.
        let known = |n: &Note| w.fill && !n.private && (n.project_id.is_some() || n.source != LEARNED);
        let mut order: Vec<&Note> = all.iter().filter(|n| n.pinned || fit(n) > 0.0 || known(n)).collect();
        order.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(fit(b).total_cmp(&fit(a))));
        let mut left = w.tokens;
        let mut out = Vec::new();
        for n in order {
            let cost = estimate_text(&n.text) + 4;
            if cost <= left {
                left -= cost;
                out.push(n.clone());
            }
        }
        Ok(out)
    }
}

pub(crate) fn common() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let lines = || include_str!("../../../config/common-words.txt").lines().filter(|l| !l.starts_with('#'));
    WORDS.get_or_init(|| lines().flat_map(str::split_whitespace).collect())
}

/// Notes that have telling words of this text in them, the best first. In a full notebook, a word that stands in more than
/// half of all notes tells nothing either.
fn by_words(c: &Connection, text: &str, all: usize) -> Result<Vec<String>> {
    let words: BTreeSet<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.chars().count() > 2)
        .map(str::to_lowercase)
        .filter(|w| !common().contains(w.as_str()))
        .collect();
    let most = if all < 20 { all } else { all / 2 } as i64;
    let mut count = c.prepare_cached("SELECT count(*) FROM memories_fts WHERE memories_fts MATCH ?1")?;
    let mut telling = Vec::new();
    // A long text is not looked up word by word to its end.
    for word in words.iter().take(400) {
        let n: i64 = count.query_row([format!("\"{word}\"")], |r| r.get(0))?;
        if n > 0 && n <= most {
            telling.push((n, word));
        }
    }
    telling.sort();
    let words = telling.iter().map(|(_, w)| w.as_str()).collect::<Vec<_>>().join(" ");
    let query = match_words(&words, false);
    if query.is_empty() {
        return Ok(vec![]);
    }
    let sql = "SELECT m.id FROM memories_fts JOIN memories m ON m.n = memories_fts.rowid WHERE memories_fts MATCH ?1 ORDER BY memories_fts.rank LIMIT 200";
    Ok(c.prepare_cached(sql)?.query_map([query], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
}

fn counts(c: &Connection) -> Result<Value> {
    let mut places: Vec<Value> = Vec::new();
    let mut s = c.prepare_cached(
        "SELECT project_id, count(*) AS notes, sum(state = 'waiting') AS waiting, sum(state = 'off') AS off, sum(private) AS private,
           sum(coalesce(source, 'you') = 'learned') AS learned FROM memories GROUP BY project_id",
    )?;
    let mut rows = s.query([])?;
    while let Some(r) = rows.next()? {
        places.push(json!({
            "project_id": r.get::<_, Option<String>>(0)?, "notes": r.get::<_, i64>(1)?, "waiting": r.get::<_, i64>(2)?,
            "off": r.get::<_, i64>(3)?, "private": r.get::<_, i64>(4)?, "learned": r.get::<_, i64>(5)?,
        }));
    }
    Ok(json!(places))
}
