//! What other programs can go on from. An answer belongs to one key, never changes once it has ended, and knows the one
//! before it. So a conversation is a chain, and two answers to the same one are two ways in which it goes on.

use crate::keys::Key;
use domain::chat::{Finish, Message, ToolCall, Usage};
use domain::clock::{DAY, SharedClock};
use domain::redact::Redactor;
use domain::task::AnswerStatus;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use store::{Db, Result, Row, Transaction, optional, params};

/// So many bytes are kept for one key. After that, what nobody has used for the longest time makes room.
const MOST: i64 = 100 * 1024 * 1024;
/// No conversation is longer. A list that leads back to itself could only come with a damaged file.
const LONGEST: i64 = 10_000;
/// For so long a request with the same "Idempotency-Key" is the same request.
pub const REPEATS: i64 = DAY;

/// All answers before this one, and this one itself.
const PAST: &str = "WITH RECURSIVE past(id, n) AS (SELECT ?1, 0 UNION ALL
      SELECT a.previous_id, p.n + 1 FROM past p JOIN answers a ON a.id = p.id WHERE a.previous_id IS NOT NULL AND p.n < ?2)";

/// How an answer ended, besides its words.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct End {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish: Option<Finish>,
    pub usage: Usage,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub routing: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Wrong>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wrong {
    pub code: String,
    pub message: String,
}

impl End {
    pub fn failed(code: &str, message: impl Into<String>) -> Self {
        Self { error: Some(Wrong { code: code.into(), message: message.into() }), ..Default::default() }
    }
}

/// An answer from its beginning to its end. What is new in a request is kept with it, and what came before is not.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub id: String,
    pub previous_id: Option<String>,
    pub status: AnswerStatus,
    pub asked: Vec<Message>,
    /// What the format of the program repeats of the request.
    pub about: Value,
    pub answer: Option<Message>,
    pub end: End,
    /// Nobody waits for it. The program looks again later.
    pub background: bool,
    /// Work of the app itself, and where its last word stands.
    pub run_id: Option<String>,
    pub conversation_id: Option<String>,
    pub message_id: Option<String>,
    pub created_at: i64,
    pub ended_at: Option<i64>,
}

impl Kept {
    pub fn new(id: String, now: i64) -> Self {
        Self {
            id,
            previous_id: None,
            status: AnswerStatus::InProgress,
            asked: vec![],
            about: Value::Null,
            answer: None,
            end: End::default(),
            background: false,
            run_id: None,
            conversation_id: None,
            message_id: None,
            created_at: now,
            ended_at: None,
        }
    }

    pub fn text(&self) -> String {
        self.answer.as_ref().map(Message::text).unwrap_or_default()
    }
    /// A model that said nothing at all leaves nothing to go on from.
    pub fn spoken(&self) -> Option<&Message> {
        self.answer.as_ref().filter(|m| !m.parts.is_empty() || !m.tool_calls.is_empty())
    }
    pub fn calls(&self) -> &[ToolCall] {
        self.answer.as_ref().map_or(&[], |m| &m.tool_calls)
    }

    /// `message_id`: where it stands in the app.
    pub fn complete(&mut self, answer: Message, end: End, message_id: Option<String>, now: i64) {
        self.status = match end.finish {
            Some(Finish::Length | Finish::Refused) => AnswerStatus::Incomplete,
            _ => AnswerStatus::Completed,
        };
        (self.answer, self.end, self.message_id, self.ended_at) = (Some(answer), end, message_id, Some(now));
    }
    pub fn fail(&mut self, end: End, now: i64) {
        (self.status, self.answer, self.end, self.ended_at) = (AnswerStatus::Failed, None, end, Some(now));
    }
    pub fn cancel(&mut self, now: i64) {
        self.fail(End::default(), now);
        self.status = AnswerStatus::Cancelled;
    }
}

/// Why nobody can go on from an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// It is not there, or it belongs to somebody else. Both look the same from outside.
    Missing,
    /// It is still being written.
    Open,
    /// It ended without words.
    Empty,
}

/// A conversation under a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub head: String,
    pub revision: i64,
}

/// The name under which a request may come again, whose it is, and a hash of what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub key_id: String,
    pub name: String,
    pub asked: String,
}

/// What such a request has led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Earlier {
    pub asked: String,
    pub run_id: Option<String>,
    pub answer_id: Option<String>,
}

pub struct Answers {
    db: Arc<Db>,
    clock: SharedClock,
    redactor: Arc<Redactor>,
}

fn kept(r: &store::rusqlite::Row) -> store::rusqlite::Result<Kept> {
    Ok(Kept {
        id: r.get("id")?,
        previous_id: r.get("previous_id")?,
        status: r.get::<_, String>("status")?.parse().unwrap_or(AnswerStatus::Failed),
        asked: r.json("asked_json")?,
        about: r.json("about_json")?,
        answer: match r.get::<_, Option<String>>("answer_json")? {
            Some(_) => Some(r.json("answer_json")?),
            None => None,
        },
        end: r.json("end_json")?,
        background: r.get("background")?,
        run_id: r.get("run_id")?,
        conversation_id: r.get("conversation_id")?,
        message_id: r.get("message_id")?,
        created_at: r.get("created_at")?,
        ended_at: r.get("ended_at")?,
    })
}

/// The words as they go into the database.
struct Words {
    asked: String,
    about: String,
    answer: Option<String>,
    end: String,
}

fn put(tx: &Transaction, key: &Key, k: &Kept, w: &Words, now: i64) -> Result<()> {
    let size = w.asked.len() + w.about.len() + w.answer.as_ref().map_or(0, String::len);
    tx.prepare_cached(
        "INSERT INTO answers(id, key_id, project_id, previous_id, status, asked_json, about_json, answer_json, end_json, background,
                             run_id, conversation_id, message_id, size, created_at, ended_at, used_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
    )?
    .execute(params![
        k.id,
        key.id,
        key.scopes.project_id,
        k.previous_id,
        k.status.as_str(),
        w.asked,
        w.about,
        w.answer,
        w.end,
        k.background,
        k.run_id,
        k.conversation_id,
        k.message_id,
        size as i64,
        k.created_at,
        k.ended_at,
        now
    ])?;
    if let Some(before) = &k.previous_id {
        let sql = format!("{PAST} UPDATE answers SET used_at = ?3 WHERE id IN (SELECT id FROM past)");
        tx.prepare_cached(&sql)?.execute(params![before, LONGEST, now])?;
    }
    make_room(tx, &key.id, MOST, now)
}

fn note(tx: &Transaction, mark: &Mark, run_id: Option<&str>, answer_id: Option<&str>, now: i64) -> Result<()> {
    tx.prepare_cached(
        "INSERT OR REPLACE INTO repeats(key_id, name, asked, run_id, answer_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![mark.key_id, mark.name, mark.asked, run_id, answer_id, now])?;
    Ok(())
}

/// The youngest of a chain goes first. What it is built on can still be gone on from, but not the other way round.
fn make_room(tx: &Transaction, key_id: &str, most: i64, now: i64) -> Result<()> {
    let all: i64 = tx
        .prepare_cached("SELECT coalesce(sum(size), 0) FROM answers WHERE key_id = ?1")?
        .query_row([key_id], |r| r.get(0))?;
    let mut over = all - most;
    if over <= 0 {
        return Ok(());
    }
    let mut s = tx.prepare(
        "SELECT id, size FROM answers WHERE key_id = ?1 AND used_at < ?2 AND status <> 'IN_PROGRESS' ORDER BY used_at, created_at DESC, rowid DESC",
    )?;
    let mut rows = s.query(params![key_id, now])?;
    let mut old: Vec<String> = Vec::new();
    while over > 0
        && let Some(r) = rows.next()?
    {
        old.push(r.get(0)?);
        over -= r.get::<_, i64>(1)?;
    }
    for id in old {
        tx.prepare_cached("DELETE FROM answers WHERE id = ?1")?.execute([id])?;
    }
    Ok(())
}

impl Answers {
    pub fn new(db: Arc<Db>, clock: SharedClock, redactor: Arc<Redactor>) -> Self {
        Self { db, clock, redactor }
    }

    /// A program may send a file with a key in it that the app keeps for the user. Such a key stands in no database.
    fn words(&self, k: &Kept) -> Result<Words> {
        let clean = |v: Value| self.redactor.own(&v).to_string();
        Ok(Words {
            asked: clean(serde_json::to_value(&k.asked)?),
            about: clean(k.about.clone()),
            answer: k.answer.as_ref().map(serde_json::to_value).transpose()?.map(clean),
            end: clean(serde_json::to_value(&k.end)?),
        })
    }

    /// Writes an answer down as it is now, at its beginning or after its end. `mark`: when the same request comes again, this
    /// is what it gets.
    pub fn begin(&self, key: &Key, k: &Kept, mark: Option<&Mark>) -> Result<()> {
        let (now, words) = (self.clock.now(), self.words(k)?);
        self.db.write(|tx| {
            put(tx, key, k, &words, now)?;
            mark.map_or(Ok(()), |m| note(tx, m, k.run_id.as_deref(), Some(&k.id), now))
        })
    }

    /// Writes down how it ended. False: it had ended already, or somebody has deleted it.
    pub fn end(&self, k: &Kept, mark: Option<&Mark>) -> Result<bool> {
        let w = self.words(k)?;
        let more = w.answer.as_ref().map_or(0, String::len) as i64;
        let now = self.clock.now();
        self.db.write(|tx| {
            let rows = tx
                .prepare_cached(
                    "UPDATE answers SET status = ?2, answer_json = ?3, end_json = ?4, message_id = ?5, ended_at = ?6, size = size + ?7
                     WHERE id = ?1 AND status = 'IN_PROGRESS'",
                )?
                .execute(params![k.id, k.status.as_str(), w.answer, w.end, k.message_id, k.ended_at, more])?;
            // One that failed is no answer, and the same request may try again.
            if let Some(mark) = mark.filter(|_| rows > 0 && k.status.has_words()) {
                note(tx, mark, k.run_id.as_deref(), Some(&k.id), now)?;
            }
            Ok(rows > 0)
        })
    }

    /// For the app itself, whoever asked for it.
    pub fn read(&self, id: &str) -> Result<Option<Kept>> {
        self.db.read(|c| optional(c.prepare_cached("SELECT * FROM answers WHERE id = ?1")?.query_row([id], kept)))
    }

    /// Only the same key sees it, and only while it works in the same project.
    pub fn get(&self, key: &Key, id: &str) -> Result<Option<Kept>> {
        self.db.read(|c| {
            let sql = "SELECT * FROM answers WHERE id = ?1 AND key_id = ?2 AND project_id IS ?3";
            optional(c.prepare_cached(sql)?.query_row(params![id, key.id, key.scopes.project_id], kept))
        })
    }

    /// The whole conversation up to this answer, the oldest first.
    pub fn past(&self, key: &Key, id: &str) -> Result<std::result::Result<Vec<Kept>, Gap>> {
        let all: Vec<Option<Kept>> = self.db.read(|c| {
            let sql = format!(
                "{PAST} SELECT a.* FROM past p LEFT JOIN answers a ON a.id = p.id AND a.key_id = ?3 AND a.project_id IS ?4 ORDER BY p.n DESC"
            );
            let mut s = c.prepare_cached(&sql)?;
            let rows = s.query_map(params![id, LONGEST, key.id, key.scopes.project_id], |r| {
                if r.get::<_, Option<String>>("id")?.is_some() { kept(r).map(Some) } else { Ok(None) }
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let Some(all) = all.into_iter().collect::<Option<Vec<Kept>>>() else { return Ok(Err(Gap::Missing)) };
        Ok(match all.iter().find(|k| !k.status.has_words()) {
            Some(k) if k.status == AnswerStatus::InProgress => Err(Gap::Open),
            Some(_) => Err(Gap::Empty),
            None => Ok(all),
        })
    }

    /// True: it was there. What was built on it can no longer be gone on from.
    pub fn forget(&self, key: &Key, id: &str) -> Result<bool> {
        self.db.write(|tx| {
            let sql = "DELETE FROM answers WHERE id = ?1 AND key_id = ?2 AND project_id IS ?3";
            Ok(tx.execute(sql, params![id, key.id, key.scopes.project_id])? > 0)
        })
    }

    /// Everything that is kept for this key, except what is being worked on.
    pub fn clear(&self, key_id: &str) -> Result<usize> {
        self.db
            .write(|tx| Ok(tx.execute("DELETE FROM answers WHERE key_id = ?1 AND status <> 'IN_PROGRESS'", [key_id])?))
    }

    /// How many answers are kept for each key, and how many bytes they take.
    pub fn sizes(&self) -> Result<HashMap<String, (i64, i64)>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT key_id, count(*), sum(size) FROM answers GROUP BY key_id")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    // Conversations with a name ------------------------------------------------------------------

    pub fn thread(&self, key: &Key, name: &str) -> Result<Option<Thread>> {
        self.db.read(|c| {
            let sql = "SELECT head, revision FROM threads WHERE key_id = ?1 AND project = ?2 AND name = ?3";
            let project = key.scopes.project_id.as_deref().unwrap_or_default();
            optional(
                c.prepare_cached(sql)?
                    .query_row(params![key.id, project, name], |r| Ok(Thread { head: r.get(0)?, revision: r.get(1)? })),
            )
        })
    }

    /// Adds an answer that has ended well. False: the conversation is not where it was when the answer began.
    pub fn add(&self, key: &Key, name: &str, revision: i64, k: &Kept, mark: Option<&Mark>) -> Result<bool> {
        let (now, words) = (self.clock.now(), self.words(k)?);
        let project = key.scopes.project_id.as_deref().unwrap_or_default();
        self.db.write(|tx| {
            let sql = "SELECT revision FROM threads WHERE key_id = ?1 AND project = ?2 AND name = ?3";
            let there: Option<i64> =
                optional(tx.prepare_cached(sql)?.query_row(params![key.id, project, name], |r| r.get(0)))?;
            if there.unwrap_or(0) != revision {
                return Ok(false);
            }
            put(tx, key, k, &words, now)?;
            tx.prepare_cached(
                "INSERT INTO threads(key_id, project, name, head, revision) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (key_id, project, name) DO UPDATE SET head = excluded.head, revision = excluded.revision",
            )?
            .execute(params![key.id, project, name, k.id, revision + 1])?;
            mark.map_or(Ok(true), |m| note(tx, m, k.run_id.as_deref(), Some(&k.id), now).map(|()| true))
        })
    }

    // Requests that come twice -------------------------------------------------------------------

    /// What the last request with this name has led to, if there is anything left of it.
    pub fn begun(&self, key_id: &str, name: &str) -> Result<Option<Earlier>> {
        let after = self.clock.now() - REPEATS;
        self.db.read(|c| {
            let sql = "SELECT asked, run_id, answer_id FROM repeats
                       WHERE key_id = ?1 AND name = ?2 AND created_at > ?3 AND coalesce(run_id, answer_id) IS NOT NULL";
            let earlier =
                |r: &store::rusqlite::Row| Ok(Earlier { asked: r.get(0)?, run_id: r.get(1)?, answer_id: r.get(2)? });
            optional(c.prepare_cached(sql)?.query_row(params![key_id, name, after], earlier))
        })
    }

    /// Work of the app was begun for it.
    pub fn note_run(&self, mark: &Mark, run_id: &str) -> Result<()> {
        let now = self.clock.now();
        self.db.write(|tx| note(tx, mark, Some(run_id), None, now))
    }

    // Now and then -------------------------------------------------------------------------------

    /// Answers in the background that have not ended yet.
    pub fn open(&self) -> Result<Vec<Kept>> {
        self.db.read(|c| {
            let sql = "SELECT * FROM answers WHERE status = 'IN_PROGRESS' AND background ORDER BY created_at";
            Ok(c.prepare_cached(sql)?.query_map([], kept)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// After a start nobody writes an answer any more that somebody was waiting for.
    pub fn recover(&self) -> Result<usize> {
        let end = End::failed("server_error", "The app was closed while the answer was being written.");
        let now = self.clock.now();
        self.db.write(|tx| {
            Ok(tx.execute(
                "UPDATE answers SET status = 'FAILED', end_json = ?1, ended_at = ?2 WHERE status = 'IN_PROGRESS' AND NOT background",
                params![serde_json::to_string(&end)?, now],
            )?)
        })
    }

    /// Forgets what nobody has used for so many days. 0: nothing.
    pub fn prune(&self, days: u32) -> Result<usize> {
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute("DELETE FROM repeats WHERE created_at <= ?1", [now - REPEATS])?;
            if days == 0 {
                return Ok(0);
            }
            let sql = "DELETE FROM answers WHERE used_at < ?1 AND status <> 'IN_PROGRESS'";
            Ok(tx.execute(sql, [now - i64::from(days) * DAY])?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{KeyInput, Keys};
    use domain::clock::{Clock, ManualClock};
    use serde_json::json;

    struct Bench {
        answers: Answers,
        clock: Arc<ManualClock>,
        db: Arc<Db>,
        key: Key,
        other: Key,
    }

    fn bench() -> Bench {
        let db = Arc::new(Db::memory().unwrap());
        let clock = ManualClock::at(1_000_000);
        let keys = Keys::new(db.clone(), clock.clone());
        let make = |name: &str| {
            let made = keys.create(&KeyInput { name: name.into(), ..Default::default() }).unwrap();
            keys.find(made["secret"].as_str().unwrap()).unwrap().unwrap()
        };
        let (key, other) = (make("Editor"), make("Other"));
        let redactor = Arc::new(Redactor::default());
        redactor.learn("gsk_the-key-of-the-user");
        Bench { answers: Answers::new(db.clone(), clock.clone(), redactor), clock, db, key, other }
    }

    fn fresh(id: &str, now: i64) -> Kept {
        Kept { asked: vec![Message::user(format!("q{id}"))], ..Kept::new(id.into(), now) }
    }
    fn answered(k: Kept, now: i64) -> Kept {
        let end = End { finish: Some(Finish::Stop), ..Default::default() };
        let answer = Some(Message::assistant(format!("a{}", k.id)));
        Kept { status: AnswerStatus::Completed, answer, end, ended_at: Some(now), ..k }
    }

    impl Bench {
        /// An answer that is there: "q1" is answered with "a1".
        fn say(&self, id: &str, before: Option<&str>) {
            self.clock.advance(1_000);
            let now = self.clock.now();
            let k = Kept { previous_id: before.map(str::to_string), ..fresh(id, now) };
            self.answers.begin(&self.key, &k, None).unwrap();
            assert!(self.answers.end(&answered(k, now), None).unwrap());
        }
        fn words(&self, id: &str) -> std::result::Result<String, Gap> {
            let past = self.answers.past(&self.key, id).unwrap()?;
            let words = |k: &Kept| [k.asked[0].text(), k.answer.as_ref().unwrap().text()].join(" ");
            Ok(past.iter().map(words).collect::<Vec<_>>().join(" "))
        }
        fn ids(&self) -> Vec<String> {
            let read = |c: &store::Connection| {
                let mut s = c.prepare("SELECT id FROM answers ORDER BY id")?;
                Ok(s.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
            };
            self.db.read(read).unwrap()
        }
    }

    #[test]
    fn a_conversation_goes_on_from_any_of_its_answers() {
        let b = bench();
        b.say("1", None);
        b.say("2", Some("1"));
        b.say("3", Some("2"));
        b.say("4", Some("1"));
        assert_eq!(b.words("3").unwrap(), "q1 a1 q2 a2 q3 a3");
        assert_eq!(b.words("4").unwrap(), "q1 a1 q4 a4", "the other way is still there");

        // An answer that has ended stays as it is.
        assert!(!b.answers.end(&Kept { status: AnswerStatus::Failed, ..fresh("1", 0) }, None).unwrap());
        assert_eq!(b.answers.get(&b.key, "1").unwrap().unwrap().status, AnswerStatus::Completed);

        // Nobody else sees it, and it does not look different from one that never was.
        assert_eq!(b.answers.get(&b.other, "3").unwrap(), None);
        assert_eq!(b.answers.past(&b.other, "3").unwrap(), Err(Gap::Missing));
        assert!(!b.answers.forget(&b.other, "1").unwrap());
        let mut moved = b.key.clone();
        moved.scopes.project_id = Some("p".into());
        assert_eq!(b.answers.past(&moved, "3").unwrap(), Err(Gap::Missing), "it was said in another project");

        // Without its beginning, a conversation cannot go on.
        assert!(b.answers.forget(&b.key, "2").unwrap() && !b.answers.forget(&b.key, "2").unwrap());
        assert_eq!((b.words("3"), b.words("4").is_ok()), (Err(Gap::Missing), true));
    }

    #[test]
    fn nobody_goes_on_from_an_answer_that_has_no_words() {
        let b = bench();
        b.answers.begin(&b.key, &fresh("1", 0), None).unwrap();
        assert_eq!(b.words("1"), Err(Gap::Open));
        b.answers.begin(&b.key, &Kept { background: true, ..fresh("2", 0) }, None).unwrap();
        assert_eq!(b.answers.recover().unwrap(), 1, "what goes on in the background is not lost");
        let lost = b.answers.get(&b.key, "1").unwrap().unwrap();
        assert!(lost.end.error.unwrap().message.contains("closed") && lost.ended_at.is_some());
        assert_eq!((b.words("1"), b.words("2")), (Err(Gap::Empty), Err(Gap::Open)));
        let open: Vec<String> = b.answers.open().unwrap().into_iter().map(|k| k.id).collect();
        assert_eq!(open, ["2"]);
    }

    #[test]
    fn what_was_used_last_stays_the_longest() {
        let b = bench();
        b.say("1", None);
        b.say("2", None);
        b.clock.advance(50 * DAY);
        // Somebody goes on from the first one, so its beginning is needed again.
        b.say("3", Some("1"));
        b.clock.advance(50 * DAY);
        assert_eq!(b.answers.prune(0).unwrap(), 0);
        assert_eq!(b.answers.prune(90).unwrap(), 1);
        assert_eq!((b.ids(), b.words("3").is_ok()), (vec!["1".to_string(), "3".into()], true));

        // When there is no room, the end of the oldest chain goes before its beginning.
        b.say("4", None);
        let size = |id: &str| -> i64 {
            b.db.read(|c| Ok(c.query_row("SELECT size FROM answers WHERE id = ?1", [id], |r| r.get(0))?)).unwrap()
        };
        let (most, now) = (size("1") + size("4"), b.clock.now() + 1);
        b.db.write(|tx| make_room(tx, &b.key.id, most, now)).unwrap();
        assert_eq!(b.ids(), ["1", "4"]);
        let [(answers, bytes)] = b.answers.sizes().unwrap().into_values().collect::<Vec<_>>()[..] else { panic!() };
        assert_eq!((answers, bytes), (2, most));
        assert_eq!((b.answers.clear(&b.other.id).unwrap(), b.answers.clear(&b.key.id).unwrap()), (0, 2));
    }

    #[test]
    fn a_conversation_with_a_name_moves_on_only_from_where_it_is() {
        let b = bench();
        let add = |id: &str, before: Option<&str>, revision: i64| {
            let k = Kept { previous_id: before.map(str::to_string), ..answered(fresh(id, 0), 0) };
            b.answers.add(&b.key, "shop", revision, &k, None).unwrap()
        };
        assert_eq!(b.answers.thread(&b.key, "shop").unwrap(), None);
        assert!(!add("0", None, 3) && add("1", None, 0) && add("2", Some("1"), 1));
        assert!(!add("3", Some("1"), 1), "somebody else was faster");
        let now = Thread { head: "2".into(), revision: 2 };
        assert_eq!(b.answers.thread(&b.key, "shop").unwrap(), Some(now));
        assert_eq!((b.answers.thread(&b.other, "shop").unwrap(), b.ids().len()), (None, 2));
        // Without its last answer there is no conversation.
        b.answers.forget(&b.key, "2").unwrap();
        assert_eq!(b.answers.thread(&b.key, "shop").unwrap(), None);
    }

    #[test]
    fn a_request_that_comes_again_finds_what_it_has_led_to() {
        let b = bench();
        let mark = |name: &str| Mark { key_id: b.key.id.clone(), name: name.into(), asked: format!("hash of {name}") };
        let there = |name: &str| {
            let found = b.answers.begun(&b.key.id, name).unwrap()?;
            assert_eq!(found.asked, format!("hash of {name}"));
            Some((found.run_id, found.answer_id))
        };
        let answer = |id: &str| Some((None, Some(id.to_string())));

        // An answer counts from its end on, and only if it has words.
        let (one, two) = (fresh("1", 0), fresh("2", 0));
        b.answers.begin(&b.key, &one, None).unwrap();
        assert_eq!(there("a"), None);
        assert!(b.answers.end(&answered(one, 0), Some(&mark("a"))).unwrap());
        assert_eq!(there("a"), answer("1"));
        b.answers.begin(&b.key, &two, None).unwrap();
        assert!(b.answers.end(&Kept { status: AnswerStatus::Failed, ..two }, Some(&mark("b"))).unwrap());
        assert_eq!(there("b"), None, "it may be asked again");

        // What waits in the background counts from its beginning on, and a step of a conversation when it is one.
        b.answers.begin(&b.key, &Kept { background: true, ..fresh("3", 0) }, Some(&mark("c"))).unwrap();
        assert!(b.answers.add(&b.key, "shop", 0, &answered(fresh("4", 0), 0), Some(&mark("d"))).unwrap());
        assert!(!b.answers.add(&b.key, "shop", 0, &answered(fresh("5", 0), 0), Some(&mark("e"))).unwrap());
        assert_eq!((there("c"), there("d"), there("e")), (answer("3"), answer("4"), None));

        // Without its answer nothing is left of it. Work that was begun stays begun, also when it was deleted.
        assert!(b.answers.forget(&b.key, "4").unwrap());
        b.answers.note_run(&mark("f"), "run_of_long_ago").unwrap();
        assert_eq!((there("d"), there("f")), (None, Some((Some("run_of_long_ago".into()), None))));

        // Nobody else has it, and after a day nobody at all.
        assert_eq!(b.answers.begun(&b.other.id, "a").unwrap(), None);
        b.clock.advance(REPEATS);
        assert_eq!((there("a"), there("f")), (None, None));
        let rows =
            || b.db.read(|c| Ok(c.query_row("SELECT count(*) FROM repeats", [], |r| r.get::<_, i64>(0))?)).unwrap();
        b.answers.note_run(&mark("g"), "run").unwrap();
        b.answers.prune(0).unwrap();
        assert_eq!(rows(), 1);
        Keys::new(b.db.clone(), b.clock.clone()).revoke(&b.key.id).unwrap();
        assert_eq!(rows(), 0);
    }

    #[test]
    fn a_key_that_is_taken_back_leaves_nothing_behind() {
        let b = bench();
        b.say("1", None);
        b.answers.begin(&b.key, &Kept { background: true, ..fresh("2", 0) }, None).unwrap();
        Keys::new(b.db.clone(), b.clock.clone()).revoke(&b.key.id).unwrap();
        assert!(b.ids().is_empty());
    }

    #[test]
    fn no_key_of_the_app_is_written_down() {
        let b = bench();
        let secret = |what: &str| format!("{what}: gsk_the-key-of-the-user, sk-of-somebody-else-0123456789");
        let call =
            ToolCall { id: "c".into(), name: "write".into(), arguments: json!({ "text": secret("d") }).to_string() };
        let k = Kept {
            asked: vec![Message::user(secret("a"))],
            about: json!({ "instructions": secret("b") }),
            answer: Some(Message { tool_calls: vec![call], ..Message::assistant(secret("c")) }),
            end: End::failed("x", secret("e")),
            status: AnswerStatus::Completed,
            ..Kept::new("1".into(), 0)
        };
        b.answers.begin(&b.key, &k, None).unwrap();
        let all: String =
            b.db.read(|c| {
                Ok(c.query_row("SELECT asked_json || about_json || answer_json || end_json FROM answers", [], |r| {
                    r.get(0)
                })?)
            })
            .unwrap();
        assert!(!all.contains("gsk_the-key"), "{all}");
        // What only looks like a key belongs to the conversation of the program.
        assert_eq!(all.matches("sk-of-somebody-else-0123456789").count(), 5, "{all}");
        assert_eq!(b.answers.past(&b.key, "1").unwrap().unwrap().len(), 1);
    }
}
