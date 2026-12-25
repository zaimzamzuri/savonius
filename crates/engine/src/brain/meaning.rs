//! Finding notes by what they mean. A small model on the user's own computers turns every note into numbers, once, while
//! nothing else is at work. A question gets its numbers when it is asked, and the notes that are closest to it are found, also
//! when they share no word with it. Without that model, or when it takes too long, the words alone have to do. The same model
//! reads the files of projects (`library/meaning.rs`).

use super::{Brain, Note, Want};
use crate::desk::Desk;
use crate::settings::Pcs;
use domain::clock::MINUTE;
use domain::tokens::estimate_text;
use local::meaning::{Numbers, question};
use std::time::Duration;
use store::{Error, Result, params};

/// From which closeness on a note fits a question, and how far behind the closest one it may be. Tried on 2026-12-25 with 30
/// notes and 75 questions, some of them in other languages than their note: 93 of 100 questions found it, and half a note too
/// many came along with each.
const CLOSE: f64 = 0.33;
const BEHIND: f64 = 0.1;
/// A private note ties the conversation to the user's own computers, so it has to fit for certain.
const SURE: f64 = 0.42;
/// A question waits no longer than this for its numbers. The model goes on by itself, and is awake for the next one.
pub(crate) const PATIENCE: Duration = Duration::from_millis(1_500);
/// In tokens. The model does one thing at a time, and a question must not stand in line for long.
const AT_ONCE: u32 = 400;
/// After a failure everything waits this long for the next try.
const AGAIN: i64 = 5 * MINUTE;
/// Whoever looks at a project sees how far the reading is, and not every single step.
const TELL_AFTER: usize = 20;
/// So many letters of the beginning and of the end of a long question say what it is about.
const EACH_END: usize = 700;
/// Questions whose numbers are still known. Everybody who works on the same question looks for the same notes.
const ASKED: usize = 16;

/// The question, the model, and what it made of the question.
pub(super) type Asked = Vec<(String, String, Numbers)>;

/// "Yes", "go on" and "thanks" are close to everything and to nothing.
pub(crate) fn says_something(text: &str) -> bool {
    let long = text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 3).count();
    // Scripts that put no spaces between words, or only few letters into one.
    let dense = |c: &char| matches!(*c as u32, 0xE00..=0xEFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF);
    long > 1 || text.chars().filter(dense).count() > 3
}

fn both_ends(text: &str) -> String {
    let all = text.chars().count();
    if all <= 2 * EACH_END {
        return text.to_string();
    }
    let end: String = text.chars().skip(all - EACH_END).collect();
    format!("{}\n{end}", text.chars().take(EACH_END).collect::<String>())
}

impl Desk {
    /// Whether notes can be found by their meaning: the user wants it, and somebody is there who can do it.
    pub fn finds_by_meaning(&self) -> bool {
        self.settings.get().brain.meaning && (self.pcs.chosen(Pcs::FIND).is_some() || self.local.can_find())
    }

    /// The numbers of a question, unless that takes too long.
    pub(crate) async fn numbers_of(&self, text: &str, patience: Duration) -> Option<(String, Numbers)> {
        if !self.finds_by_meaning() {
            return None;
        }
        let ask = question(&self.words().texts.fill("find", &[]), &both_ends(text));
        if let Some((_, model, numbers)) = self.brain.asked().iter().find(|(known, ..)| *known == ask) {
            return Some((model.clone(), numbers.clone()));
        }
        let (local, pcs, brain) = (self.local.clone(), self.pcs.clone(), self.brain.clone());
        let work = tokio::spawn(async move {
            let texts = [ask];
            let (model, mut numbers) = match pcs.chosen(Pcs::FIND) {
                Some(pc) => pcs.numbers(&pc, &texts).await?,
                None => local.numbers(&texts).await?,
            };
            let ([ask], numbers) = (texts, numbers.swap_remove(0));
            let mut asked = brain.asked();
            asked.push((ask, model.clone(), numbers.clone()));
            let too_many = asked.len().saturating_sub(ASKED);
            asked.drain(..too_many);
            tools::Result::Ok((model, numbers))
        });
        match tokio::time::timeout(patience, work).await {
            Ok(Ok(Ok(found))) => Some(found),
            Ok(Ok(Err(e))) => {
                tracing::info!("the words alone have to do: {e}");
                None
            }
            Ok(Err(e)) => {
                tracing::error!("the numbers of a question: {e}");
                None
            }
            Err(_) => None,
        }
    }

    /// The notes for a request: by their words, and by what they mean if that is possible.
    pub async fn notes_that_fit(&self, want: &Want<'_>) -> Result<Vec<Note>> {
        let close = match says_something(want.text) && self.brain.has_numbers()? {
            true => self.numbers_of(want.text, PATIENCE).await,
            // Nothing could be found with them, so the model need not even wake up.
            false => None,
        };
        let close = match close {
            Some((model, numbers)) => {
                self.brain.only_numbers_of(&model)?;
                self.brain.closest(want, &model, &numbers)?
            }
            None => Vec::new(),
        };
        self.brain.fitting(want, &close)
    }

    /// Gives numbers to what has none yet: first to notes that are new or were reworded, then to the files of projects where
    /// the user wants that. Called now and then while nothing else is at work, and it stops when `busy` says so. Returns how
    /// many notes and pieces of files were read.
    pub async fn understand(&self, busy: impl Fn() -> bool) -> Result<usize> {
        let Ok(_alone) = self.brain.reading.try_lock() else { return Ok(0) };
        let (mut read, mut pieces) = (0, 0);
        while !busy() && self.finds_by_meaning() && self.clock.now() >= self.brain.rests_until() {
            let notes = self.brain.without_numbers(AT_ONCE)?;
            let piece = if notes.is_empty() { self.next_piece()? } else { None };
            let texts: Vec<String> = match &piece {
                Some(piece) => vec![piece.whole.clone()],
                None => notes.iter().map(|(_, text)| text.clone()).collect(),
            };
            if texts.is_empty() {
                break;
            }
            let found = match self.pcs.chosen(Pcs::FIND) {
                Some(pc) => self.pcs.numbers(&pc, &texts).await,
                None => self.local.numbers(&texts).await,
            };
            match (found, &piece) {
                (Ok((model, numbers)), None) => {
                    self.brain.keep_numbers(&model, &notes, &numbers)?;
                    read += notes.len();
                }
                (Ok((model, numbers)), Some(piece)) => {
                    let first = numbers.first().ok_or_else(|| Error::other("A piece of a file got no numbers."))?;
                    self.library.keep_numbers(&model, piece, first)?;
                    pieces += 1;
                    if pieces % TELL_AFTER == 0 {
                        self.hub.changed("projects");
                    }
                }
                (Err(e), _) => {
                    tracing::info!("the reading for the search by meaning goes on later: {e}");
                    if let Some(piece) = &piece {
                        self.library.could_not_read(piece);
                    }
                    self.brain.rest_until(self.clock.now() + AGAIN);
                    break;
                }
            }
        }
        if read > 0 {
            self.hub.changed("notes");
        }
        if pieces > 0 {
            self.hub.changed("projects");
        }
        Ok(read + pieces)
    }
}

impl Brain {
    fn has_numbers(&self) -> Result<bool> {
        self.db.read(|c| Ok(c.prepare_cached("SELECT EXISTS (SELECT 1 FROM meanings)")?.query_row([], |r| r.get(0))?))
    }

    /// Notes without numbers, the newest first, so many that they are done soon. One that no model gets needs none.
    pub(super) fn without_numbers(&self, tokens: u32) -> Result<Vec<(String, String)>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT id, text FROM memories WHERE state = 'on' AND id NOT IN (SELECT memory_id FROM meanings) ORDER BY n DESC LIMIT 32",
            )?;
            let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let (mut out, mut all): (Vec<(String, String)>, u32) = (Vec::new(), 0);
            for row in rows {
                let (id, text) = row?;
                all += estimate_text(&text);
                if all > tokens && !out.is_empty() {
                    break;
                }
                out.push((id, text));
            }
            Ok(out)
        })
    }

    /// Numbers of different models say nothing about each other. Where another model reads the questions now, the notes have to
    /// be read again.
    fn only_numbers_of(&self, model: &str) -> Result<()> {
        let sql = "SELECT EXISTS (SELECT 1 FROM meanings WHERE model <> ?1)";
        let others: bool = self.db.read(|c| Ok(c.prepare_cached(sql)?.query_row([model], |r| r.get(0))?))?;
        if others {
            self.db.write(|tx| Ok(tx.execute("DELETE FROM meanings WHERE model <> ?1", [model])?))?;
        }
        Ok(())
    }

    pub(super) fn keep_numbers(&self, model: &str, notes: &[(String, String)], numbers: &[Numbers]) -> Result<()> {
        if notes.len() != numbers.len() {
            return Err(Error::other("Some notes got no numbers."));
        }
        self.db.write(|tx| {
            tx.prepare_cached("DELETE FROM meanings WHERE model <> ?1")?.execute([model])?;
            // It may have been reworded or deleted while the model read it.
            let mut s = tx.prepare_cached(
                "INSERT OR REPLACE INTO meanings(memory_id, model, numbers) SELECT id, ?2, ?3 FROM memories WHERE id = ?1 AND text = ?4",
            )?;
            for ((id, text), numbers) in notes.iter().zip(numbers) {
                s.execute(params![id, model, numbers.bytes(), text])?;
            }
            Ok(())
        })
    }

    /// The notes that come close enough to a question, the closest first.
    fn closest(&self, w: &Want, model: &str, asked: &Numbers) -> Result<Vec<String>> {
        let mut all: Vec<(f64, bool, String)> = self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT m.id, m.private, v.numbers FROM meanings v JOIN memories m ON m.id = v.memory_id
                 WHERE v.model = ?4 AND m.state = 'on' AND (m.project_id = ?1 OR (m.project_id IS NULL AND NOT ?3)) AND (m.private = 0 OR ?2)",
            )?;
            let args = params![w.project_id, w.at_home, w.project_only, model];
            let rows = s.query_map(args, |r| {
                let close = r.get_ref(2)?.as_blob().map_or(0.0, |b| asked.closeness(b));
                Ok((close, r.get(1)?, r.get(0)?))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let best = all.iter().map(|(close, ..)| *close).fold(0.0, f64::max);
        all.retain(|(close, private, _)| *close >= if *private { SURE } else { CLOSE } && *close >= best - BEHIND);
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(all.into_iter().map(|(.., id)| id).collect())
    }

    /// How many notes there are that models get, and how many of them have their numbers.
    pub fn understood(&self) -> Result<(i64, i64)> {
        self.db.read(|c| {
            let sql = "SELECT count(*), count(v.memory_id) FROM memories m LEFT JOIN meanings v ON v.memory_id = m.id WHERE m.state = 'on'";
            Ok(c.prepare_cached(sql)?.query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?)
        })
    }
}
