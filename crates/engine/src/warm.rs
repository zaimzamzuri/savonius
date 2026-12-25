//! A model on one of the user's own computers reads slowly: what takes a cloud service a second can take it a minute. But
//! what it has read it keeps, as long as the next request begins with exactly the same words. So the app remembers word for
//! word what such a model got to read last in a conversation, and puts the next question at the end of that, instead of
//! telling the whole story once more in a shorter way.

use crate::agent::Pick;
use crate::brain::Note;
use crate::card;
use crate::chats::Stored;
use crate::context::{OLD_FILE, as_line, mend, weight};
use crate::crew::Crew;
use crate::registry::Which;
use crate::router::Job;
use crate::texts::Texts;
use crate::toolbox::Offer;
use domain::chat::{ChatRequest, Message, Part, Role, ToolSpec};
use std::collections::HashSet;
use std::sync::Mutex;
use store::Result;

/// So many conversations are remembered. The program behind a model has room for a few as well, and not for many.
const MOST: usize = 3;

/// Some models can only go back to places that llama.cpp has kept for them. The one at the last question is there as long as
/// the work on it is no longer than 8,192 tokens. Somewhat less here, because the app only estimates.
const NEAR: u32 = 6_000;

/// What a model has read of a conversation, exactly as it was sent.
#[derive(Debug, Clone, Default)]
pub struct Read {
    pub conversation_id: String,
    /// The question it was read for.
    pub run_id: String,
    pub route_id: String,
    /// Its chat format leaves finished steps as they are when the next question comes.
    pub keeps: bool,
    /// It does not, so all of it has to be read once more from the last place on that the model can go back to: where that is in
    /// `before`, and what was said since then as it is stored.
    pub again: Option<(usize, Vec<Stored>)>,
    pub at: i64,
    pub system: String,
    /// The instructions without what is different for every question: the notes, and what is in the folder.
    pub bare: String,
    /// What was in the folder, as the instructions say it, and what has changed there as far as the model was told.
    pub overview: String,
    pub moved: String,
    pub tools: Vec<ToolSpec>,
    /// What opened the groups of these tools.
    pub pick: Pick,
    /// Every note the model was told.
    pub notes: Vec<Note>,
    /// Steps the user had taken back by then.
    pub undone: HashSet<(String, String)>,
    /// The conversation before the question.
    pub before: Vec<Message>,
    /// There was no room for what was said up to this message.
    pub left_out: Option<i64>,
    /// So many messages are stored before the question, and this is the last of them.
    pub count: usize,
    pub upto: Option<String>,
    /// What the app wrote under the question.
    pub asked: Vec<Part>,
    /// The question and the work on it, and the newest stored message among them.
    pub turn: Vec<Message>,
    pub newest: Option<String>,
}

impl Read {
    /// Whether the model has read this line in the instructions or in the conversation before the question.
    fn says(&self, line: &str) -> bool {
        self.system.contains(line) || self.before.iter().any(|m| m.text().contains(line))
    }

    /// Takes away what the conversation says from this place on. What stood under a question there is no longer known then.
    pub fn back_to(&mut self, place: usize) {
        self.before.truncate(place);
        if !self.says(&self.moved) {
            self.moved.clear();
        }
        let mut notes = std::mem::take(&mut self.notes);
        notes.retain(|n| self.says(&as_line(n)));
        self.notes = notes;
    }

    /// The same conversation with another question at its end. Only what the model does not know yet goes along with it.
    pub fn go_on(mut self, notes: &[Note], folder: &str, hint: String, texts: &Texts) -> Self {
        self.asked.clear();
        let mut under = |name: &str, text: &str| {
            self.asked.push(Part::Text { text: texts.fill(name, &[("text", text)]) });
        };
        let new: Vec<&Note> = notes.iter().filter(|n| self.notes.iter().all(|old| old.id != n.id)).collect();
        if !new.is_empty() {
            under("notes_now", &new.iter().map(|n| as_line(n)).collect::<Vec<_>>().join("\n"));
        }
        if let Some(moved) = moved(&self.overview, folder).filter(|moved| *moved != self.moved) {
            under("folder_now", if moved.is_empty() { "nothing" } else { &moved });
            self.moved = moved;
        }
        if !hint.is_empty() {
            self.asked.push(Part::Text { text: hint });
        }
        self.notes.extend(new.into_iter().cloned());
        self
    }
}

/// What is new in a folder and what is gone. None if one of the lists has not all of it, because then nobody can tell.
fn moved(old: &str, new: &str) -> Option<String> {
    let only = |here: &str, there: &str, sign: char| -> Vec<String> {
        let there: HashSet<&str> = there.lines().collect();
        let lines = here.lines().filter(|l| !there.contains(l) && *l != "(empty)");
        lines.map(|l| format!("{sign} {l}")).collect()
    };
    let all = !old.contains('…') && !new.contains('…');
    all.then(|| [only(new, old, '+'), only(old, new, '-')].concat().join("\n"))
}

/// The conversations that models on the user's own computers have in front of them, the newest last. Only in memory: after a
/// restart of the app no model knows anything any more.
#[derive(Default)]
pub struct Warm(Mutex<Vec<Read>>);

impl Warm {
    pub fn keep(&self, read: Read) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|r| r.conversation_id != read.conversation_id);
        all.push(read);
        let old = all.len().saturating_sub(MOST);
        all.drain(..old);
    }

    pub fn of(&self, conversation_id: &str) -> Option<Read> {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().find(|r| r.conversation_id == conversation_id).cloned()
    }
}

impl Crew {
    /// What the model that is about to answer has read of this conversation, if it still remembers it and all of it still
    /// holds. `earlier`: everything stored before the question. `question`: what this run has of the conversation. `bare`:
    /// the instructions as they are now. `pick` grows by what was open before, because the tools stand in front of
    /// everything else.
    pub fn read_before(
        &self,
        earlier: &[Stored],
        question: &[Message],
        bare: &str,
        offers: &[Offer],
        pick: &mut Pick,
        job: &Job,
    ) -> Result<Option<Read>> {
        let desk = &self.desk;
        let Some(mut read) = self.conversation_id.as_deref().and_then(|id| desk.warm.of(id)) else { return Ok(None) };
        let Some(view) = desk.registry.routes(Which::One(&read.route_id))?.pop() else { return Ok(None) };
        if view.asleep || view.awake_since.is_some_and(|since| since > read.at) {
            // It was loaded anew, so it has forgotten everything.
            return Ok(None);
        }
        // Messages are only added at the end or cut off from there, so everything before this one is as it was.
        let Some((old, later)) = earlier.split_at_checked(read.count) else { return Ok(None) };
        if old.last().map(|m| &m.id) != read.upto.as_ref() {
            return Ok(None);
        }
        let mut runs: HashSet<&str> = old.iter().filter_map(|m| m.run_id.as_deref()).collect();
        let last = read.run_id.clone();
        read.again = None;
        if last != self.run_id {
            match later.iter().position(|m| Some(&m.id) == read.newest.as_ref()) {
                Some(at) if later.iter().all(|m| m.run_id.as_ref() == Some(&last)) => {
                    let rest = mend(later[at + 1..].iter().map(|m| m.message.clone()).collect());
                    let asked = card::question(&read.turn);
                    let near = asked == read.turn.len() || weight(&read.turn) <= NEAR;
                    read.again = (!read.keeps).then(|| {
                        let work = later.iter().skip_while(|m| m.message.role == Role::User);
                        if near { (read.before.len() + asked, work.cloned().collect()) } else { (0, earlier.to_vec()) }
                    });
                    read.before.append(&mut read.turn);
                    read.before.extend(desk.unpack(rest, usize::MAX, OLD_FILE));
                    runs.insert(&last);
                }
                // The question it was read for was taken back, with everything that came of it.
                None if later.is_empty() => {
                    read.turn.clear();
                    read.moved.clear();
                    read.back_to(read.before.len());
                }
                // Somebody else has answered a question since.
                _ => return Ok(None),
            }
        }
        let undone = desk.toolbox.undone(&read.conversation_id)?;
        let taken_back = |all: &HashSet<(String, String)>| -> HashSet<(String, String)> {
            all.iter().filter(|(run, _)| runs.contains(run.as_str())).cloned().collect()
        };
        let private = read.notes.iter().any(|n| n.private) && !self.stays_home();
        if private
            || read.bare != bare
            || !desk.brain.still(&read.notes)?
            || taken_back(&undone) != taken_back(&read.undone)
        {
            return Ok(None);
        }
        read.undone = undone;
        let mut wider = Pick { opened: self.groups_in_use(&read.tools)?, ..pick.clone() };
        wider.opened.extend(read.pick.opened.iter().cloned());
        if last != self.run_id {
            wider.text = format!("{}\n{}", read.pick.text, pick.text);
        }
        let kits = &desk.words().kits;
        let tools = kits.choose(offers.to_vec(), &wider.text, wider.mode, &wider.opened);
        let tools: Vec<ToolSpec> = tools.iter().map(Offer::spec).collect();
        let answers = match job.named() {
            Some(id) => *id == read.route_id,
            None => {
                let mut messages = vec![Message::system(&read.system)];
                messages.extend(read.before.iter().chain(question).cloned());
                let request = ChatRequest { messages, tools: tools.clone(), ..Default::default() };
                let job = Job { stay: Some(read.route_id.clone()), ..job.clone() };
                let first = desk.router.decide(&request, &job)?.candidates.into_iter().next();
                first.is_some_and(|c| c.view.route.id == read.route_id)
            }
        };
        if !answers {
            return Ok(None);
        }
        *pick = wider;
        // With other tools it all begins differently, and then the short version is read sooner.
        Ok(Some(read).filter(|read| read.tools == tools))
    }
}

#[cfg(test)]
#[path = "warm_tests.rs"]
mod tests;
