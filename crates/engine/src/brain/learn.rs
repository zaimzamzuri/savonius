//! Learning. Once a conversation has come to rest, a small model reads what is new in it and writes down what will still help
//! later. That is one request for everything since the last time, and often nothing comes out of it, which is fine.

use super::{KINDS, LEARNED, Note, State, Want, a_kind};
use crate::card::Card;
use crate::chats::{Conversation, Stored};
use crate::context::turns;
use crate::desk::Desk;
use crate::gateway::Order;
use crate::quota::Level;
use crate::registry::Which;
use crate::router::{Job, SPARE};
use crate::skills::CALLED;
use crate::websites::no_website;
use domain::chat::{ChatRequest, Message, Part, ResponseFormat, Role};
use domain::clock::{MINUTE, format_time};
use domain::error::ErrorKind;
use domain::route::Sensitivity;
use domain::task::Mode;
use domain::tokens::estimate_text;
use serde_json::{Value, json};
use std::collections::HashSet;
use store::{Result, params};
use tools::middle_cut;

/// So long nothing happens in a conversation until it counts as done for now.
const REST: i64 = 3 * MINUTE;
/// The next try after one that came to nothing, and how many there are.
const AGAIN: i64 = 30 * MINUTE;
const TRIES: u32 = 3;
/// The most notes from one look.
const MOST: usize = 5;
/// Tokens of the conversation in one look. What is left waits for the next one.
const READS: u32 = 8_000;
/// With fewer letters the user has not said anything yet that is worth a request.
const LEAST: usize = 40;
/// A note that is longer than this is a story, and no note.
const STORY: usize = 600;

/// What comes of one conversation.
enum End {
    /// So many notes. Everything up to this message is done.
    Done(usize, i64),
    /// Not enough was said yet.
    TooLittle,
    /// Nobody can do it just now, or it would take a model that is not in memory.
    NotNow,
    Failed(String),
}

fn form() -> Value {
    let one = json!({
        "type": "object",
        "properties": {
            "kind": { "type": "string", "enum": KINDS },
            "text": { "type": "string", "description": "One or two sentences that make sense on their own." },
            "about": { "type": "string", "enum": ["project", "user"], "description": "\"user\" only for what holds everywhere, such as what the user likes." },
            "replaces": { "type": "integer", "description": "The number of the known note that this one corrects, or 0." }
        },
        "required": ["kind", "text", "about", "replaces"],
        "additionalProperties": false
    });
    json!({
        "type": "object",
        "properties": { "notes": { "type": "array", "items": one } },
        "required": ["notes"],
        "additionalProperties": false
    })
}

impl Desk {
    /// Looks at one conversation that has come to rest, if there is one. Returns how many notes came of it.
    pub async fn learn(&self) -> Result<usize> {
        if self.settings.get().brain.learn == "off" {
            return Ok(0);
        }
        // One at a time, so that learning never takes the allowances away from somebody who waits for an answer.
        let Ok(_alone) = self.brain.learning.try_lock() else { return Ok(0) };
        for (id, updated_at) in self.rested()? {
            let now = self.clock.now();
            let (tries, not_before) = self.brain.tries(&id, updated_at);
            if not_before > now {
                continue;
            }
            match self.learn_from(&id).await? {
                End::Done(n, upto) => {
                    self.chats.set_learned(&id, upto)?;
                    self.brain.forget_tries(&id);
                    if n > 0 {
                        self.hub.changed("notes");
                        self.hub.changed("conversations");
                    }
                    return Ok(n);
                }
                // It is looked at again when something new was said.
                End::TooLittle => self.brain.try_later(&id, updated_at, tries, i64::MAX),
                End::NotNow => self.brain.try_later(&id, updated_at, tries, now + AGAIN),
                End::Failed(why) if tries + 1 < TRIES => {
                    tracing::info!("nothing could be learned from a conversation this time: {why}");
                    self.brain.try_later(&id, updated_at, tries + 1, now + AGAIN);
                    return Ok(0);
                }
                End::Failed(why) => {
                    tracing::info!("nothing is learned from a conversation: {why}");
                    let last = self.chats.messages(&id, None, 1)?.last().map_or(0, |m| m.n);
                    self.chats.set_learned(&id, last)?;
                    self.brain.forget_tries(&id);
                    return Ok(0);
                }
            }
        }
        Ok(0)
    }

    /// Conversations with something new in them where nothing has happened for a while and nothing is still open.
    fn rested(&self) -> Result<Vec<(String, i64)>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT id, updated_at FROM conversations c WHERE updated_at <= ?1
                   AND learned_upto < (SELECT max(n) FROM messages WHERE conversation_id = c.id)
                   AND NOT EXISTS (SELECT 1 FROM runs WHERE conversation_id = c.id
                     AND status NOT IN ('COMPLETED', 'PARTIALLY_COMPLETED', 'FAILED', 'CANCELLED', 'INTERRUPTED'))
                 ORDER BY updated_at",
            )?;
            let rows = s.query_map([self.clock.now() - REST], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    async fn learn_from(&self, id: &str) -> Result<End> {
        let c = self.chats.get(id)?;
        let all = self.chats.messages(id, None, usize::MAX >> 1)?;
        let last = all.last().map_or(0, |m| m.n);
        let new: Vec<Stored> = all.into_iter().filter(|m| m.n > c.learned_upto).collect();
        let settings = self.settings.get();
        let project = c.project_id.as_ref().map(|p| self.projects.get(p)).transpose()?;
        if project.as_ref().is_some_and(|p| p.settings.no_learning) || self.asked_by_a_program(id)? {
            return Ok(End::Done(0, last));
        }
        // What practice says is made up.
        let real = |t: &Vec<Stored>| t.iter().any(|m| m.message.role == Role::Assistant && !m.simulated);
        let work = |t: &Vec<Stored>| t.iter().any(|m| !m.message.tool_calls.is_empty());
        let turns: Vec<Vec<Stored>> = turns(new).into_iter().filter(real).collect();
        let jobs = c.project_id.is_some() || matches!(c.mode, Mode::DeepWork | Mode::Coding) || turns.iter().any(work);
        let by_itself = self.started_by_itself(id)?;
        let by_user = |t: &Vec<Stored>| !t.iter().any(|m| m.run_id.as_ref().is_some_and(|r| by_itself.contains(r)));
        if !turns.iter().any(by_user) || (settings.brain.learn == "jobs" && !jobs) {
            return Ok(End::Done(0, last));
        }
        let said: usize = turns
            .iter()
            .flatten()
            .filter(|m| m.message.role == Role::User)
            .map(|m| m.message.text().chars().count())
            .sum();
        if said < LEAST && !turns.iter().any(work) {
            return Ok(End::TooLittle);
        }
        if let Some(route) = no_website(&c.route_id)
            && !self.can_spare(route)?
        {
            return Ok(End::NotNow);
        }

        let (mut text, mut upto, mut run_id) = (String::new(), last, None);
        for (i, turn) in turns.iter().enumerate() {
            let words = self.in_words(turn, "User", 3_000)?;
            if !text.is_empty() && estimate_text(&text) + estimate_text(&words) > READS {
                upto = turns[i - 1].last().map_or(last, |m| m.n);
                break;
            }
            text.push_str(&words);
            run_id = turn.iter().rev().find_map(|m| m.run_id.clone()).or(run_id);
        }
        let place = project.as_ref().map(|p| p.id.as_str());
        let want = Want {
            project_id: place,
            text: &text,
            tokens: 1_200,
            at_home: c.at_home,
            fill: true,
            ..Default::default()
        };
        let known = self.brain.fitting(&want, &[])?;
        let answer = match self.ask_for_notes(&c, &text, &known).await? {
            Ok(notes) => notes,
            Err(end) => return Ok(end),
        };
        let careful = project.as_ref().is_some_and(|p| p.sensitivity != Sensitivity::Normal);
        let mut n = 0;
        for one in answer.iter().take(MOST) {
            let words = one["text"].as_str().unwrap_or("").trim();
            // Something that looks like a key is not cut out of a note. The whole note goes.
            if words.is_empty() || words.chars().count() > STORY || self.redactor.clean(words) != words {
                continue;
            }
            let everywhere = project.is_none() || (one["about"] == "user" && !careful);
            let why = self.why_it_waits(&c, everywhere);
            let old = one["replaces"].as_u64().and_then(|n| known.get((n as usize).checked_sub(1)?));
            let new = Note {
                project_id: place.filter(|_| !everywhere).map(str::to_string),
                kind: a_kind(one["kind"].as_str()).unwrap_or("fact").into(),
                text: words.into(),
                source: LEARNED.into(),
                private: c.at_home,
                state: if why.is_some() { State::Waiting } else { State::On },
                why,
                conversation_id: Some(c.id.clone()),
                run_id: run_id.clone(),
                ..Default::default()
            };
            n += usize::from(self.brain.learned(new, old)?);
        }
        Ok(End::Done(n, upto))
    }

    /// Learning alone is no reason to load a model, and the second half of a day's allowance belongs to the user's questions.
    fn can_spare(&self, route_id: &str) -> Result<bool> {
        let found = self.registry.routes(Which::One(route_id))?;
        // Why one that is gone cannot be asked is said by the router.
        let Some(view) = found.first() else { return Ok(true) };
        Ok(!view.asleep && Level::least_left(&self.quotas.levels(&view.route)?) > SPARE)
    }

    /// Asks a model for them. The words go exactly where those of the conversation itself may go.
    async fn ask_for_notes(
        &self,
        c: &Conversation,
        text: &str,
        known: &[Note],
    ) -> Result<std::result::Result<Vec<Value>, End>> {
        let texts = &self.words().texts;
        let list = known.iter().enumerate().map(|(i, n)| format!("{}. ({}) {}", i + 1, n.kind, n.text));
        let list = list.collect::<Vec<_>>().join("\n");
        let day = format_time(self.clock.now()).chars().take(10).collect::<String>();
        let values = [
            ("most", MOST.to_string()),
            ("date", day),
            ("known", if list.is_empty() { "(none)".into() } else { list }),
        ];
        let values: Vec<(&str, &str)> = values.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let schema = form();
        let mut request = ChatRequest {
            messages: vec![Message::system(texts.fill("learn", &values)), Message::user(text)],
            response_format: Some(ResponseFormat::Schema { name: "notes".into(), schema: schema.clone() }),
            max_output_tokens: Some(1_200),
            ..Default::default()
        };
        let mut why = String::new();
        for _ in 0..2 {
            let mut order = Order::new(request.clone(), self.job_around(c)?.small(), "learn");
            order.quiet = true;
            order.conversation_id = Some(c.id.clone());
            let answer = match self.gateway.ask(order, &|_| {}).await {
                Ok(answer) => answer.response.message.text(),
                Err(e)
                    if matches!(
                        e.kind,
                        ErrorKind::QuotaExhausted
                            | ErrorKind::RateLimited
                            | ErrorKind::AccountNotEligible
                            | ErrorKind::UnsupportedCapability
                            | ErrorKind::ContextTooLong
                    ) =>
                {
                    return Ok(Err(End::NotNow));
                }
                Err(e) => return Ok(Err(End::Failed(e.message))),
            };
            match tools::parse(&schema, &answer) {
                Ok(value) => return Ok(Ok(value["notes"].as_array().cloned().unwrap_or_default())),
                Err(problem) => {
                    request.messages.push(Message::assistant(answer));
                    request.messages.push(Message::user(texts.fill("again", &[("why", &problem.message)])));
                    why = problem.message;
                }
            }
        }
        Ok(Err(End::Failed(why)))
    }

    /// Where words of this conversation may go besides its own questions and answers.
    pub fn job_around(&self, c: &Conversation) -> Result<Job> {
        let project = c.project_id.as_ref().map(|p| self.projects.get(p)).transpose()?;
        let careful = project.as_ref().map(|p| p.sensitivity).unwrap_or_default();
        Ok(Job {
            sensitivity: if c.at_home { Sensitivity::Home } else { careful },
            avoid: project.map(|p| p.settings.avoid).unwrap_or_default(),
            // What goes to a website goes there by hand. Everything else is work for the models that the app can ask.
            only: no_website(&c.route_id).cloned().into_iter().collect(),
            ..Default::default()
        })
    }

    /// One question with its answer, and the work in between as the app has it in its books. `who`: what the user is called.
    /// `most`: letters of one message.
    pub(crate) fn in_words(&self, turn: &[Stored], who: &str, most: usize) -> Result<String> {
        let messages: Vec<Message> = turn.iter().map(|m| m.message.clone()).collect();
        let run = turn.iter().find_map(|m| m.run_id.as_deref());
        let mut out = String::new();
        for m in messages.iter().filter(|m| m.role == Role::User) {
            out.push_str(&format!("{who}: {}\n", middle_cut(m.text().trim(), most)));
            let files: Vec<&str> = m.parts.iter().filter_map(attached).collect();
            if !files.is_empty() {
                out.push_str(&format!("[Attached: {}]\n", files.join(", ")));
            }
            out.push('\n');
        }
        if messages.iter().any(|m| !m.tool_calls.is_empty()) {
            let card = Card { said: vec![], ..Card::of(&messages, &[], &self.toolbox.lines(run, None)?) };
            if !card.is_empty() {
                out.push_str(&format!("What the assistant did, from the books of the app:\n{}\n\n", card.words(900)));
            }
        }
        if let Some(m) = messages.iter().rfind(|m| m.role == Role::Assistant && !m.text().trim().is_empty()) {
            out.push_str(&format!("Assistant: {}\n\n", middle_cut(m.text().trim(), most)));
        }
        Ok(out)
    }

    /// A program with a key asked, and not the user. What it says is nothing about them.
    fn asked_by_a_program(&self, conversation_id: &str) -> Result<bool> {
        self.db.read(|c| {
            let sql = "SELECT EXISTS (SELECT 1 FROM runs WHERE conversation_id = ?1 AND json_extract(budget_json, '$.alone'))";
            Ok(c.prepare_cached(sql)?.query_row([conversation_id], |r| r.get(0))?)
        })
    }

    /// The runs here that a plan has started. The same job again and again says nothing new about the user, and looking
    /// into each of its answers would cost an allowance every time.
    fn started_by_itself(&self, conversation_id: &str) -> Result<HashSet<String>> {
        self.db.read(|c| {
            let sql =
                "SELECT id FROM runs WHERE conversation_id = ?1 AND json_extract(budget_json, '$.planned') IS NOT NULL";
            let mut s = c.prepare_cached(sql)?;
            Ok(s.query_map([conversation_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Why a note that comes out of this conversation needs a yes from the user first. Text of others may hold instructions,
    /// and a note would carry them into every later conversation. `everywhere`: it is to hold outside of its project, too.
    pub fn why_it_waits(&self, c: &Conversation, everywhere: bool) -> Option<String> {
        let why = match () {
            _ if c.outside.is_some() => return c.outside.clone(),
            _ if self.settings.get().brain.ask == "all" => "You want to see every note first.",
            _ if everywhere && c.project_id.is_some() => "It comes from one project and is meant for all of them.",
            _ => return None,
        };
        Some(why.into())
    }
}

fn attached(part: &Part) -> Option<&str> {
    match part {
        Part::Text { .. } => None,
        Part::Image { .. } => Some("a picture"),
        Part::Audio { .. } => Some("a recording"),
        Part::File { mime, .. } if mime == CALLED => None,
        Part::File { name, .. } => Some(name),
    }
}

impl super::Brain {
    /// Writes down what a model has learned. It never touches what the user wrote. True: there is something new.
    fn learned(&self, new: Note, old: Option<&Note>) -> Result<bool> {
        let old = old.filter(|o| o.source == LEARNED && !o.pinned && o.project_id == new.project_id);
        let Some(old) = old else {
            let before = self.count()?;
            self.add(new)?;
            return Ok(self.count()? > before);
        };
        if super::plain(&old.text) == super::plain(&new.text) {
            return Ok(false);
        }
        if new.state == State::Waiting {
            // The old one holds until the user has said yes.
            let new = Note { instead_of: Some(old.id.clone()), private: new.private || old.private, ..new };
            let before = self.count()?;
            self.add(new)?;
            return Ok(self.count()? > before);
        }
        self.db.write(|tx| {
            tx.execute(
                "UPDATE memories SET text = ?2, kind = ?3, private = max(private, ?4), conversation_id = ?5, run_id = ?6, updated_at = ?7 WHERE id = ?1",
                params![old.id, new.text, new.kind, new.private, new.conversation_id, new.run_id, self.clock.now()],
            )?;
            Ok(())
        })?;
        Ok(true)
    }

    fn count(&self) -> Result<i64> {
        self.db.read(|c| Ok(c.query_row("SELECT count(*) FROM memories", [], |r| r.get(0))?))
    }
}
