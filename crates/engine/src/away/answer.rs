//! How an answer gets back: a preview while it is written, the questions in between, and the whole of it at the end.

use super::{Away, Bot, Line, words};
use crate::hub::Item;
use crate::runs::Run;
use bots::text::{Block, for_discord, read};
use bots::{Button, Look, Place, Trouble};
use domain::chat::Role;
use domain::clock::local_moment;
use domain::event::RunEvent;
use domain::task::RunStatus;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use store::{Result, params};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, sleep_until};

/// Telegram forgets a preview after half a minute, so it is shown again before that.
const AGAIN: Duration = Duration::from_secs(20);
/// So much of a long answer is in a preview at Discord: its end, where something happens.
const TAIL: usize = 1_000;
/// More pictures than this do not go out with one answer.
const PICTURES: usize = 10;

/// What is known of an answer while it is written.
#[derive(Debug, Default, PartialEq)]
struct View {
    /// What is finished and written down.
    done: String,
    /// What is being written.
    now: String,
    /// Where the part begins that the present model writes. If it fails, only that part is thrown away.
    from: usize,
    doing: String,
    /// It is paused, or waits for its allowance.
    rests: bool,
}

impl View {
    fn text(&self) -> String {
        [self.done.as_str(), self.now.as_str()]
            .iter()
            .filter(|t| !t.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// `task`: it is about one of a team, not about the answer itself.
    fn hear(&mut self, event: &RunEvent, task: bool, now: i64) {
        match event {
            RunEvent::TaskChanged { status, title } if status == "RUNNING" => self.doing.clone_from(title),
            RunEvent::PlanReady { tasks } => self.doing = format!("There is a plan with {tasks} parts"),
            RunEvent::ToolExecutionStarted { summary, .. } => self.doing.clone_from(summary),
            RunEvent::ToolExecutionCompleted { .. } => self.doing.clear(),
            RunEvent::Waiting { reason, until } => {
                let when = until.map(|t| format!(" It goes on {}.", local_moment(t, now))).unwrap_or_default();
                self.doing = format!("{reason}{when}");
            }
            RunEvent::Loading { reason } => self.doing.clone_from(reason),
            _ if task => {}
            RunEvent::RunStarted { .. } => (self.now, self.from, self.doing) = Default::default(),
            RunEvent::MessageStarted { .. } => (self.now, self.from) = Default::default(),
            RunEvent::RouteSelected { .. } => {
                self.from = self.now.len();
                self.doing.clear();
            }
            RunEvent::RouteFailed { .. } => self.now.truncate(self.from),
            RunEvent::TextDelta { text } => {
                self.doing.clear();
                self.now.push_str(text);
            }
            RunEvent::MessageCompleted { .. } => {
                self.done = self.text();
                (self.now, self.from) = Default::default();
            }
            _ => {}
        }
    }
}

struct Follower {
    all: Arc<Away>,
    bot: Arc<Bot>,
    run: String,
    place: Place,
    view: View,
    /// Questions to the user that stand there, with their message.
    asks: HashMap<String, i64>,
    /// The number of the preview at Telegram.
    draft: i64,
    /// The message at Discord that shows how far it is.
    note: Option<i64>,
    /// The previews are not taken there, so there are no more.
    dark: bool,
}

/// How a run stands in `bot_answers`.
struct Owed {
    note: Option<i64>,
    upto: i64,
    told_at: i64,
    parts: usize,
}

fn is_over(status: RunStatus) -> bool {
    status.is_final() || status == RunStatus::Interrupted
}

impl Away {
    /// Tells how a run goes, where it was asked for. `next`: what happens from now on.
    pub(super) fn follow(self: &Arc<Self>, bot: &Arc<Bot>, run: &str, place: Place, next: Receiver<Arc<Item>>) {
        // Every preview needs a number of its own, also after a start of the app. Telegram takes one that is not too large.
        static DRAFTS: AtomicI64 = AtomicI64::new(0);
        let began = self.desk.clock.now() / 1_000 % 1_000_000_000;
        let draft = began + 1 + DRAFTS.fetch_add(1, Ordering::Relaxed);
        bot.now().drafts.insert(draft, run.into());
        let follower = Follower {
            all: self.clone(),
            bot: bot.clone(),
            run: run.into(),
            place,
            view: View::default(),
            asks: HashMap::new(),
            draft,
            note: None,
            dark: false,
        };
        tokio::spawn(follower.go(next));
    }

    fn owed(&self, run: &str) -> Result<Owed> {
        self.desk.db.read(|c| {
            let sql = "SELECT note, upto, told_at, parts FROM bot_answers WHERE run_id = ?1";
            let row = c.query_row(sql, [run], |r| {
                Ok(Owed { note: r.get(0)?, upto: r.get(1)?, told_at: r.get(2)?, parts: r.get::<_, i64>(3)? as usize })
            });
            Ok(row?)
        })
    }

    fn owe(&self, run: &str, column: &str, value: Option<i64>) {
        let sql = format!("UPDATE bot_answers SET {column} = ?2 WHERE run_id = ?1");
        if let Err(e) = self.desk.db.write(|tx| Ok(tx.execute(&sql, params![run, value])?)) {
            tracing::error!("how much of an answer was sent could not be written down: {e}");
        }
    }
}

impl Follower {
    async fn go(mut self, mut next: Receiver<Arc<Item>>) {
        if let Err(e) = self.watch(&mut next).await {
            tracing::warn!("an answer could not be told at {}: {e}", self.bot.service.name());
        }
        self.bot.now().drafts.remove(&self.draft);
        self.bot.news.notify_one();
    }

    async fn watch(&mut self, next: &mut Receiver<Arc<Item>>) -> Result<()> {
        self.note = self.all.owed(&self.run)?.note;
        if self.load().await? {
            return self.finish().await;
        }
        // The first one goes out at once: it says that the question has arrived.
        let mut turn = Some(self.bot.turn());
        let mut shown = Instant::now();
        loop {
            // Telegram forgets it otherwise. A message at Discord stays.
            let again = matches!(self.bot.line, Line::Telegram(_)).then(|| shown + AGAIN);
            let quiet = self.dark || self.view.rests || !self.asks.is_empty();
            let at = turn.or(again).filter(|_| !quiet);
            let before = self.view.text().len() + self.view.doing.len();
            let doing = self.view.doing.clone();
            tokio::select! {
                biased;
                // The answer is told after the next start.
                _ = self.bot.stop.cancelled() => return Ok(()),
                item = next.recv() => match item {
                    Ok(item) if item.envelope.run_id == self.run => {
                        if self.hear(&item.envelope.event, item.envelope.task_id.is_some()).await? {
                            return self.finish().await;
                        }
                    }
                    Ok(_) => {}
                    // Too much happened in the meantime. What counts is written down.
                    Err(RecvError::Lagged(_)) => {
                        if self.load().await? {
                            return self.finish().await;
                        }
                    }
                    Err(RecvError::Closed) => return Ok(()),
                },
                _ = sleep_until(at.unwrap_or(shown)), if at.is_some() => {
                    self.show().await;
                    turn = None;
                    shown = Instant::now();
                    continue;
                }
            }
            let changed = before != self.view.text().len() + self.view.doing.len() || doing != self.view.doing;
            if turn.is_none() && changed {
                turn = Some(self.bot.turn());
            }
        }
    }

    /// Reads how it stands. True: it is over.
    async fn load(&mut self) -> Result<bool> {
        // In this order. One that goes on after an interruption keeps its old state until its first step, and one that
        // ends is on this list until its last state is written down. The news about that comes after both.
        let works = self.all.runs.at_work_ids().contains(&self.run);
        let run = self.all.runs.get(&self.run)?;
        self.view.done = self.told_after(&run, self.all.owed(&self.run)?.upto)?.0;
        (self.view.now, self.view.from) = Default::default();
        self.view.rests = matches!(run.status, RunStatus::WaitingForQuota | RunStatus::Paused);
        let approvals = self.all.desk.approvals.clone();
        let open = approvals.pending()?.into_iter().filter(|a| a.question.run_id.as_ref() == Some(&self.run));
        let open: Vec<String> = open.map(|a| a.id).collect();
        let over: Vec<String> = self.asks.keys().filter(|id| !open.contains(id)).cloned().collect();
        for id in over {
            let state = approvals.from_afar(&id).map(|a| a.0.state).unwrap_or_default();
            self.answered(&id, &state).await;
        }
        for id in open {
            self.ask(&id).await?;
        }
        Ok(!works && is_over(run.status))
    }

    /// True: it is over.
    async fn hear(&mut self, event: &RunEvent, task: bool) -> Result<bool> {
        match event {
            RunEvent::ApprovalRequested { approval_id, .. } => self.ask(approval_id).await?,
            RunEvent::ApprovalResolved { approval_id, state } => self.answered(approval_id, state).await,
            RunEvent::RunCompleted { .. } | RunEvent::RunCancelled {} => return Ok(true),
            RunEvent::RunChanged { status, note, until } => match status.parse() {
                Ok(RunStatus::WaitingForQuota) => self.rest(note, *until).await,
                Ok(RunStatus::Paused) => self.rest("It is paused.", None).await,
                Ok(_) => self.view.rests = false,
                Err(_) => {}
            },
            _ => self.view.hear(event, task, self.all.desk.clock.now()),
        }
        Ok(false)
    }

    // On the way ---------------------------------------------------------------------------------

    async fn show(&mut self) {
        let text = self.all.desk.redactor.clean(&self.view.text());
        let doing = if self.view.doing.is_empty() && self.view.now.is_empty() { "Thinking" } else { &self.view.doing };
        let doing: String = self.all.desk.redactor.clean(doing).chars().take(120).collect();
        let done = match &self.bot.line {
            Line::Telegram(line) => line.draft(&self.place, self.draft, read(&text), &doing).await,
            Line::Discord(line) => {
                let start = text.char_indices().rev().nth(TAIL).map_or(0, |(at, _)| at);
                let mut blocks = for_discord(read(&text[start..])).pop().unwrap_or_default();
                blocks.push(Block::Foot(if doing.is_empty() { "Writing".into() } else { doing }));
                let stop = [vec![Button::new("Stop", format!("stop:{}", self.run), Look::Plain)]];
                match self.note {
                    Some(note) => line.edit(&self.place, note, &blocks, &stop).await,
                    None => match line.send(&self.place, &blocks, &stop, true).await {
                        Ok(note) => {
                            self.note = Some(note);
                            self.all.owe(&self.run, "note", self.note);
                            Ok(())
                        }
                        Err(t) => Err(t),
                    },
                }
            }
        };
        match done {
            Ok(()) | Err(Trouble::Away(_)) => {}
            Err(Trouble::Wait(seconds)) => self.bot.pause(seconds),
            Err(t) => {
                tracing::info!("{} does not take the preview of an answer: {t}", self.bot.service.name());
                self.dark = true;
            }
        }
    }

    /// Takes the message away that shows how far it is.
    async fn clear(&mut self) {
        if let (Line::Discord(line), Some(note)) = (&self.bot.line, self.note.take()) {
            if let Err(t) = line.remove(&self.place, note).await {
                tracing::info!("a message could not be taken away: {t}");
            }
            self.all.owe(&self.run, "note", None);
        }
    }

    /// Something only the user can decide.
    async fn ask(&mut self, id: &str) -> Result<()> {
        let (approval, all) = self.all.desk.approvals.from_afar(id)?;
        if approval.state != "pending" || self.asks.contains_key(id) {
            return Ok(());
        }
        self.clear().await;
        let (blocks, may) = words::question(&approval, all);
        let buttons = words::yes_or_no(&approval, may);
        let message = self.bot.say(&self.place, blocks, &buttons, false).await;
        self.asks.insert(id.into(), message.unwrap_or(0));
        Ok(())
    }

    async fn answered(&mut self, id: &str, state: &str) {
        let Some(message) = self.asks.remove(id) else { return };
        self.view.doing.clear();
        let Ok((approval, _)) = self.all.desk.approvals.from_afar(id) else { return };
        if message != 0
            && let Err(t) = self.bot.line.edit(&self.place, message, &words::answered(&approval, state)).await
        {
            tracing::info!("a question could not be changed: {t}");
        }
    }

    async fn rest(&mut self, why: &str, until: Option<i64>) {
        if std::mem::replace(&mut self.view.rests, true) {
            return;
        }
        self.clear().await;
        let paused = until.is_none();
        let goes_on = match until.filter(|_| self.all.desk.settings.get().agents.go_on) {
            Some(t) => {
                let when = local_moment(t, self.all.desk.clock.now());
                format!("It goes on by itself {when}, if the app is open then.")
            }
            None => "It goes on when you press the button.".into(),
        };
        let why = if why.is_empty() { "The free allowance is used up for the moment." } else { why };
        let go = Button::new(if paused { "Go on" } else { "Try now" }, format!("go:{}", self.run), Look::Plain);
        let stop = Button::new("Stop", format!("stop:{}", self.run), Look::Plain);
        let said = words::say(format!("{why}\n{goes_on}"));
        self.bot.say(&self.place, said, &[vec![go, stop]], false).await;
    }

    // The end ------------------------------------------------------------------------------------

    /// What was written after this message: the words, who wrote the last of them, whether it was only practice, and the
    /// number of the last message.
    fn told_after(&self, run: &Run, upto: i64) -> Result<(String, Option<String>, bool, i64)> {
        let Some(chat) = &run.conversation_id else { return Ok(Default::default()) };
        let all = self.all.desk.chats.messages(chat, None, 2_000)?;
        let last = all.last().map_or(upto, |m| m.n.max(upto));
        let mine = all.into_iter().filter(|m| m.n > upto && m.run_id.as_ref() == Some(&run.id));
        let mine: Vec<_> = mine.filter(|m| m.message.role == Role::Assistant).collect();
        let texts: Vec<String> =
            mine.iter().map(|m| m.message.text().trim().to_string()).filter(|t| !t.is_empty()).collect();
        let practice = mine.iter().any(|m| m.simulated);
        Ok((texts.join("\n\n"), mine.iter().rev().find_map(|m| m.route_label.clone()), practice, last))
    }

    /// What there is to say at the end besides the answer, and a button for it.
    fn ending(&self, run: &Run) -> (Option<String>, Option<&'static str>) {
        let error = || {
            let past = self.all.desk.hub.history(&run.id, 0).unwrap_or_default();
            past.into_iter().rev().find_map(|e| match e.event {
                RunEvent::Error { message, advice, .. } => Some(format!("{message} {advice}").trim().to_string()),
                _ => None,
            })
        };
        match run.status {
            RunStatus::Completed => (None, None),
            RunStatus::Cancelled => (Some("Stopped.".into()), None),
            RunStatus::Interrupted => {
                let why = "The app was closed while it was working on this. Everything up to then is saved, and nothing runs twice.";
                (Some(why.into()), Some("Go on"))
            }
            RunStatus::PartiallyCompleted => {
                let why = run.error.clone().unwrap_or_else(|| "Not everything could be finished.".into());
                (Some(why), Some("Go on"))
            }
            _ => {
                let why = error().or_else(|| run.error.clone()).unwrap_or_else(|| "It did not work out.".into());
                (Some(why), Some("Try again"))
            }
        }
    }

    async fn finish(&mut self) -> Result<()> {
        let desk = self.all.desk.clone();
        let run = self.all.runs.get(&self.run)?;
        let owed = self.all.owed(&self.run)?;
        let (text, model, practice, last) = self.told_after(&run, owed.upto)?;
        let mut blocks;
        let mut buttons = vec![];
        let mut pictures = vec![];
        let closed = self.all.closed(self.bot.service, run.project_id.as_deref(), run.conversation_id.as_deref());
        if let Some(why) = closed {
            blocks = words::say(why);
        } else {
            blocks = read(&desk.redactor.clean(&text));
            let (why, button) = self.ending(&run);
            blocks.extend(why.iter().flat_map(|w| words::say(desk.redactor.clean(w))));
            buttons.extend(button.map(|b| vec![Button::new(b, format!("go:{}", self.run), Look::Plain)]));
            pictures = desk.shelf.of_run(&self.run)?;
            pictures.retain(|p| p.mime.starts_with("image/") && p.created_at > owed.told_at);
            if blocks.is_empty() {
                blocks = words::say("It is done.");
            }
            if pictures.len() > PICTURES {
                let more = pictures.len() - PICTURES;
                blocks.extend(words::say(format!("{more} more pictures are in the app.")));
                pictures.drain(..more);
            }
            if practice {
                blocks.push(Block::Foot("Practice: a rule wrote this, not a language model.".into()));
            } else if let Some(model) = model.filter(|_| desk.settings.get().away.show_model) {
                blocks.push(Block::Foot(model));
            }
        }
        let parts = self.bot.line.parts(blocks);
        let all = parts.len() + pictures.len();
        for n in owed.parts..all {
            let sent = match parts.get(n) {
                Some(part) => {
                    let buttons = if n + 1 == parts.len() { &buttons[..] } else { &[] };
                    let send = || self.bot.line.send(&self.place, part, buttons, n > 0);
                    self.bot.surely(send).await.map(drop)
                }
                None => {
                    let p = &pictures[n - parts.len()];
                    match desk.shelf.bytes(&p.id) {
                        Ok(bytes) => {
                            let send = || self.bot.line.send_file(&self.place, &p.name, &p.mime, &bytes);
                            self.bot.surely(send).await
                        }
                        Err(_) => Ok(()),
                    }
                }
            };
            match sent {
                Ok(()) => self.all.owe(&self.run, "parts", Some(n as i64 + 1)),
                // Nobody reads there any more, or it is not taken. The answer is in the app.
                Err(t @ (Trouble::Closed | Trouble::Refused(_))) => {
                    tracing::info!("{} did not take an answer: {t}", self.bot.service.name());
                }
                // After the next start, or with a new token.
                Err(_) => return Ok(()),
            }
        }
        self.clear().await;
        desk.db.write(|tx| {
            tx.execute(
                "UPDATE bot_answers SET open = 0, note = NULL, parts = 0, upto = ?2, told_at = ?3 WHERE run_id = ?1",
                params![self.run, last, desk.clock.now()],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::chat::Finish;

    #[test]
    fn a_preview_shows_the_words_and_what_is_being_done() {
        let mut view = View::default();
        let text = |t: &str| RunEvent::TextDelta { text: t.into() };
        let started = RunEvent::MessageStarted { message_id: "m".into() };
        let route = RunEvent::RouteSelected {
            route_id: "r".into(),
            provider: "p".into(),
            model: "m".into(),
            why: String::new(),
        };
        let failed = RunEvent::RouteFailed {
            route_id: "r".into(),
            kind: domain::error::ErrorKind::RateLimited,
            message: String::new(),
        };
        let tool = RunEvent::ToolExecutionStarted {
            execution_id: "e".into(),
            call_id: "c".into(),
            name: "read_file".into(),
            summary: "Read a.txt".into(),
        };
        for event in [&started, &route, &text("Half an an"), &failed, &route, &text("I look "), &text("first.")] {
            view.hear(event, false, 0);
        }
        assert_eq!(view.text(), "I look first.");
        // The words of a team are not the answer.
        view.hear(&text("of somebody else"), true, 0);
        view.hear(&RunEvent::MessageCompleted { message_id: "m".into(), finish: Finish::ToolCalls }, false, 0);
        view.hear(&tool, false, 0);
        assert_eq!((view.text().as_str(), view.doing.as_str()), ("I look first.", "Read a.txt"));
        view.hear(&started, false, 0);
        view.hear(&text("Then this."), false, 0);
        assert_eq!((view.text().as_str(), view.doing.as_str()), ("I look first.\n\nThen this.", ""));
        view.hear(&RunEvent::TaskChanged { status: "RUNNING".into(), title: "Write the page".into() }, true, 0);
        assert_eq!(view.doing, "Write the page");
    }
}
