//! What is done with the letters: a command or a button at once, a question when its turn has come.

use super::{Away, Bot, Fresh, Line, Service, words};
use crate::chats::{ConversationInput, title_of};
use crate::runs::{Ask, Options, Run, RunFilter};
use crate::shelf::{Owner, kind_of};
use bots::telegram::FETCHES;
use bots::text::{Block, Item, Span};
use bots::{Button, File, Look, Place, What};
use domain::task::{Mode, RunStatus};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use store::{Error, Result, Row, optional, params};

/// A question waits so long whether more of it comes: a message and the one that was passed on with it arrive one after
/// the other.
const QUIET: i64 = 700;
/// The same for pictures that were sent together, and for a text that was too long for one message.
const LONG_QUIET: i64 = 1_500;
/// From this length on, a text may have been cut by the program that sent it.
const CUT: usize = 3_900;
/// How often it is looked whether an answer that others wait for is done, if nobody says so.
const LOOK: Duration = Duration::from_secs(2);

/// A letter that has not been worked off.
#[derive(Debug, Clone)]
pub(super) struct Waiting {
    id: i64,
    place: Place,
    what: What,
    sent: i64,
    came: i64,
    /// It belongs to this chat, whatever begins at its place in the meantime.
    conversation: Option<String>,
}

/// Why a question was not asked.
enum Not {
    /// Another one is still being answered.
    Yet(Vec<String>),
    /// It cannot be, and this is why.
    Ever(String),
}

impl From<Error> for Not {
    fn from(e: Error) -> Self {
        Self::Ever(e.to_string())
    }
}

fn is_known(name: &str) -> bool {
    name == "start" || words::COMMANDS.iter().any(|c| c.0 == name)
}

/// A command, and what follows it. None: it is a question.
fn command(what: &What) -> Option<(String, String)> {
    let What::Words { text, .. } = what else { return None };
    let (name, more) = text.strip_prefix('/')?.split_once(char::is_whitespace).unwrap_or((&text[1..], ""));
    let name = name.split('@').next().unwrap_or("").to_ascii_lowercase();
    // Something like "/etc/hosts" is not meant as one, and neither is a sentence.
    let looks_so = more.is_empty() && !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    (is_known(&name) || looks_so).then(|| (name, more.trim().to_string()))
}

fn is_long(letter: &Waiting) -> bool {
    match &letter.what {
        What::Words { text, group, .. } => group.is_some() || text.encode_utf16().count() >= CUT,
        _ => false,
    }
}

/// Whether the second one is only the rest of the first.
fn belongs(a: &Waiting, b: &Waiting) -> bool {
    let (What::Words { group: one, .. }, What::Words { group: two, .. }) = (&a.what, &b.what) else { return false };
    if command(&b.what).is_some() {
        return false;
    }
    let together = one.is_some() && one == two;
    let near = |ms: i64| (0..=ms).contains(&(b.sent - a.sent));
    together || near(1_000) || is_long(a) && near(5_000)
}

fn sooner(all: &mut Option<Duration>, one: Duration) {
    *all = Some(all.map_or(one, |a| a.min(one)));
}

impl Away {
    /// Works off what comes, until the bot is taken away.
    pub(super) async fn work(self: Arc<Self>, bot: Arc<Bot>) {
        if let Err(e) = self.take_up(&bot).await {
            tracing::warn!("what was left at {} could not be read: {e}", bot.service.name());
        }
        loop {
            let again = self.look(&bot).await.unwrap_or_else(|e| {
                tracing::warn!("messages from {} could not be read: {e}", bot.service.name());
                Some(LOOK * 5)
            });
            tokio::select! {
                _ = bot.stop.cancelled() => return,
                _ = bot.news.notified() => {}
                _ = tokio::time::sleep(again.unwrap_or(Duration::MAX)) => {}
            }
        }
    }

    /// Goes on where the app was closed.
    async fn take_up(self: &Arc<Self>, bot: &Arc<Bot>) -> Result<()> {
        let service = bot.service.as_str();
        // Nobody knows whether these were still asked. To ask twice would be worse than to say so.
        for letter in self.letters(bot, true)? {
            self.done(bot, &[letter.id])?;
            if let Some(chat) = &letter.conversation {
                self.tidy(chat)?;
            }
            let What::Words { text, .. } = letter.what else { continue };
            let said = format!(
                "The app was closed while it read \"{}\". If there is no answer to it, please send it again.",
                title_of(&text)
            );
            bot.say(&letter.place, words::say(said), &[], true).await;
        }
        let owed: Vec<(String, String)> = self.desk.db.read(|c| {
            let mut s = c.prepare("SELECT run_id, place FROM bot_answers WHERE service = ?1 AND open = 1")?;
            Ok(s.query_map([service], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?)
        })?;
        for (run, place) in owed {
            if let Ok(place) = place.parse() {
                self.follow(bot, &run, place, self.desk.hub.watch(None).next);
            }
        }
        Ok(())
    }

    fn letters(&self, bot: &Bot, begun: bool) -> Result<Vec<Waiting>> {
        self.desk.db.read(|c| {
            let mut s =
                c.prepare_cached("SELECT * FROM bot_letters WHERE service = ?1 AND begun = ?2 ORDER BY id LIMIT 500")?;
            let rows = s.query_map(params![bot.service.as_str(), begun], |r| {
                Ok(Waiting {
                    id: r.get("id")?,
                    place: r.get::<_, String>("place")?.parse().unwrap_or_default(),
                    what: r.json("what_json")?,
                    sent: r.get("sent_at")?,
                    came: r.get("came_at")?,
                    conversation: r.get("conversation_id")?,
                })
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    fn done(&self, bot: &Bot, ids: &[i64]) -> Result<()> {
        self.desk.db.write(|tx| {
            for id in ids {
                tx.prepare_cached("DELETE FROM bot_letters WHERE service = ?1 AND id = ?2")?
                    .execute(params![bot.service.as_str(), id])?;
            }
            Ok(())
        })
    }

    /// Does what can be done now. Returns when it is worth looking again, if nothing new comes until then.
    async fn look(self: &Arc<Self>, bot: &Arc<Bot>) -> Result<Option<Duration>> {
        let mut left: VecDeque<Waiting> = self.letters(bot, false)?.into();
        let mut again = None;
        // Where an earlier question waits already, and in which chat. None: a new one begins with it.
        let mut behind = HashSet::new();
        while let Some(letter) = left.pop_front() {
            let given = command(&letter.what);
            if let Some((name, more)) = given.filter(|(name, _)| !self.calls_a_skill(bot, &letter.place, name)) {
                if let Some(question) = self.command(bot, letter, &name, more).await? {
                    left.push_front(question);
                }
                continue;
            }
            if !matches!(letter.what, What::Words { .. }) {
                self.done(bot, &[letter.id])?;
                self.react(bot, letter).await;
                continue;
            }
            let place = letter.place.clone();
            let current = self.current(bot, &place)?;
            let chat_of = |l: &Waiting| l.conversation.clone().or_else(|| current.clone());
            let chat = chat_of(&letter);
            let mut all = vec![letter];
            while let Some(at) = left.iter().position(|l| l.place == place) {
                if !belongs(&all[all.len() - 1], &left[at]) || chat_of(&left[at]) != chat {
                    break;
                }
                all.extend(left.remove(at));
            }
            let ids: Vec<i64> = all.iter().map(|l| l.id).collect();
            let key = (place.clone(), chat.clone());
            let run = chat.as_ref().map(|c| self.at_work(c)).transpose()?.flatten();
            if behind.contains(&key) || run.is_some() || chat.as_ref().is_some_and(|c| bot.now().busy.contains(c)) {
                // It stays with this chat, whatever begins here in the meantime.
                if let Some(chat) = &chat {
                    self.bind(bot, &ids, chat)?;
                }
                if let Some(run) = run {
                    self.say_wait(bot, &all[0], run.status).await;
                }
                behind.insert(key);
                sooner(&mut again, LOOK);
                continue;
            }
            let last = &all[all.len() - 1];
            let quiet = last.came + if is_long(last) { LONG_QUIET } else { QUIET } - self.desk.clock.now();
            if quiet > 0 {
                behind.insert(key);
                sooner(&mut again, Duration::from_millis(quiet as u64));
                continue;
            }
            let chat = chat.map_or_else(|| self.open_chat(bot, &place), Ok)?;
            self.bind(bot, &ids, &chat)?;
            bot.now().busy.insert(chat.clone());
            tokio::spawn(self.clone().put(bot.clone(), place, chat, all));
        }
        Ok(again)
    }

    /// "/pdf" and nothing else is no command, but there can be a skill of that name. Then it is a question like others.
    fn calls_a_skill(&self, bot: &Bot, place: &Place, name: &str) -> bool {
        if is_known(name) {
            return false;
        }
        let project = match self.current(bot, place) {
            Ok(Some(chat)) => self.desk.chats.get(&chat).ok().and_then(|c| c.project_id),
            _ => bot.now().fresh.get(place).and_then(|f| f.project.clone()),
        };
        let project = project.and_then(|id| self.desk.projects.get(&id).ok());
        // Also one that cannot be used right now: the answer to the question says why.
        !matches!(self.desk.skills.called(&format!("/{name}"), project.as_ref()), Ok(None))
    }

    /// The run that is at work in a chat.
    fn at_work(&self, conversation: &str) -> Result<Option<Run>> {
        let open = RunFilter { conversation_id: Some(conversation.into()), open: true, ..Default::default() };
        let ids = self.runs.at_work_ids();
        Ok(self.runs.list(&open)?.into_iter().find(|r| r.status.is_active() || ids.contains(&r.id)))
    }

    /// Says once that a question waits.
    async fn say_wait(&self, bot: &Bot, letter: &Waiting, status: RunStatus) {
        if bot.now().told.insert(letter.id) {
            let said = match status {
                RunStatus::WaitingForApproval => "First the question above needs your answer. Then I go on with this.",
                _ => "I go on with this when the answer above is done. /stop ends it.",
            };
            bot.say(&letter.place, words::say(said), &[], true).await;
        }
    }

    /// Keeps letters for one chat.
    fn bind(&self, bot: &Bot, ids: &[i64], conversation: &str) -> Result<()> {
        self.desk.db.write(|tx| {
            for id in ids {
                tx.prepare_cached(
                    "UPDATE bot_letters SET conversation_id = ?3 WHERE service = ?1 AND id = ?2 AND conversation_id IS NOT ?3",
                )?
                .execute(params![bot.service.as_str(), id, conversation])?;
            }
            Ok(())
        })
    }

    /// What was written here before another chat begins belongs to the one before. That matters after a start, when
    /// everything that was sent in the meantime comes at once.
    fn settle(&self, bot: &Bot, place: &Place, before: i64) -> Result<()> {
        let early: Vec<i64> = self.desk.db.read(|c| {
            let mut s = c.prepare(
                "SELECT id FROM bot_letters WHERE service = ?1 AND place = ?2 AND id < ?3 AND begun = 0 AND conversation_id IS NULL",
            )?;
            let rows = s.query_map(params![bot.service.as_str(), place.to_string(), before], |r| r.get(0))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        if early.is_empty() {
            return Ok(());
        }
        let chat = self.current(bot, place)?.map_or_else(|| self.open_chat(bot, place), Ok)?;
        self.bind(bot, &early, &chat)
    }

    /// Drops the questions that were not asked yet. False: there were none.
    fn leave(&self, bot: &Bot, place: &Place, before: i64) -> Result<bool> {
        self.desk.db.write(|tx| {
            let sql = "DELETE FROM bot_letters WHERE service = ?1 AND place = ?2 AND id < ?3 AND begun = 0";
            Ok(tx.execute(sql, params![bot.service.as_str(), place.to_string(), before])? > 0)
        })
    }

    // Chats and places ---------------------------------------------------------------------------

    /// The chat that goes on at this place.
    fn current(&self, bot: &Bot, place: &Place) -> Result<Option<String>> {
        self.desk.db.read(|c| {
            let sql = "SELECT conversation_id FROM bot_chats WHERE service = ?1 AND bot_id = ?2 AND place = ?3 AND current = 1";
            let key = [bot.service.as_str(), &bot.id, &place.to_string()];
            optional(c.prepare_cached(sql)?.query_row(key, |r| r.get(0)))
        })
    }

    /// Begins a chat at this place, with what was chosen for it.
    fn open_chat(&self, bot: &Bot, place: &Place) -> Result<String> {
        let fresh = {
            let mut now = bot.now();
            let entry = now.fresh.entry(place.clone()).or_default();
            // That its topic still needs a name counts until its first question is asked.
            let unnamed = entry.unnamed;
            std::mem::replace(entry, Fresh { unnamed, ..Default::default() })
        };
        let chat = self.desk.chats.create(&ConversationInput {
            title: fresh.title,
            mode: Some(fresh.mode.unwrap_or_else(|| self.usual_mode())),
            project_id: fresh.project,
            ..Default::default()
        })?;
        self.go_on_with(bot, place, Some(&chat.id))?;
        Ok(chat.id)
    }

    /// Takes a chat away in which nothing was ever asked.
    fn tidy(&self, conversation: &str) -> Result<()> {
        if self.desk.chats.messages(conversation, None, 1)?.is_empty() {
            self.desk.forget_conversation(conversation)?;
            self.desk.hub.changed("conversations");
        }
        Ok(())
    }

    /// From now on this chat goes on there. None: what comes next begins a new one.
    fn go_on_with(&self, bot: &Bot, place: &Place, conversation: Option<&str>) -> Result<()> {
        let (service, place) = (bot.service.as_str(), place.to_string());
        self.desk.db.write(|tx| {
            tx.execute(
                "UPDATE bot_chats SET current = 0 WHERE service = ?1 AND bot_id = ?2 AND place = ?3",
                [service, &bot.id, &place],
            )?;
            if let Some(id) = conversation {
                tx.execute(
                    "INSERT INTO bot_chats(conversation_id, service, bot_id, place, at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(conversation_id) DO UPDATE SET place = excluded.place, current = 1, at = excluded.at",
                    params![id, service, bot.id, place, self.desk.clock.now()],
                )?;
            }
            Ok(())
        })
    }

    /// The chats that began at this bot, the one used last first: id, title and place.
    fn chats_of(&self, bot: &Bot, most: usize) -> Result<Vec<(String, String, Place)>> {
        self.desk.db.read(|c| {
            let mut s = c.prepare(
                "SELECT c.id, c.title, b.place FROM bot_chats b JOIN conversations c ON c.id = b.conversation_id
                 WHERE b.service = ?1 AND b.bot_id = ?2 ORDER BY c.updated_at DESC LIMIT ?3",
            )?;
            let rows = s.query_map(params![bot.service.as_str(), bot.id, most as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?.parse().unwrap_or_default()))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Projects that chats with a bot may work in: `(id, name)`.
    fn open_projects(&self) -> Result<Vec<(String, String)>> {
        let all = self.desk.projects.list()?;
        Ok(all.into_iter().filter(|p| self.is_open(Some(&p.id))).map(|p| (p.id, p.name)).collect())
    }

    // Commands -----------------------------------------------------------------------------------

    /// Answers a command where it was given.
    async fn reply(
        &self,
        bot: &Bot,
        place: &Place,
        press: Option<&str>,
        blocks: Vec<Block>,
        buttons: &[Vec<Button>],
    ) -> Option<i64> {
        if let (Line::Discord(line), Some(press)) = (&bot.line, press) {
            // Only for three seconds. After that it goes the usual way.
            match line.reply(press, &blocks, buttons).await {
                Ok(()) => return None,
                Err(t) => tracing::info!("a command was not answered in time: {t}"),
            }
        }
        bot.say(place, blocks, buttons, false).await
    }

    /// Returns a question that came along with it.
    async fn command(
        self: &Arc<Self>,
        bot: &Arc<Bot>,
        letter: Waiting,
        name: &str,
        more: String,
    ) -> Result<Option<Waiting>> {
        if name == "new" {
            return self.new_chat(bot, letter, more).await;
        }
        let Waiting { id, place, what, .. } = letter;
        let What::Words { press, .. } = what else { return Ok(None) };
        let press = press.as_deref();
        let topics = bot.now().topics;
        self.done(bot, &[id])?;
        match name {
            "start" => {
                // The code is not needed any more: this is its owner already.
                bot.now().code = None;
                self.reply(bot, &place, press, words::hello(bot.service, topics), &[]).await;
            }
            "stop" => {
                let stopped = match self.current(bot, &place)? {
                    Some(chat) => self.stop_all(&chat)?,
                    None => false,
                };
                // Its question may not even be asked yet.
                let left = !stopped && self.leave(bot, &place, id)?;
                // The end of an answer says it too, but Discord wants a word about each command.
                if !stopped || press.is_some() {
                    let said = if stopped || left { "Stopped." } else { "Nothing is being written here." };
                    self.reply(bot, &place, press, words::say(said), &[]).await;
                }
            }
            "chats" => {
                let (blocks, buttons) = self.list(bot, &place, topics)?;
                self.reply(bot, &place, press, blocks, &buttons).await;
            }
            "mode" => {
                let now = self.mode_at(bot, &place)?;
                let mut lines = vec![format!("This chat works as {}. You can choose another way:", mode_name(now))];
                lines.extend(words::MODES.iter().map(|(_, name, does)| format!("{name}: {does}")));
                let button = |(mode, name, _): &(Mode, &str, &str)| {
                    vec![Button::new(*name, format!("mode:{}", mode.as_str()), Look::Plain)]
                };
                let buttons: Vec<_> = words::MODES.iter().filter(|m| m.0 != now).map(button).collect();
                self.reply(bot, &place, press, words::say(lines.join("\n")), &buttons).await;
            }
            "project" => {
                let all = self.open_projects()?;
                let (said, buttons) = if all.is_empty() {
                    let said = "No project is open to bots. In the app, under On the go, you choose which ones are.";
                    (said, vec![])
                } else {
                    let button = |(id, name): &(String, String)| {
                        vec![Button::new(
                            name.chars().take(60).collect::<String>(),
                            format!("project:{id}"),
                            Look::Plain,
                        )]
                    };
                    let mut buttons: Vec<_> = all.iter().take(4).map(button).collect();
                    buttons.push(vec![Button::new("No folder", "project:", Look::Plain)]);
                    ("Which folder should this chat work in?", buttons)
                };
                self.reply(bot, &place, press, words::say(said), &buttons).await;
            }
            "help" => {
                self.reply(bot, &place, press, words::help(bot.service, topics), &[]).await;
            }
            _ => {
                let said = format!("I do not know /{name}. /help shows what I know.");
                self.reply(bot, &place, press, words::say(said), &[]).await;
            }
        }
        Ok(None)
    }

    /// Opens a new chat. What follows the command, or comes with it, is its first question.
    async fn new_chat(&self, bot: &Bot, letter: Waiting, text: String) -> Result<Option<Waiting>> {
        let Waiting { id, place, what, sent, came, .. } = letter;
        let What::Words { files, group, press, .. } = what else { return Ok(None) };
        let press = press.as_deref();
        let asks = !text.is_empty() || !files.is_empty();
        let title = title_of(&text);
        let topic = match &bot.line {
            Line::Telegram(line) if bot.now().topics => {
                let name = if text.is_empty() { "New chat" } else { &title };
                line.open_topic(&place.chat, name).await.inspect_err(|t| tracing::info!("no new topic: {t}")).ok()
            }
            _ => None,
        };
        let there = topic.clone().unwrap_or_else(|| place.clone());
        self.settle(bot, &there, id)?;
        self.go_on_with(bot, &there, None)?;
        bot.now()
            .fresh
            .insert(there.clone(), Fresh { unnamed: topic.is_some() && text.is_empty(), ..Default::default() });
        let said = match (&topic, asks) {
            (Some(topic), _) => {
                let to = format!("https://t.me/{}/{}", bot.handle, topic.topic.unwrap_or(0));
                let link = Span::Link { to, inside: vec![Span::Text(if asks { title } else { "New chat".into() })] };
                vec![Block::Words(vec![Span::Text("Here it is: ".into()), link])]
            }
            // Discord shows only the name of the command, so the question has to be said again.
            (None, true) if press.is_some() => vec![Block::Quote(vec![bots::text::words(&text)])],
            (None, true) => vec![],
            (None, false) => words::say("A new chat. What do you want to know?"),
        };
        if !said.is_empty() {
            self.reply(bot, &place, press, said, &[]).await;
        }
        if topic.is_some() && !asks {
            bot.say(&there, words::say("What do you want to know?"), &[], true).await;
        }
        if !asks {
            self.done(bot, &[id])?;
            return Ok(None);
        }
        let what = What::Words { text, files, group, press: None };
        self.desk.db.write(|tx| {
            tx.execute(
                "UPDATE bot_letters SET place = ?3, what_json = ?4, conversation_id = NULL WHERE service = ?1 AND id = ?2",
                params![bot.service.as_str(), id, there.to_string(), serde_json::to_string(&what)?],
            )?;
            Ok(())
        })?;
        Ok(Some(Waiting { id, place: there, what, sent, came, conversation: None }))
    }

    fn list(&self, bot: &Bot, place: &Place, topics: bool) -> Result<(Vec<Block>, Vec<Vec<Button>>)> {
        let all = self.chats_of(bot, 10)?;
        if all.is_empty() {
            return Ok((words::say("There are none yet. Write something, and the first one begins."), vec![]));
        }
        let now = self.current(bot, place)?;
        let (mut items, mut buttons) = (Vec::new(), Vec::new());
        for (id, title, at) in all {
            if let Some(topic) = at.topic.filter(|_| topics) {
                let to = format!("https://t.me/{}/{topic}", bot.handle);
                let link = Span::Link { to, inside: vec![Span::Text(title)] };
                items.push(Item { done: None, inside: vec![Block::Words(vec![link])] });
            } else if now.as_deref() != Some(&id) && buttons.len() < 5 {
                let title: String = title.chars().take(60).collect();
                buttons.push(vec![Button::new(title, format!("open:{id}"), Look::Plain)]);
            }
        }
        let mut out = words::say("Your chats here. All of them are in the app too.");
        if !items.is_empty() {
            out.push(Block::List { from: None, items });
        }
        if !buttons.is_empty() {
            out.extend(words::say("With which one do you want to go on?"));
        }
        Ok((out, buttons))
    }

    fn mode_at(&self, bot: &Bot, place: &Place) -> Result<Mode> {
        if let Some(id) = self.current(bot, place)? {
            return Ok(self.desk.chats.get(&id)?.mode);
        }
        let chosen = bot.now().fresh.get(place).and_then(|f| f.mode);
        Ok(chosen.unwrap_or_else(|| self.usual_mode()))
    }

    fn usual_mode(&self) -> Mode {
        let settings = self.desk.settings.get();
        settings.away.mode.unwrap_or(settings.look.start_mode)
    }

    // Buttons ------------------------------------------------------------------------------------

    async fn react(self: &Arc<Self>, bot: &Arc<Bot>, letter: Waiting) {
        let (id, place) = (letter.id, letter.place);
        match letter.what {
            What::Pressed { button, message, press } => {
                if let Line::Discord(line) = &bot.line
                    && let Err(t) = line.pressed(&press).await
                {
                    tracing::info!("a button was not answered in time: {t}");
                }
                let said = self.pressed(bot, id, &place, &button, message).await.err().map(|e| e.to_string());
                let said = said.unwrap_or_default();
                match &bot.line {
                    Line::Telegram(line) => {
                        if let Err(t) = line.pressed(&press, &said).await {
                            tracing::info!("a button was not answered in time: {t}");
                        }
                    }
                    Line::Discord(_) if !said.is_empty() => {
                        bot.say(&place, words::say(said), &[], true).await;
                    }
                    Line::Discord(_) => {}
                }
            }
            What::Stopped { draft } => {
                let run = bot.now().drafts.get(&draft).cloned();
                if let Some(run) = run
                    && let Err(e) = self.runs.stop(&run)
                {
                    tracing::warn!("a run could not be stopped: {e}");
                }
            }
            What::Topic { name, unnamed } => {
                let title = Some(name).filter(|n| !unnamed && !n.trim().is_empty());
                bot.now().fresh.insert(place, Fresh { title, unnamed, ..Default::default() });
            }
            What::Other => {
                bot.say(&place, words::say("I can read words, pictures and files, but not this."), &[], true).await;
            }
            What::Words { .. } => {}
        }
    }

    async fn pressed(
        self: &Arc<Self>,
        bot: &Arc<Bot>,
        letter: i64,
        place: &Place,
        button: &str,
        message: i64,
    ) -> Result<()> {
        let (what, id) = button.split_once(':').unwrap_or((button, ""));
        let gone = || Error::other("This is no longer there.");
        let said = match what {
            "yes" | "no" => {
                let (approval, all) = self.desk.approvals.from_afar(id).map_err(|_| gone())?;
                let run = approval.question.run_id.as_deref().unwrap_or("");
                self.place_of(bot, run)?.ok_or_else(gone)?;
                // A yes only counts for what could be read there.
                let may = approval.state != "pending" || words::question(&approval, all).1;
                if what == "yes" && !may {
                    return Err(Error::other("This one needs your yes in the app itself."));
                }
                return self.desk.approvals.resolve_from_afar(id, what == "yes");
            }
            "stop" => {
                self.place_of(bot, id)?.ok_or_else(gone)?;
                return self.runs.stop(id);
            }
            "go" => return self.go_on(bot, id),
            "open" => {
                let all = self.chats_of(bot, 1_000)?;
                let chat = all.into_iter().find(|c| c.0 == id).ok_or_else(gone)?;
                self.settle(bot, place, letter)?;
                self.go_on_with(bot, place, Some(id))?;
                format!("You are in \"{}\" again. Just write on.", chat.1)
            }
            "mode" => {
                let mode: Mode = id.parse().map_err(|_| gone())?;
                match self.current(bot, place)? {
                    Some(chat) => {
                        self.desk.chats.change(&chat, &ConversationInput { mode: Some(mode), ..Default::default() })?;
                        self.desk.hub.changed("conversations");
                    }
                    None => bot.now().fresh.entry(place.clone()).or_default().mode = Some(mode),
                }
                format!("From now on this chat works as {}.", mode_name(mode))
            }
            "project" => {
                let all = self.open_projects()?;
                let project = all.into_iter().find(|p| p.0 == id);
                if project.is_none() && !id.is_empty() {
                    return Err(Error::other("This project is not open to bots any more."));
                }
                match self.current(bot, place)? {
                    Some(chat) => {
                        let input = ConversationInput { project_id: Some(id.into()), ..Default::default() };
                        self.desk.chats.change(&chat, &input)?;
                        self.desk.hub.changed("conversations");
                    }
                    None => {
                        let project = project.as_ref().map(|p| p.0.clone());
                        bot.now().fresh.entry(place.clone()).or_default().project = project;
                    }
                }
                match project {
                    Some((_, name)) => format!("This chat works in {name} now."),
                    None => "This chat works without a folder now.".into(),
                }
            }
            _ => return Err(gone()),
        };
        // The list is not needed any more, and nobody presses it twice.
        if let Err(t) = bot.line.edit(place, message, &words::say(&said)).await {
            tracing::info!("a message could not be changed: {t}");
        }
        Ok(())
    }

    /// Where the answer of a run goes, if it was asked for through this bot.
    pub(super) fn place_of(&self, bot: &Bot, run: &str) -> Result<Option<Place>> {
        let sql = "SELECT place FROM bot_answers WHERE run_id = ?1 AND service = ?2";
        let place: Option<String> =
            self.desk.db.read(|c| optional(c.query_row(sql, [run, bot.service.as_str()], |r| r.get(0))))?;
        Ok(place.and_then(|p| p.parse().ok()))
    }

    /// Ends what is written in a chat, and what waits there for its allowance. False: there was nothing.
    fn stop_all(&self, conversation: &str) -> Result<bool> {
        let open = RunFilter { conversation_id: Some(conversation.into()), open: true, ..Default::default() };
        let all = self.runs.list(&open)?;
        for run in &all {
            self.runs.stop(&run.id)?;
        }
        Ok(!all.is_empty())
    }

    /// Carries on with something that was interrupted, or tries it again.
    fn go_on(self: &Arc<Self>, bot: &Arc<Bot>, id: &str) -> Result<()> {
        let place = self.place_of(bot, id)?.ok_or_else(|| Error::other("This is no longer there."))?;
        let run = self.runs.get(id)?;
        if let Some(why) = self.closed(bot.service, run.project_id.as_deref(), run.conversation_id.as_deref()) {
            return Err(Error::other(why));
        }
        let next = self.desk.hub.watch(None).next;
        let sql = "UPDATE bot_answers SET open = ?2 WHERE run_id = ?1 AND open <> ?2";
        let set = |open: bool| self.desk.db.write(|tx| Ok(tx.execute(sql, params![id, open])? > 0));
        // Somebody follows it already if it only waits for its allowance.
        let new = set(true)?;
        if let Err(e) = self.runs.resume(id) {
            if new {
                set(false)?;
            }
            return Err(e);
        }
        if new {
            self.follow(bot, id, place, next);
        }
        Ok(())
    }

    // Asking -------------------------------------------------------------------------------------

    /// Asks a question that came in one or several letters.
    async fn put(self: Arc<Self>, bot: Arc<Bot>, place: Place, conversation: String, all: Vec<Waiting>) {
        let ids: Vec<i64> = all.iter().map(|l| l.id).collect();
        let asked = self.ask(&bot, &place, &conversation, &all).await;
        let mut said = None;
        if let Err(not) = asked {
            let after = match not {
                Not::Yet(files) => {
                    // Asked again as soon as there is room. What was fetched is fetched once more then.
                    files.iter().for_each(|f| drop(self.desk.shelf.remove(f)));
                    Ok(())
                }
                Not::Ever(why) => {
                    said = Some(why);
                    self.done(&bot, &ids)
                }
            };
            if let Err(e) = after.and_then(|()| self.tidy(&conversation)) {
                tracing::error!("a letter that was worked off could not be taken away: {e}");
            }
        }
        {
            let mut now = bot.now();
            now.busy.remove(&conversation);
            now.told.retain(|id| !ids.contains(id));
        }
        bot.news.notify_one();
        if let Some(said) = said {
            bot.say(&place, words::say(said), &[], false).await;
        }
    }

    async fn ask(
        self: &Arc<Self>,
        bot: &Arc<Bot>,
        place: &Place,
        conversation: &str,
        all: &[Waiting],
    ) -> std::result::Result<(), Not> {
        let desk = &self.desk;
        let (mut texts, mut files): (Vec<&str>, Vec<&File>) = Default::default();
        for letter in all {
            if let What::Words { text, files: more, .. } = &letter.what {
                texts.extend(Some(text.as_str()).filter(|t| !t.is_empty()));
                files.extend(more);
            }
        }
        let project = desk.chats.get(conversation)?.project_id;
        if let Some(why) = self.closed(bot.service, project.as_deref(), Some(conversation)) {
            return Err(Not::Ever(why));
        }
        let mut kept = Vec::new();
        for file in files {
            let bytes = match bot.line.fetch(file, FETCHES as usize).await {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Err(Not::Ever(words::no_file(bot.service, &file.name, None))),
                Err(t) => return Err(Not::Ever(words::no_file(bot.service, &file.name, Some(&t)))),
            };
            kept.push(desk.shelf.add(&Owner::default(), &file.name, &kind_of(&file.name, &file.mime), &bytes)?.id);
        }
        let ids: Vec<i64> = all.iter().map(|l| l.id).collect();
        if self.begin(bot, &ids, true)? < ids.len() {
            // It was stopped in the meantime, or the bot was taken away.
            return Err(Not::Yet(kept));
        }
        // It may have changed while the files were fetched.
        let chat = desk.chats.get(conversation)?;
        if chat.archived {
            // Who writes in it wants to find it in the app.
            desk.chats.change(&chat.id, &ConversationInput { archived: Some(false), ..Default::default() })?;
        }
        let first = desk.chats.messages(&chat.id, None, 1)?.is_empty();
        // From before the question on, so that nothing of the answer is missed.
        let next = desk.hub.watch(None).next;
        let options =
            Options { route_id: chat.route_id.clone(), through: bot.service.as_str().into(), ..Default::default() };
        let ask = Ask {
            conversation_id: Some(chat.id.clone()),
            text: texts.join("\n\n"),
            files: kept.clone(),
            options,
            ..Default::default()
        };
        let run = match self.runs.ask(&ask) {
            Ok(run) => run,
            Err(_) if self.at_work(&chat.id)?.is_some() => {
                self.begin(bot, &ids, false)?;
                return Err(Not::Yet(kept));
            }
            Err(e) => return Err(e.into()),
        };
        desk.db.write(|tx| {
            tx.execute(
                "INSERT INTO bot_answers(run_id, service, place, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![run.id, bot.service.as_str(), place.to_string(), desk.clock.now()],
            )?;
            for id in &ids {
                tx.execute(
                    "DELETE FROM bot_letters WHERE service = ?1 AND id = ?2",
                    params![bot.service.as_str(), id],
                )?;
            }
            Ok(())
        })?;
        self.follow(bot, &run.id, place.clone(), next);
        let unnamed = first && bot.now().fresh.get_mut(place).is_some_and(|f| std::mem::take(&mut f.unnamed));
        if let (Line::Telegram(line), true) = (&bot.line, unnamed) {
            let title = desk.chats.get(&chat.id)?.title;
            if let Err(t) = line.name_topic(place, &title).await {
                tracing::info!("a topic kept its name: {t}");
            }
        }
        Ok(())
    }

    /// Returns how many of them are still there.
    fn begin(&self, bot: &Bot, ids: &[i64], begun: bool) -> Result<usize> {
        self.desk.db.write(|tx| {
            let mut n = 0;
            for id in ids {
                n += tx.execute(
                    "UPDATE bot_letters SET begun = ?3 WHERE service = ?1 AND id = ?2",
                    params![bot.service.as_str(), id, begun],
                )?;
            }
            Ok(n)
        })
    }
}

pub(super) fn closed(service: Service) -> String {
    format!(
        "This chat belongs to a project that is not open to {}. In the app, under On the go, you choose which ones are. /new starts a chat without it.",
        service.name()
    )
}

fn mode_name(mode: Mode) -> &'static str {
    words::MODES.iter().find(|m| m.0 == mode).map_or("", |m| m.1)
}
