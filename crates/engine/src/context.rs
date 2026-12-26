//! Decides what a model gets to read: what the task needs, as little as possible, and never more than fits.
//! Free allowances are counted in tokens, so everything that is left out here is work that can still be done today.

use crate::brain::Note;
use crate::brain::meaning::{PATIENCE, says_something};
use crate::card::{Card, Folded, question};
use crate::chats::{Conversation, KEPT, Stored};
use crate::desk::Desk;
use crate::gateway::Order;
use crate::library::{Hit, overview};
use crate::live::{POINTED, in_words};
use crate::projects::Project;
use crate::results::{has_to_wait, not_shown, only_a_part, part};
use crate::router::Job;
use crate::shelf::Shelf;
use crate::skills::{self, CALLED};
use crate::toolbox::{Helper, Offer, Scope, Work};
use base64::Engine;
use domain::brand::brand;
use domain::chat::{ChatRequest, Message, Part, Role};
use domain::clock::format_time;
use domain::task::Mode;
use domain::tokens::{estimate_message, estimate_text};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use store::Result;
use tokio_util::sync::CancellationToken;
use tools::permission::PermissionMode;
use tools::{Access, Category, Failure, Output, Plan, SideEffect, Workspace, document_text, middle_cut};

/// What goes into the instructions at the top of a request. The order never changes, so that providers can reuse them.
#[derive(Default)]
pub struct Frame<'a> {
    pub mode: Mode,
    pub project: Option<&'a Project>,
    pub workspace: Option<&'a Workspace>,
    /// What is in the folder, if it is not to be looked up.
    pub overview: Option<&'a str>,
    pub copy: bool,
    /// It started by itself.
    pub planned: bool,
    /// Another program has handed it in as a job.
    pub by_program: bool,
    /// It changes nothing, whatever the rights of the project are.
    pub look_only: bool,
    pub tools: bool,
    /// The skills a model may read, in words.
    pub skills: &'a str,
    pub notes: &'a [Note],
    pub summary: &'a str,
    /// What only this agent is told.
    pub role: &'a str,
}

/// Earlier messages that go along with a question.
#[derive(Debug, Default)]
pub struct Past {
    pub messages: Vec<Message>,
    /// There was no room for what was said up to this message, and no summary stands in for it.
    pub left_out: Option<i64>,
}

/// Pictures are sent again for so many questions. After that the model has its own words about them.
const PICTURES_FOR: usize = 3;
const OLD_RESULT: usize = 1_600;
pub const OLD_FILE: usize = 6_000;
/// A handover card is never longer than this, in tokens.
const CARD: u32 = 2_000;

pub fn weight(messages: &[Message]) -> u32 {
    messages.iter().map(estimate_message).sum()
}

impl Desk {
    pub fn system(&self, f: &Frame) -> String {
        let texts = &self.words().texts;
        let day = format_time(self.clock.now()).chars().take(10).collect::<String>();
        let mut parts = vec![texts.fill("base", &[("app", &brand().name), ("date", &day)])];
        if f.mode == Mode::Instant {
            parts.push(texts.fill("instant", &[]));
        }
        if f.tools {
            parts.push(texts.fill("tools", &[]));
        }
        if let (Some(p), Some(w)) = (f.project, f.workspace) {
            let system = match std::env::consts::OS {
                "windows" => "Windows",
                "macos" => "macOS",
                _ => "Linux",
            };
            let folder = f.overview.map_or_else(|| overview(w), str::to_string);
            let values = [
                ("name", p.name.as_str()),
                ("system", system),
                ("description", p.description.trim()),
                ("overview", &folder),
            ];
            parts.push(texts.fill("project", &values));
            if f.copy {
                parts.push(texts.fill("copy", &[]));
            } else if p.permission_mode == PermissionMode::ReadOnly && !f.look_only {
                parts.push(texts.fill("read_only", &[]));
            }
        }
        if f.planned {
            parts.push(texts.fill("planned", &[]));
        }
        if f.by_program {
            parts.push(texts.fill("by_program", &[]));
        }
        if f.look_only {
            parts.push(texts.fill("look_only", &[]));
        }
        let own = self.settings.get().data.instructions.trim().to_string();
        if !own.is_empty() {
            parts.push(texts.fill("instructions", &[("text", &own)]));
        }
        if let Some(text) = f.project.map(|p| p.instructions.trim()).filter(|t| !t.is_empty()) {
            parts.push(texts.fill("project_instructions", &[("text", text)]));
        }
        if !f.skills.is_empty() {
            parts.push(f.skills.to_string());
        }
        if !f.notes.is_empty() {
            let list: Vec<String> = f.notes.iter().map(as_line).collect();
            parts.push(texts.fill("notes", &[("text", &list.join("\n"))]));
        }
        if !f.role.is_empty() {
            parts.push(f.role.to_string());
        }
        if !f.summary.is_empty() {
            parts.push(texts.fill("summary", &[("text", f.summary)]));
        }
        parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    /// What was said before the question of this run.
    pub fn past(&self, conversation: &Conversation, run_id: &str, room: u32) -> Result<Past> {
        let all = self.chats.messages(&conversation.id, None, 2_000)?;
        let (mine, mut earlier): (Vec<Stored>, Vec<Stored>) =
            all.into_iter().partition(|m| m.run_id.as_deref() == Some(run_id));
        earlier.retain(|m| m.n > conversation.summary_upto);
        self.told(earlier, skills::all_called(mine.iter().map(|m| &m.message)), room)
    }

    /// Earlier turns, newest first until the room is full. Of old ones only the words stay: what the tools said then
    /// can be asked for again. `called`: the skills whose words stand in the question already.
    pub fn told(&self, earlier: Vec<Stored>, mut called: HashSet<String>, room: u32) -> Result<Past> {
        let undone = match earlier.first() {
            Some(m) => self.toolbox.undone(&m.conversation_id)?,
            None => HashSet::new(),
        };
        let turns = turns(earlier);
        let mut left = room;
        let mut kept: Vec<Vec<Message>> = Vec::new();
        let last: Vec<Option<i64>> = turns.iter().map(|t| t.last().map(|m| m.n)).collect();
        for (age, turn) in turns.into_iter().rev().enumerate() {
            let run = turn.iter().find_map(|m| m.run_id.clone());
            let gone = undone.iter().filter(|(r, _)| Some(r) == run.as_ref()).map(|(_, call)| call.as_str());
            let mut gone: HashSet<&str> = gone.collect();
            let messages = turn.into_iter().map(|m| m.message);
            let mut messages: Vec<Message> = if age == 0 {
                let mut last: Vec<Message> = messages.collect();
                let read = skills::read_in(&last);
                for m in last.iter_mut().filter(|m| m.role == Role::Tool) {
                    match m.tool_call_id.as_ref().and_then(|id| read.get(id)) {
                        // They still hold for the next question, and half of them would lead astray.
                        Some(name) if m.text().len() > OLD_FILE => {
                            m.parts = vec![Part::Text { text: skills::gone(&self.words().texts, &[name]) }];
                        }
                        Some(_) => {}
                        None => shorten(m, OLD_RESULT),
                    }
                }
                self.taken_back(&mut last, &mut gone);
                self.in_short(mend(last), run.as_deref(), room / 3)?
            } else {
                let words = messages.filter(|m| m.role != Role::Tool && m.tool_calls.is_empty());
                words.map(|m| Message { continuation: None, ..m }).collect()
            };
            if !gone.is_empty()
                && let Some(answer) = messages.iter_mut().rfind(|m| m.role == Role::Assistant)
            {
                // The steps themselves are not told any more, but the answer still says what was done.
                answer.parts.push(Part::Text { text: self.words().texts.fill("taken_back", &[]) });
            }
            for m in messages.iter_mut().rev() {
                // The words of a skill that was called more than once go along once, where it was called last.
                m.parts.retain(
                    |p| !matches!(p, Part::File { name, mime, .. } if mime == CALLED && !called.insert(name.clone())),
                );
            }
            let messages = self.unpack(messages, if age + 1 < PICTURES_FOR { usize::MAX } else { 0 }, OLD_FILE);
            let cost = weight(&messages);
            if cost > left {
                break;
            }
            left -= cost;
            kept.push(messages);
        }
        let left_out = last[..last.len() - kept.len()].last().copied().flatten();
        Ok(Past { messages: kept.into_iter().rev().flatten().collect(), left_out })
    }

    /// Says it where the user has taken a step back, or the model would rely on what is no longer there. `gone`: the calls,
    /// and in the end only those that are not among these messages.
    pub fn taken_back(&self, messages: &mut [Message], gone: &mut HashSet<&str>) {
        for m in messages.iter_mut().filter(|m| m.role == Role::Tool) {
            if m.tool_call_id.as_deref().is_some_and(|id| gone.remove(id)) {
                m.parts.push(Part::Text { text: self.words().texts.fill("taken_back", &[]) });
            }
        }
    }

    /// What stands in for the first steps of a piece of work. `found`: what a model wrote down about them.
    pub fn card(
        &self,
        turn: &[Message],
        upto: usize,
        run_id: Option<&str>,
        task_id: Option<&str>,
        found: &str,
        most: u32,
    ) -> Result<String> {
        let lines = self.toolbox.lines(run_id, task_id)?;
        let card = Card::of(&turn[..upto], &turn[upto..], &lines);
        let texts = &self.words().texts;
        let found = if found.is_empty() { String::new() } else { texts.fill("found", &[("text", found)]) };
        let good = lines.iter().filter(|l| l.status == "SUCCEEDED").map(|l| l.call_id.as_str()).collect();
        let skills = skills::still_hold(texts, turn, upto, &good, most + most / 2);
        Ok(texts.fill("handover", &[("card", &card.words(most.min(CARD))), ("found", &found)]) + &skills)
    }

    /// Finished work, with a card instead of its first steps if they would fill more than `room`.
    fn in_short(&self, turn: Vec<Message>, run_id: Option<&str>, room: u32) -> Result<Vec<Message>> {
        if weight(&turn) <= room {
            return Ok(turn);
        }
        let start = question(&turn);
        let upto = fold_at(&turn, start, room.saturating_sub(weight(&turn[..start]) + room / 4));
        if upto == start {
            return Ok(turn);
        }
        let text = self.card(&turn, upto, run_id, None, "", room / 4)?;
        Ok(with_card(&turn, &Folded { upto, text, ..Default::default() }))
    }

    /// Puts attached files into the messages: pictures and sound as they are, everything else as its text,
    /// which every model can read. `most`: characters of one file.
    pub fn unpack(&self, messages: Vec<Message>, pictures: usize, most: usize) -> Vec<Message> {
        let encode = |bytes: Vec<u8>| base64::engine::general_purpose::STANDARD.encode(bytes);
        let mut left = pictures;
        let mut part = |part: Part| -> Part {
            let id = |data: &str| data.strip_prefix(KEPT).map(str::to_string);
            let gone = |name: &str| Part::Text { text: format!("[The attached file {name} is no longer kept.]") };
            match part {
                Part::Image { mime, data } => match id(&data) {
                    Some(_) if left == 0 => Part::Text { text: "[A picture was attached here.]".into() },
                    Some(id) => {
                        left -= 1;
                        self.shelf.bytes(&id).map_or_else(|_| gone(""), |b| Part::Image { mime, data: encode(b) })
                    }
                    None => Part::Image { mime, data },
                },
                Part::Audio { mime, data } => match id(&data) {
                    Some(id) => {
                        self.shelf.bytes(&id).map_or_else(|_| gone(""), |b| Part::Audio { mime, data: encode(b) })
                    }
                    None => Part::Audio { mime, data },
                },
                Part::File { name, mime, data } => match id(&data) {
                    Some(id) => match self.shelf.bytes(&id) {
                        Ok(bytes) if mime == POINTED => {
                            Part::Text { text: self.words().texts.fill("pointed", &[("text", &in_words(&bytes))]) }
                        }
                        Ok(bytes) if mime == CALLED => {
                            Part::Text { text: skills::in_words(&self.words().texts, &bytes, most) }
                        }
                        Ok(bytes) => Part::Text { text: file_text(&name, bytes, most) },
                        Err(_) => gone(&name),
                    },
                    None => Part::File { name, mime, data },
                },
                text => text,
            }
        };
        let mut out = messages;
        // The newest pictures come first when not all of them may go along.
        for message in out.iter_mut().rev() {
            message.parts = std::mem::take(&mut message.parts).into_iter().map(&mut part).collect();
        }
        out
    }

    /// Places in the project that fit a question. A folder that was never read takes a while,
    /// so this waits only a moment and works with what is there.
    pub async fn look_up(&self, project: &Project, w: &Workspace, text: &str, cancel: &CancellationToken) -> Vec<Hit> {
        if !self.settings.get().context.retrieve || project.settings.no_index || !says_something(text) {
            return vec![];
        }
        let (library, id, folder, cancel) = (self.library.clone(), project.id.clone(), w.clone(), cancel.clone());
        let read = tokio::task::spawn_blocking(move || library.refresh(&id, &folder, &cancel));
        if let Ok(Ok(Err(e))) = tokio::time::timeout(Duration::from_millis(1_500), read).await {
            tracing::warn!("the project could not be read into the search index: {e}");
        }
        self.along(project, text, 6, PATIENCE).await.unwrap_or_default()
    }

    /// The places as a note under the question. With tools a model can look for itself, so it only gets to know where.
    pub fn hints(&self, hits: &[Hit], tools: bool) -> String {
        if hits.is_empty() {
            return String::new();
        }
        let mut left = self.settings.get().context.retrieve_tokens;
        let mut out = Vec::new();
        for h in hits {
            let place = format!("{}:{}-{}", h.path, h.first_line, h.last_line);
            let text = if tools {
                let line = h.text.lines().map(str::trim).find(|l| l.len() > 3).unwrap_or("");
                format!("- {place}  {}", line.chars().take(100).collect::<String>())
            } else {
                format!("--- {place}\n{}", h.text.trim_end())
            };
            let cost = estimate_text(&text);
            if cost > left {
                break;
            }
            left -= cost;
            out.push(text);
        }
        self.words().texts.fill("hints", &[("text", &out.join("\n"))])
    }

    /// Sums up the older part of a conversation once it is long, so that later questions need not carry it along.
    /// `now`: also a shorter one, because there was no room for it.
    pub async fn summarize(&self, conversation_id: &str, job: &Job, now: bool) -> Result<bool> {
        let c = self.chats.get(conversation_id)?;
        let limit = self.settings.get().context.summarize_above;
        let all = self.chats.messages(conversation_id, None, 2_000)?;
        let turns = turns(all.into_iter().filter(|m| m.n > c.summary_upto).collect());
        let as_words = |turn: &[Stored]| -> String {
            let mut out = String::new();
            for m in turn.iter().filter(|m| m.message.role != Role::Tool) {
                let text = m.message.text();
                if !text.is_empty() {
                    let who = if m.message.role == Role::User { "User" } else { "Assistant" };
                    out.push_str(&format!("{who}: {}\n\n", middle_cut(&text, 6_000)));
                }
            }
            out
        };
        let words: Vec<(i64, String)> = turns.iter().map(|t| (t.last().map_or(0, |m| m.n), as_words(t))).collect();
        let total: u32 = words.iter().map(|(_, w)| estimate_text(w)).sum();
        // The newest turns always stay as they are.
        if words.len() < 3 || (total < limit && !now) {
            return Ok(false);
        }
        let mut text = if c.summary.is_empty() { String::new() } else { format!("Summary so far: {}\n\n", c.summary) };
        let (mut upto, mut taken) = (0, 0);
        for (n, words) in words.iter().take(words.len() - 2) {
            if taken > total / 2 || taken > 30_000 {
                break;
            }
            taken += estimate_text(words);
            text.push_str(words);
            upto = *n;
        }
        let texts = &self.words().texts;
        let request = ChatRequest {
            messages: vec![Message::system(texts.fill("summarize", &[])), Message::user(text)],
            max_output_tokens: Some(1_500),
            ..Default::default()
        };
        let mut order = Order::new(request, job.small(), "summary");
        order.quiet = true;
        order.conversation_id = Some(conversation_id.into());
        match self.gateway.ask(order, &|_| {}).await {
            Ok(answer) => {
                self.chats.set_summary(conversation_id, answer.response.message.text().trim(), upto)?;
                Ok(true)
            }
            Err(e) => {
                tracing::info!("no summary this time: {:?}", e.kind);
                Ok(false)
            }
        }
    }
}

/// A note as models get it.
pub fn as_line(note: &Note) -> String {
    format!("- ({}) {}", note.kind, note.text)
}

/// Everything from one question to the next.
pub(crate) fn turns(messages: Vec<Stored>) -> Vec<Vec<Stored>> {
    let mut out: Vec<Vec<Stored>> = Vec::new();
    for m in messages {
        if m.message.role == Role::User || out.is_empty() {
            out.push(vec![]);
        }
        if let Some(last) = out.last_mut() {
            last.push(m);
        }
    }
    out
}

/// Cuts the words of a message in the middle.
pub fn shorten(m: &mut Message, most: usize) {
    let note = only_a_part(m.kept_as.as_deref());
    for part in &mut m.parts {
        if let Part::Text { text } = part
            && text.len() > most + 200
        {
            let before = text.strip_suffix(note.as_str()).unwrap_or(text);
            *text = format!("{}{note}", middle_cut(before, most));
        }
    }
}

/// The work as a model gets to see it: the question, the card for the steps that were put away, and the steps after them.
pub fn with_card(turn: &[Message], folded: &Folded) -> Vec<Message> {
    let start = question(turn);
    if folded.upto <= start || folded.upto > turn.len() {
        return turn.to_vec();
    }
    let mut out = turn[..start].to_vec();
    match out.last_mut() {
        Some(last) => last.parts.push(Part::Text { text: folded.text.clone() }),
        None => out.push(Message::user(&folded.text)),
    }
    out.extend(turn[folded.upto..].iter().cloned());
    out
}

/// Where the work has to begin so that the rest of it fits into `room`. Steps go whole, so that no result is left without
/// its call, and the newest one always stays. `start` itself: nothing has to go, or nothing can.
pub fn fold_at(turn: &[Message], start: usize, room: u32) -> usize {
    let begins = |i: &usize| turn[*i].role != Role::Tool;
    let asks = |i: &usize| turn[*i].role == Role::User || !turn[*i].tool_calls.is_empty();
    let steps: Vec<usize> = (start..turn.len()).filter(begins).collect();
    let Some(newest) = steps.iter().copied().rev().find(asks) else { return start };
    // From the end, because each step is only weighed once that way.
    let (mut at, mut sum, mut end) = (newest, 0, turn.len());
    for step in steps.into_iter().rev() {
        sum += weight(&turn[step..end]);
        end = step;
        if step < newest && sum > room {
            break;
        }
        at = at.min(step);
    }
    at
}

/// The results of the newest step, when they alone are too much. As many as fit are shown whole, and the others wait until
/// they are asked for again. Scraps of all of them would be worse: models take what they see for the whole, and make up the
/// rest. Only one that does not even fit alone gets shorter. Returns the calls whose results wait.
pub fn squeeze(turn: &mut [Message], room: u32) -> Vec<String> {
    let mut waiting: Vec<(usize, Message)> = Vec::new();
    if weight(turn) > room {
        for (i, m) in turn.iter_mut().enumerate() {
            let note = not_shown(m.tool_name.as_deref().unwrap_or_default(), m.kept_as.as_deref());
            if can_wait(m, note.len()) {
                let note = Message { parts: vec![Part::Text { text: note }], ..m.clone() };
                waiting.push((i, std::mem::replace(m, note)));
            }
        }
    }
    waiting.retain_mut(|(i, m)| {
        std::mem::swap(&mut turn[*i], m);
        let too_much = weight(turn) > room;
        if too_much {
            std::mem::swap(&mut turn[*i], m);
        }
        too_much
    });
    let shown = |m: &Message| m.role == Role::Tool && !has_to_wait(m) && m.text().len() > 500;
    if !waiting.is_empty() && !turn.iter().any(shown) {
        let (i, first) = waiting.remove(0);
        turn[i] = first;
    }
    let mut most = 32_000;
    while most > 500 && weight(turn) > room {
        most /= 2;
        turn.iter_mut().filter(|m| m.role == Role::Tool).for_each(|m| shorten(m, most));
    }
    waiting.into_iter().filter_map(|(_, m)| m.tool_call_id).collect()
}

/// Whether this result can be had again without doing anything twice. For a short one it is not worth the trouble.
fn can_wait(m: &Message, note: usize) -> bool {
    let only_looks = |name: &String| {
        tools::spec(name).is_some_and(|s| matches!(s.side_effect, SideEffect::None | SideEffect::ReadOnly))
    };
    let again = m.kept_as.is_some() || m.tool_name.as_ref().is_some_and(only_looks);
    m.role == Role::Tool && again && !has_to_wait(m) && m.text().len() > 2 * note
}

/// Every tool call has to be followed by its result, or providers refuse the whole conversation.
/// One that never got a result, because it was stopped, gets one that says so.
pub fn mend(messages: Vec<Message>) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    let mut open = Vec::new();
    let close = |out: &mut Vec<Message>, open: &mut Vec<domain::chat::ToolCall>| {
        out.extend(open.drain(..).map(|call| Message::tool(&call, "Not done: the user stopped the work here.")));
    };
    for m in messages {
        if m.role == Role::Tool {
            let before = open.len();
            open.retain(|c: &domain::chat::ToolCall| Some(&c.id) != m.tool_call_id.as_ref());
            // A result nobody asked for is as bad as a missing one.
            if open.len() < before {
                out.push(m);
            }
            continue;
        }
        close(&mut out, &mut open);
        open.clone_from(&m.tool_calls);
        out.push(m);
    }
    close(&mut out, &mut open);
    out
}

/// Shortens what the tools said before the newest two steps. What stood in the middle is lost by that without anybody
/// noticing, so it is only for when nobody can make notes of it.
pub fn shorten_old(turn: &mut [Message]) {
    let asks: Vec<usize> = turn.iter().enumerate().filter(|(_, m)| !m.tool_calls.is_empty()).map(|(i, _)| i).collect();
    let upto = if asks.len() > 2 { asks[asks.len() - 2] } else { 0 };
    let read = skills::read_in(&turn[..upto]);
    let instructions = |m: &Message| m.tool_call_id.as_ref().is_some_and(|id| read.contains_key(id));
    let results = turn[..upto].iter_mut().filter(|m| m.role == Role::Tool && !instructions(m));
    results.for_each(|m| shorten(m, OLD_RESULT));
}

/// Takes away the oldest turns until the rest fits. Whole turns, so that no result is left without its call.
pub fn drop_old(before: &mut Vec<Message>, room: u32) {
    while weight(before) > room && !before.is_empty() {
        let next = before.iter().skip(1).position(|m| m.role == Role::User).map_or(before.len(), |i| i + 1);
        before.drain(..next);
    }
}

fn file_text(name: &str, bytes: Vec<u8>, most: usize) -> String {
    match document_text(name, bytes) {
        Ok(text) if text.trim().is_empty() => format!("[The attached file {name} has no text that can be read.]"),
        Ok(text) => {
            let cut = middle_cut(&text, most);
            let note = if cut.len() < text.len() { " (only a part of it)" } else { "" };
            format!("[Attached file {name}{note}]\n{cut}\n[End of {name}]")
        }
        Err(e) => format!("[The attached file {name} could not be read: {e}]"),
    }
}

/// Lets a model read on in an attached file that was too long to go along.
pub struct Attachments {
    /// Name and id. Models rarely want to read on, so no text is taken out of them before.
    files: Vec<(String, String)>,
    shelf: Shelf,
}

impl Attachments {
    /// Files of more than `most` bytes. Of two with the same name the newer one counts.
    pub fn of<'a>(
        desk: &Desk,
        messages: impl DoubleEndedIterator<Item = &'a Message>,
        most: usize,
    ) -> Option<Arc<dyn Helper>> {
        let mut files: Vec<(String, String)> = Vec::new();
        for part in messages.rev().flat_map(|m| &m.parts) {
            if let Part::File { name, data, mime } = part
                && mime != POINTED
                && mime != CALLED
                && let Some(id) = data.strip_prefix(KEPT)
                && files.iter().all(|f| f.0 != *name)
                && desk.shelf.get(id).is_ok_and(|a| a.size > most as i64)
            {
                files.push((name.clone(), id.to_string()));
            }
        }
        if files.is_empty() { None } else { Some(Arc::new(Self { files, shelf: desk.shelf.clone() })) }
    }
}

pub fn attachment_offer(names: &[&String]) -> Offer {
    Offer {
            name: "read_attachment".into(),
            title: "Read an attached file".into(),
            description: "Reads on in an attached file of which you only got a part. Give a line to start from, or words to look for.".into(),
            category: Category::Documents,
            access: Access::Free,
            side_effect: SideEffect::ReadOnly,
            timeout_ms: 60_000,
            idempotent: true,
            needs_project: false,
            returns: "Lines of the file.".into(),
            source: "built in".into(),
            input: json!({ "type": "object", "required": ["name"], "additionalProperties": false, "properties": {
                "name": { "type": "string", "enum": names, "description": "The file." },
                "start_line": { "type": "integer", "minimum": 1, "description": "The first line to read." },
                "find": { "type": "string", "description": "Only the places with these words." } } }),
        }
}

impl Helper for Attachments {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        vec![attachment_offer(&self.files.iter().map(|f| &f.0).collect::<Vec<_>>())]
    }

    fn plan(&self, _: &str, args: &Value, _: &Scope) -> tools::Result<Plan> {
        Ok(Plan::new(Access::Free, format!("Read on in {}", args["name"].as_str().unwrap_or(""))))
    }

    fn run<'a>(&'a self, _: &'a str, args: &'a Value, _: &'a Plan, _: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            let name = args["name"].as_str().unwrap_or("").to_string();
            let id = self.files.iter().find(|f| f.0 == name).map(|f| f.1.as_str());
            let id = id.ok_or_else(|| Failure::invalid("There is no such file."))?;
            let bytes = self.shelf.bytes(id).map_err(|e| Failure::failed(e.to_string()))?;
            let text = tokio::task::spawn_blocking(move || document_text(&name, bytes)).await;
            let text = text.map_err(|e| Failure::failed(e.to_string()))??;
            let (what, out) = part(&text, args)?;
            Ok(Output { untrusted: true, ..Output::new(what, out) })
        })
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
