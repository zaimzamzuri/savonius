//! Conversations and their messages. A message is stored exactly as every provider can get it again.

use crate::skills::CALLED;
use domain::chat::{Message, Part, Role, Usage};
use domain::clock::SharedClock;
use domain::ids::new_id;
use domain::task::Mode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use store::{Db, Error, Result, Row, Transaction, params};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conversation {
    pub id: String,
    pub project_id: Option<String>,
    pub title: String,
    pub mode: Mode,
    /// None: the router chooses.
    pub route_id: Option<String>,
    pub pinned: bool,
    pub archived: bool,
    pub created_at: i64,
    pub updated_at: i64,
    /// It has used private notes, so only models on the user's own computers read it.
    pub at_home: bool,
    #[serde(skip)]
    pub learned_upto: i64,
    /// Why notes from here wait for a yes: something that others wrote was read.
    #[serde(skip)]
    pub outside: Option<String>,
    #[serde(skip)]
    pub summary: String,
    #[serde(skip)]
    pub summary_upto: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stored {
    pub n: i64,
    pub id: String,
    pub conversation_id: String,
    pub run_id: Option<String>,
    #[serde(flatten)]
    pub message: Message,
    pub route_id: Option<String>,
    pub route_label: Option<String>,
    pub usage: Option<Usage>,
    /// "complete", "partial" or "failed".
    pub status: String,
    pub simulated: bool,
    pub created_at: i64,
}

/// Where a message came from.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    pub run_id: Option<String>,
    pub route_id: Option<String>,
    pub route_label: Option<String>,
    pub usage: Option<Usage>,
    pub partial: bool,
    pub simulated: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConversationInput {
    pub title: Option<String>,
    pub mode: Option<Mode>,
    /// "" is "let the router choose".
    pub route_id: Option<String>,
    /// "" takes it out of its project.
    pub project_id: Option<String>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
    pub at_home: Option<bool>,
}

pub struct Chats {
    db: Arc<Db>,
    clock: SharedClock,
}

pub const UNTITLED: &str = "New conversation";
/// Files in a message are kept as artifacts and named like this.
pub const KEPT: &str = "artifact:";

fn conversation(r: &store::rusqlite::Row) -> store::rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: r.get("id")?,
        project_id: r.get("project_id")?,
        title: r.get("title")?,
        mode: r.get::<_, String>("mode")?.parse().unwrap_or_default(),
        route_id: r.get("route_id")?,
        pinned: r.get("pinned")?,
        archived: r.get("archived")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        at_home: r.get("at_home")?,
        learned_upto: r.get("learned_upto")?,
        outside: r.get("outside")?,
        summary: r.get("summary")?,
        summary_upto: r.get("summary_upto")?,
    })
}

fn stored(r: &store::rusqlite::Row) -> store::rusqlite::Result<Stored> {
    Ok(Stored {
        n: r.get("n")?,
        id: r.get("id")?,
        conversation_id: r.get("conversation_id")?,
        run_id: r.get("run_id")?,
        message: r.json("content_json")?,
        route_id: r.get("route_id")?,
        route_label: r.get("route_label")?,
        usage: r.get::<_, Option<String>>("usage_json")?.and_then(|u| serde_json::from_str(&u).ok()),
        status: r.get("status")?,
        simulated: r.get("simulated")?,
        created_at: r.get("created_at")?,
    })
}

/// The first words of a question make a good title and cost nothing.
pub fn title_of(text: &str) -> String {
    let line = text.lines().map(|l| l.trim().trim_start_matches(['#', '>', '-', '*', ' '])).find(|l| !l.is_empty());
    let Some(line) = line else { return UNTITLED.into() };
    // The dot in "version 1.4" ends nothing.
    let ends = |(at, c): &(usize, char)| {
        matches!(c, '.' | '?' | '!') && line[at + 1..].chars().next().is_none_or(char::is_whitespace)
    };
    let first = line.char_indices().find(ends).map_or(line, |(at, _)| &line[..=at]);
    let line = if first.chars().count() >= 12 { first } else { line };
    let line = line.trim_end_matches(['.', ':', ',']).trim();
    if line.chars().count() <= 60 {
        return line.to_string();
    }
    let cut: String = line.chars().take(58).collect();
    let whole = cut.rsplit_once(' ').map_or(cut.as_str(), |(w, _)| w);
    // Languages without spaces have no whole words to keep.
    format!("{}…", if whole.chars().count() > 30 { whole } else { &cut })
}

pub(crate) fn put(
    tx: &Transaction,
    conversation_id: &str,
    message: &Message,
    origin: &Origin,
    at: i64,
) -> Result<String> {
    let id = new_id("msg");
    let text = if message.role == Role::Tool { String::new() } else { message.text() };
    tx.prepare_cached(
        "INSERT INTO messages(id, conversation_id, run_id, role, text, content_json, route_id, route_label, usage_json, status, simulated, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?
    .execute(params![
        id,
        conversation_id,
        origin.run_id,
        serde_json::to_value(message.role)?.as_str(),
        text,
        serde_json::to_string(message)?,
        origin.route_id,
        origin.route_label,
        origin.usage.map(|u| serde_json::to_string(&u)).transpose()?,
        if origin.partial { "partial" } else { "complete" },
        origin.simulated,
        at
    ])?;
    Ok(id)
}

impl Chats {
    pub fn new(db: Arc<Db>, clock: SharedClock) -> Self {
        Self { db, clock }
    }

    pub fn create(&self, input: &ConversationInput) -> Result<Conversation> {
        let id = new_id("conv");
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO conversations(id, project_id, title, mode, route_id, at_home, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![
                    id,
                    input.project_id.as_deref().filter(|p| !p.is_empty()),
                    input.title.as_deref().unwrap_or(UNTITLED),
                    input.mode.unwrap_or_default().as_str(),
                    input.route_id.as_deref().filter(|r| !r.is_empty()),
                    input.at_home.unwrap_or_default(),
                    now
                ],
            )?;
            Ok(())
        })?;
        self.get(&id)
    }

    pub fn get(&self, id: &str) -> Result<Conversation> {
        let found = self.db.read(|c| {
            store::optional(
                c.prepare_cached("SELECT * FROM conversations WHERE id = ?1")?.query_row([id], conversation),
            )
        })?;
        found.ok_or_else(|| Error::other("This conversation is no longer there."))
    }

    pub fn change(&self, id: &str, input: &ConversationInput) -> Result<Conversation> {
        let mut c = self.get(id)?;
        let given = |new: &Option<String>, old: Option<String>| match new {
            Some(text) => Some(text.clone()).filter(|t| !t.is_empty()),
            None => old,
        };
        if let Some(title) = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            c.title = title.chars().take(200).collect();
        }
        c.mode = input.mode.unwrap_or(c.mode);
        c.route_id = given(&input.route_id, c.route_id);
        c.project_id = given(&input.project_id, c.project_id);
        c.pinned = input.pinned.unwrap_or(c.pinned);
        c.archived = input.archived.unwrap_or(c.archived);
        c.at_home = input.at_home.unwrap_or(c.at_home);
        // Tidying up does not move a conversation to the top of the list.
        self.db.write(|tx| {
            tx.execute(
                "UPDATE conversations SET title = ?2, mode = ?3, route_id = ?4, project_id = ?5, pinned = ?6, archived = ?7, at_home = ?8 WHERE id = ?1",
                params![id, c.title, c.mode.as_str(), c.route_id, c.project_id, c.pinned, c.archived, c.at_home],
            )?;
            Ok(())
        })?;
        Ok(c)
    }

    /// `project`: None is all of them, Some("") those without a project.
    pub fn list(
        &self,
        project: Option<&str>,
        archived: bool,
        before: Option<i64>,
        limit: usize,
    ) -> Result<Vec<Conversation>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT * FROM conversations WHERE archived = ?1 AND (?2 IS NULL OR coalesce(project_id, '') = ?2) AND (?3 IS NULL OR updated_at < ?3)
                 ORDER BY pinned DESC, updated_at DESC LIMIT ?4",
            )?;
            let rows = s.query_map(params![archived, project, before, limit as i64], conversation)?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn add(&self, conversation_id: &str, message: &Message, origin: &Origin) -> Result<Stored> {
        let now = self.clock.now();
        let id = self.db.write(|tx| {
            let id = put(tx, conversation_id, message, origin, now)?;
            tx.prepare_cached("UPDATE conversations SET updated_at = ?2 WHERE id = ?1")?
                .execute(params![conversation_id, now])?;
            if message.role == Role::User {
                tx.execute(
                    "UPDATE conversations SET title = ?2 WHERE id = ?1 AND title = ?3",
                    params![conversation_id, title_of(&message.text()), UNTITLED],
                )?;
            }
            Ok(id)
        })?;
        self.db.read(|c| Ok(c.query_row("SELECT * FROM messages WHERE id = ?1", [&id], stored)?))
    }

    /// The newest `limit` messages before `before`, oldest first.
    pub fn messages(&self, conversation_id: &str, before: Option<i64>, limit: usize) -> Result<Vec<Stored>> {
        let mut out: Vec<Stored> = self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT * FROM messages WHERE conversation_id = ?1 AND (?2 IS NULL OR n < ?2) ORDER BY n DESC LIMIT ?3",
            )?;
            let rows = s.query_map(params![conversation_id, before, limit as i64], stored)?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        out.reverse();
        Ok(out)
    }

    /// Whether anything of this run is still in the conversation.
    pub fn has_run(&self, conversation_id: &str, run_id: &str) -> Result<bool> {
        self.db.read(|c| {
            let sql = "SELECT EXISTS (SELECT 1 FROM messages WHERE conversation_id = ?1 AND run_id = ?2)";
            Ok(c.prepare_cached(sql)?.query_row([conversation_id, run_id], |r| r.get(0))?)
        })
    }

    /// Takes away this message and everything after it, to ask again or in other words.
    pub fn cut_from(&self, conversation_id: &str, n: i64) -> Result<usize> {
        self.db.write(|tx| {
            // A text for a website goes with its question, and with the answer that was brought.
            tx.execute(
                "DELETE FROM errands WHERE conversation_id = ?1 AND (head >= ?2
                   OR message_id IN (SELECT id FROM messages WHERE conversation_id = ?1 AND n >= ?2))",
                params![conversation_id, n],
            )?;
            tx.execute(
                "UPDATE conversations SET summary = '', summary_upto = 0 WHERE id = ?1 AND summary_upto >= ?2",
                params![conversation_id, n],
            )?;
            // The numbers are given out again.
            tx.execute(
                "UPDATE conversations SET learned_upto = min(learned_upto, ?2 - 1) WHERE id = ?1",
                params![conversation_id, n],
            )?;
            Ok(tx.execute("DELETE FROM messages WHERE conversation_id = ?1 AND n >= ?2", params![conversation_id, n])?)
        })
    }

    /// A second conversation with the same beginning, to try another way.
    pub fn branch(&self, conversation_id: &str, upto: i64) -> Result<Conversation> {
        let old = self.get(conversation_id)?;
        let new = self.create(&ConversationInput {
            title: Some(format!("{} (2)", old.title)),
            mode: Some(old.mode),
            route_id: old.route_id,
            project_id: old.project_id,
            ..Default::default()
        })?;
        let messages = self.messages(conversation_id, Some(upto + 1), usize::MAX >> 1)?;
        self.db.write(|tx| {
            for m in messages {
                let origin = Origin {
                    run_id: m.run_id,
                    route_id: m.route_id,
                    route_label: m.route_label,
                    usage: m.usage,
                    partial: m.status != "complete",
                    simulated: m.simulated,
                };
                put(tx, &new.id, &m.message, &origin, m.created_at)?;
            }
            // What is private stays private, and what was said before is learned from the first one.
            tx.execute(
                "UPDATE conversations SET at_home = ?2, outside = ?3,
                   learned_upto = coalesce((SELECT max(n) FROM messages WHERE conversation_id = ?1), 0) WHERE id = ?1",
                params![new.id, old.at_home, old.outside],
            )?;
            Ok(())
        })?;
        self.get(&new.id)
    }

    /// Everything up to this message was looked at for something worth keeping.
    pub fn set_learned(&self, id: &str, upto: i64) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "UPDATE conversations SET learned_upto = min(?2, coalesce((SELECT max(n) FROM messages WHERE conversation_id = ?1), 0)) WHERE id = ?1",
                params![id, upto],
            )?;
            Ok(())
        })
    }

    pub fn set_summary(&self, id: &str, summary: &str, upto: i64) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "UPDATE conversations SET summary = ?2, summary_upto = ?3 WHERE id = ?1",
                params![id, summary, upto],
            )?;
            Ok(())
        })
    }

    /// Finds words in titles and messages. The best place of each conversation comes back with it.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Value>> {
        let words = match_words(query, true);
        if words.is_empty() {
            return Ok(vec![]);
        }
        self.db.read(|c| {
            // The best places first. The words around them are cut out only for what is shown, because that takes longest.
            let mut s = c.prepare_cached(
                "WITH hits AS MATERIALIZED (SELECT rowid AS n, rank FROM messages_fts WHERE messages_fts MATCH ?1 ORDER BY rank LIMIT 400),
                   found AS MATERIALIZED (SELECT m.conversation_id AS id, h.n AS n, min(h.rank) FROM hits h JOIN messages m ON m.n = h.n GROUP BY 1)
                 SELECT v.id, v.title, v.project_id, v.updated_at, f.n FROM found f JOIN conversations v ON v.id = f.id
                 UNION ALL SELECT id, title, project_id, updated_at, NULL FROM conversations
                   WHERE title LIKE '%' || ?2 || '%' ESCAPE '\\' AND id NOT IN (SELECT id FROM found)
                 ORDER BY 4 DESC LIMIT ?3",
            )?;
            let mut around = c.prepare_cached(
                "SELECT snippet(messages_fts, 0, '«', '»', '…', 14) FROM messages_fts WHERE messages_fts MATCH ?1 AND rowid = ?2",
            )?;
            let like = query.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            let mut rows = s.query(params![words, like, limit as i64])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                let n: Option<i64> = r.get(4)?;
                let piece = n.map(|n| around.query_row(params![words, n], |r| r.get::<_, String>(0))).transpose()?;
                out.push(json!({ "id": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "project_id": r.get::<_, Option<String>>(2)?,
                    "updated_at": r.get::<_, i64>(3)?, "n": n, "piece": piece.unwrap_or_default() }));
            }
            Ok(out)
        })
    }

    /// The whole conversation as a text file for people.
    pub fn as_markdown(&self, id: &str) -> Result<String> {
        let c = self.get(id)?;
        let mut out = format!("# {}\n", c.title);
        for m in self.messages(id, None, usize::MAX >> 1)? {
            let text = m.message.text();
            let who = match m.message.role {
                Role::User => "You".to_string(),
                Role::Assistant => m.route_label.unwrap_or_else(|| "Assistant".into()),
                _ => continue,
            };
            let files: Vec<&str> = m
                .message
                .parts
                .iter()
                .filter_map(|p| match p {
                    Part::File { name, mime, .. } if mime != CALLED => Some(name.as_str()),
                    _ => None,
                })
                .collect();
            if text.is_empty() && files.is_empty() {
                continue;
            }
            out.push_str(&format!("\n## {who}\n\n{text}\n"));
            files.iter().for_each(|f| out.push_str(&format!("\n*Attached: {f}*\n")));
        }
        Ok(out)
    }
}

/// Words of a person as a search in SQLite's own language, with every sign that has a meaning there taken out.
/// `all`: every word has to be there, and the last one may be unfinished.
pub fn match_words(text: &str, all: bool) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()) {
        let word = format!("\"{word}\"");
        if !words.contains(&word) && words.len() < 32 {
            words.push(word);
        }
    }
    if words.is_empty() {
        return String::new();
    }
    if all { format!("{}*", words.join(" ")) } else { words.join(" OR ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::ManualClock;

    fn chats() -> (Chats, Arc<ManualClock>) {
        let clock = ManualClock::at(1_000);
        (Chats::new(Arc::new(Db::memory().unwrap()), clock.clone()), clock)
    }

    #[test]
    fn titles_come_from_the_first_words() {
        for (text, title) in [
            ("Hi", "Hi"),
            ("How do I bake bread? I have no oven.", "How do I bake bread?"),
            ("# Fix the login.\nIt fails", "Fix the login"),
            ("What is new in 1.4? I need it today.", "What is new in 1.4?"),
            ("Read config.toml and tell me what it does", "Read config.toml and tell me what it does"),
            ("\n\n", UNTITLED),
            (
                "Write a program that reads every single file in a folder and prints the longest line",
                "Write a program that reads every single file in a folder…",
            ),
        ] {
            assert_eq!(title_of(text), title);
        }
        assert_eq!(title_of(&"字".repeat(100)).chars().count(), 59);
    }

    #[test]
    fn a_conversation_from_start_to_end() {
        let (chats, clock) = chats();
        let c = chats.create(&ConversationInput { mode: Some(Mode::Coding), ..Default::default() }).unwrap();
        let first = chats.add(&c.id, &Message::user("Where is the blue whale?"), &Origin::default()).unwrap();
        clock.advance(10);
        let origin = Origin { route_label: Some("Model at Provider".into()), partial: true, ..Default::default() };
        let answer = chats.add(&c.id, &Message::assistant("In the *Pacific*."), &origin).unwrap();
        assert_eq!((answer.status.as_str(), first.n < answer.n), ("partial", true));
        let now = chats.get(&c.id).unwrap();
        assert_eq!((now.title.as_str(), now.updated_at, now.mode), ("Where is the blue whale?", 1_010, Mode::Coding));
        clock.advance(500);
        let two = chats.branch(&c.id, first.n).unwrap();
        let copied = chats.messages(&two.id, None, 50).unwrap();
        assert_eq!((copied.len(), two.title.ends_with("(2)"), two.updated_at), (1, true, 1_510));
        assert_eq!(copied[0].created_at, first.created_at, "it was not said a second time");
        assert!(chats.as_markdown(&c.id).unwrap().contains("## Model at Provider\n\nIn the *Pacific*."));
        assert_eq!(chats.cut_from(&c.id, answer.n).unwrap(), 1);
        assert_eq!(chats.messages(&c.id, None, 50).unwrap(), [first]);
    }

    #[test]
    fn search_finds_words_and_titles() {
        let (chats, _) = chats();
        for (title, text) in
            [("Whales", "The blue whale sings"), ("Trains", "A \"fast\" train AND a slow one"), ("50% off", "nothing")]
        {
            let c = chats.create(&ConversationInput { title: Some(title.into()), ..Default::default() }).unwrap();
            chats.add(&c.id, &Message::user(text), &Origin::default()).unwrap();
        }
        let titles = |q: &str| -> Vec<String> {
            chats.search(q, 10).unwrap().iter().map(|v| v["title"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(titles("blue wha"), ["Whales"]);
        assert_eq!(titles("\"fast\" AND train NOT"), Vec::<String>::new());
        assert_eq!(titles("fast AND train"), ["Trains"]);
        assert_eq!(titles("50%"), ["50% off"]);
        assert_eq!(titles("trains"), ["Trains"]);
        assert!(titles("***").is_empty());
        let whales = chats.search("whales", 10).unwrap();
        assert_eq!((whales.len(), whales[0]["piece"].as_str(), whales[0]["n"].is_null()), (1, Some(""), true));
        let c = whales[0]["id"].as_str().unwrap();
        chats
            .add(c, &Message::assistant(format!("{} whale {}", "so ".repeat(90), "on ".repeat(90))), &Origin::default())
            .unwrap();
        let best = chats.search("whale", 10).unwrap();
        assert_eq!(
            (best.len(), best[0]["n"].as_i64()),
            (1, Some(1)),
            "once for each conversation, with its best place"
        );
        assert!(chats.search("whale", 10).unwrap()[0]["piece"].as_str().unwrap().contains("«whale»"));
    }

    #[test]
    fn changes_touch_only_what_was_given() {
        let (chats, _) = chats();
        let c = chats.create(&ConversationInput { route_id: Some("a:b".into()), ..Default::default() }).unwrap();
        let input: ConversationInput = serde_json::from_str(r#"{"pinned":true}"#).unwrap();
        assert_eq!(chats.change(&c.id, &input).unwrap().route_id.as_deref(), Some("a:b"));
        let input: ConversationInput = serde_json::from_str(r#"{"route_id":"","title":"  "}"#).unwrap();
        let now = chats.change(&c.id, &input).unwrap();
        assert_eq!((now.route_id, now.pinned, now.title.as_str()), (None, true, UNTITLED));
        assert_eq!(chats.list(Some(""), false, None, 10).unwrap().len(), 1);
        assert!(chats.list(Some("x"), false, None, 10).unwrap().is_empty());
        assert!(chats.list(None, true, None, 10).unwrap().is_empty());
    }
}
