//! The ways to answer: one agent, a planned team, or several independent opinions.

use crate::agent::{Anew, Brief, Diary, Limits, Pick, Whole, stopped};
use crate::approvals::Question;
use crate::brain::Note;
use crate::card::Folded;
use crate::chats::{Origin, Stored};
use crate::context::{Attachments, Frame, OLD_FILE, weight};
use crate::crew::{Crew, Exact, Form, NoDiary, output, own, waits};
use crate::films;
use crate::gateway::Answer;
use crate::halfway::{is_answer, left_open, settled};
use crate::helpers::{problems, report, review_form};
use crate::library::overview;
use crate::merge::Merge;
use crate::priors::rewrites;
use crate::router::Job;
use crate::runs::Options;
use crate::skills::{CALLED, KIT, USE, all_called};
use crate::tasks::{NewTask, Plan, Step, Task, TaskOutput, TaskSpec};
use crate::toolbox::Offer;
use crate::warm::Read;
use domain::chat::{ChatRequest, Message, Part, Role, ToolCall, ToolSpec};
use domain::cost::CostClass;
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::route::ModelRoute;
use domain::task::{Complexity, ExecutionStatus, Mode, RunStatus, TaskKind, TaskStatus};
use domain::tokens::estimate_text;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::task::JoinSet;
use tools::copy::{Difference, Kind, Snapshot};
use tools::permission::PermissionMode;
use tools::{Workspace, middle_cut};

/// How a run came to its end.
#[derive(Debug, Clone)]
pub struct Ending {
    pub status: RunStatus,
    pub result: Value,
}

/// Writes the steps of an agent into the conversation, where the user sees them.
struct ChatDiary<'a> {
    crew: &'a Crew,
    /// What a model with a good memory is about to read. None: nobody goes on from there.
    read: Mutex<Option<Read>>,
    /// What the instructions say when the conversation has to be told anew.
    begins: Begins,
    /// The newest message of the conversation as it is stored.
    newest: Mutex<Option<String>>,
    /// There was no room for some of the earlier messages.
    left_out: AtomicBool,
}

impl<'a> ChatDiary<'a> {
    fn new(crew: &'a Crew) -> Self {
        let (read, newest) = (Mutex::default(), Mutex::default());
        Self { crew, read, begins: Begins::default(), newest, left_out: AtomicBool::new(false) }
    }
}

/// What the instructions of a conversation say besides what is the same for every question.
#[derive(Default)]
struct Begins {
    tools: bool,
    /// The tool that reads skills is among them.
    skills: bool,
    notes: Vec<Note>,
    folder: String,
    /// Places in the project that fit the question. They stand under it.
    hint: String,
}

impl Diary for ChatDiary<'_> {
    fn note(&self, message: &Message, answer: Option<&Answer>) -> store::Result<()> {
        let crew = self.crew;
        let Some(conversation) = &crew.conversation_id else { return Ok(()) };
        let origin = Origin {
            run_id: Some(crew.run_id.clone()),
            route_id: answer.map(|a| a.route.id.clone()),
            route_label: answer.map(|a| format!("{} at {}", a.route.name, a.route.provider_name)),
            usage: answer.map(|a| a.response.usage),
            partial: answer.is_some_and(|a| a.cut.is_some()),
            simulated: answer.is_some_and(|a| a.route.simulated),
        };
        let stored = crew.desk.chats.add(conversation, message, &origin)?;
        *self.newest.lock().unwrap_or_else(|e| e.into_inner()) = Some(stored.id.clone());
        if let Some(a) = answer {
            crew.tell(None, RunEvent::MessageCompleted { message_id: stored.id, finish: a.response.finish });
        }
        Ok(())
    }
    fn fold(&self, folded: &Folded) -> store::Result<()> {
        // The agent that talks with the user has no task, so its place among the notes has no name.
        self.crew.tasks.checkpoint(&self.crew.run_id, "", &json!({ "folded": folded }))
    }
    fn read(&self, b: &Brief, offers: &[Offer], turn: Vec<Message>, route: &ModelRoute) {
        let read = self.read.lock().unwrap_or_else(|e| e.into_inner());
        let Some(read) = read.as_ref().filter(|_| route.class == CostClass::OwnComputer) else { return };
        self.crew.desk.warm.keep(Read {
            route_id: route.id.clone(),
            keeps: !rewrites(&route.family),
            at: self.crew.desk.clock.now(),
            tools: offers.iter().map(Offer::spec).collect(),
            pick: b.pick.clone().unwrap_or_default(),
            before: b.before.clone(),
            turn,
            newest: self.newest.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            ..read.clone()
        });
    }
    fn anew(&self, room: u32, summary: Option<(&str, i64)>) -> store::Result<Option<Anew>> {
        if let (Some((text, upto)), Some(id)) = (summary, &self.crew.conversation_id) {
            self.crew.desk.chats.set_summary(id, text, upto)?;
        }
        let new = self.crew.tell_from_the_start(&self.begins, room)?;
        self.left_out.store(new.left_out.is_some(), Ordering::Relaxed);
        let Read { system, before, asked, left_out, .. } = new.clone();
        if let Some(read) = self.read.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let old = std::mem::take(read);
            let (run_id, conversation_id) = (old.run_id, old.conversation_id);
            *read = Read { run_id, conversation_id, count: old.count, upto: old.upto, ..new };
        }
        Ok(Some(Anew { system, before, asked, left_out }))
    }
}

/// Tasks that put right what a check has found.
const REPAIR: &str = "repair-";
/// Everything the user attached goes along up to this many characters of each file.
const FILE: usize = 60_000;

/// What the agents did to the files, for a check and for the final answer.
#[derive(Default)]
struct Evidence {
    files: Vec<Value>,
    text: String,
    tests: Option<bool>,
}

/// The conversation as it is stored right now.
struct SoFar {
    all: Vec<Stored>,
    /// The question of this run, and everything that came of it.
    mine: Vec<Message>,
    /// The route that wrote the last of it.
    wrote: Option<String>,
}

impl Crew {
    fn messages(&self) -> Result<Vec<Message>, ProviderError> {
        Ok(self.so_far()?.mine)
    }

    /// The messages of this run, and which model wrote the last of them.
    fn so_far(&self) -> Result<SoFar, ProviderError> {
        let goal = || vec![Message::user(&self.goal)];
        let Some(id) = &self.conversation_id else {
            return Ok(SoFar { all: vec![], mine: goal(), wrote: None });
        };
        let all = self.desk.chats.messages(id, None, usize::MAX >> 1).map_err(own)?;
        let mine: Vec<&Stored> = all.iter().filter(|m| m.run_id.as_ref() == Some(&self.run_id)).collect();
        let wrote = mine.iter().rev().find_map(|m| m.route_id.clone());
        let mut mine: Vec<Message> = mine.into_iter().map(|m| m.message.clone()).collect();
        let undone = self.desk.toolbox.undone(id).map_err(own)?;
        let gone = undone.iter().filter(|(run, _)| *run == self.run_id).map(|(_, call)| call.as_str());
        self.desk.taken_back(&mut mine, &mut gone.collect());
        let mine = if mine.is_empty() { goal() } else { mine };
        Ok(SoFar { all, mine, wrote })
    }

    /// What was said before this question. None if others were answered after it, because then that is not all of it.
    fn earlier<'a>(&self, all: &'a [Stored]) -> Option<&'a [Stored]> {
        let mine = |m: &Stored| m.run_id.as_ref() == Some(&self.run_id);
        let start = all.iter().position(mine).unwrap_or(all.len());
        all[start..].iter().all(mine).then_some(&all[..start])
    }

    /// The first steps of the agent that talks with the user, if they were put away before the app was closed.
    fn folded(&self, steps: usize) -> Result<Folded, ProviderError> {
        let kept = self.tasks.last_checkpoint(&self.run_id, "").map_err(own)?;
        let folded: Option<Folded> = kept.and_then(|k| serde_json::from_value(k["folded"].clone()).ok());
        // The user may have gone back to a step before that.
        Ok(folded.filter(|f| f.upto <= steps).unwrap_or_default())
    }

    fn sums(&self, more: Value) -> Value {
        let (requests, tokens) = self.control.so_far();
        let mut out = json!({ "requests": requests, "tokens": tokens });
        if let (Some(out), Some(more)) = (out.as_object_mut(), more.as_object()) {
            out.extend(more.clone());
        }
        out
    }

    // One agent ----------------------------------------------------------------------------------

    pub async fn solo(self: &Arc<Self>, options: &Options) -> Result<Ending, ProviderError> {
        let desk = &self.desk;
        let settings = desk.settings.get();
        let words = desk.words();
        let SoFar { all, mine: raw, wrote } = self.so_far()?;
        let goes_on = settings.agents.keep_going && left_open(&raw).is_some();
        if raw.last().is_some_and(is_answer) && !goes_on || settled(&raw).is_some() {
            // The app was closed between the last word and the note that it was the last.
            return Ok(Ending { status: RunStatus::Completed, result: self.sums(json!({})) });
        }
        let questions: Vec<&Message> = raw.iter().filter(|m| m.role == Role::User).collect();
        let text = questions.iter().map(|m| m.text()).collect::<Vec<_>>().join("\n");
        // First of all, because a private note decides who may read any of this.
        let notes = self.notes(&text, true).await?;
        let has = |test: fn(&Part) -> bool| questions.iter().flat_map(|m| &m.parts).any(test);
        let pictures = has(|p| matches!(p, Part::Image { .. }));
        let asked = ChatRequest { messages: raw.iter().take(1).cloned().collect(), ..Default::default() };
        let guess = Job::of(&asked, self.mode);
        // Whoever did the last step before the app was closed goes on, if it can.
        // A model the user picks may cost what they allow. That holds for what they ask themselves, and not for what starts
        // by itself: there the model they picked is used only as long as it is free.
        let pinned = options.route_id.clone().filter(|_| !self.planned);
        let mut job = Job { pinned, stay: wrote, ..self.job(guess.kind, guess.complexity) };
        if options.harder {
            job.complexity = Complexity::High;
            job.exclude.extend(options.not_again.iter().cloned());
        }

        let mut scope = self.scope(None, self.control.cancel.clone());
        // Files of earlier questions go along in short, so they can be read on in as well.
        scope.helpers.extend(Attachments::of(desk, all.iter().map(|m| &m.message), OLD_FILE));
        let mut offers = if options.no_tools { vec![] } else { desk.toolbox.offers(&scope) };
        let conversation = self.conversation_id.as_ref().map(|id| desk.chats.get(id)).transpose().map_err(own)?;
        let mut opened = self.groups_in_use(&[]).map_err(own)?;
        if self.skills.called {
            opened.insert(KIT.into());
        }
        let mut pick = Pick { text: text.clone(), mode: self.mode, opened };
        let summary = conversation.as_ref().map_or("", |c| c.summary.as_str());
        let chosen =
            |offers: &[Offer], pick: &Pick| words.kits.choose(offers.to_vec(), &pick.text, pick.mode, &pick.opened);
        let reads = |offers: &[Offer], pick: &Pick| chosen(offers, pick).iter().any(|o| o.name == USE);
        let bare = |offers: &[Offer], pick: &Pick| {
            let (tools, skills) = (!offers.is_empty(), reads(offers, pick));
            self.instructions(summary, &Begins { tools, skills, ..Default::default() })
        };
        let earlier = self.earlier(&all).filter(|_| settings.context.read_once);
        let known = |offers: &[Offer], pick: &mut Pick| match earlier {
            Some(e) => {
                let bare = bare(offers, pick);
                self.read_before(e, &raw, &bare, offers, pick, &job).map_err(own)
            }
            None => Ok(None),
        };
        let mut before = known(&offers, &mut pick)?;
        let wants = !chosen(&offers, &pick).is_empty();
        let mut room = desk.router.room(&job, wants, pictures).map_err(own)?;
        if room.is_none() && wants {
            room = desk.router.room(&job, false, pictures).map_err(own)?;
            if room.is_some() {
                offers.clear();
                before = known(&offers, &mut pick)?;
                if self.workspace.is_some() {
                    let why = if job.pinned.is_some() {
                        "The model you chose cannot use tools"
                    } else {
                        "No free model that can use tools is available right now"
                    };
                    self.warn(
                        "no_tools",
                        &format!("{why}, so this answer is written without opening or changing files."),
                    );
                }
            }
        }
        let tools = !offers.is_empty();
        let project = self.project.as_deref();
        let hits = match (project, &self.workspace) {
            (Some(p), Some(w)) if self.mode != Mode::Instant => desk.look_up(p, w, &text, &self.control.cancel).await,
            _ => vec![],
        };
        let called = all_called(raw.iter());
        let mut turn = desk.unpack(raw, usize::MAX, FILE);
        let folder = self.workspace.as_ref().map(overview).unwrap_or_default();
        let film = self.conversation_id.as_ref().filter(|_| tools).map(|id| desk.film_note(id)).transpose();
        let film = film.unwrap_or_else(|e| {
            tracing::warn!("a question goes without a word about its video: {}", e.message);
            None
        });
        let hint = film.unwrap_or_default() + &desk.hints(&hits, tools);
        let begins = Begins { tools, skills: reads(&offers, &pick), notes, folder, hint };
        let budget = self.fill(room);
        if let Some(read) = &before {
            job.stay.get_or_insert_with(|| read.route_id.clone());
        }
        let left = budget.saturating_sub(weight(&turn) + estimate_text(&begins.hint));
        let (mut read, goes_on) = match before {
            // This very question, before the work on it was interrupted.
            Some(read) if read.run_id == self.run_id => (read, true),
            Some(mut read) => {
                if let Some((from, since)) = read.again.take() {
                    // It reads this once more in any case, and in short it is less.
                    read.back_to(from);
                    let upto = conversation.as_ref().map_or(0, |c| c.summary_upto);
                    let since = since.into_iter().filter(|m| m.n > upto).collect();
                    let all = left.saturating_sub(estimate_text(&read.system)).min(settings.context.summarize_above);
                    let short = desk.told(since, called, if from > 0 { left } else { all }).map_err(own)?;
                    read.before.extend(short.messages);
                    read.left_out = read.left_out.filter(|_| from > 0).max(short.left_out);
                }
                (read.go_on(&begins.notes, &begins.folder, begins.hint.clone(), &words.texts), true)
            }
            None => (self.tell_from_the_start(&begins, left).map_err(own)?, false),
        };
        let whole = goes_on.then(|| Whole { by: read.route_id.clone(), parts: read.asked.len() });
        if let Some(first) = turn.first_mut() {
            first.parts.extend(read.asked.iter().cloned());
        }
        let usual = self.limits();
        let limits = match self.mode {
            Mode::Instant => {
                Limits { model_calls: usual.model_calls.min(4), tool_calls: usual.tool_calls.min(4), ..usual }
            }
            Mode::Coding => Limits {
                model_calls: usual.model_calls * 2,
                tool_calls: usual.tool_calls * 2,
                minutes: usual.minutes * 2,
            },
            _ => usual,
        };
        let folded = self.folded(turn.len())?;
        let (system, before) = (read.system.clone(), std::mem::take(&mut read.before));
        read.run_id.clone_from(&self.run_id);
        read.conversation_id = self.conversation_id.clone().unwrap_or_default();
        read.count = earlier.map_or(0, <[_]>::len);
        read.upto = earlier.and_then(|e| e.last()).map(|m| m.id.clone());
        let diary = ChatDiary {
            crew: self,
            begins,
            newest: Mutex::new(all.last().map(|m| m.id.clone())),
            left_out: AtomicBool::new(read.left_out.is_some()),
            // What another program asks comes with a conversation of its own every time.
            read: Mutex::new((earlier.is_some() && !self.alone).then_some(read)),
        };
        let brief = Brief {
            system,
            before,
            whole,
            turn,
            scope,
            job: job.clone(),
            purpose: "chat".into(),
            quiet: false,
            offers,
            pick: Some(pick),
            limits,
            room: budget,
            wait: self.wait,
            effort: self.effort.clone(),
            delivered: None,
            folded,
        };
        let done = self.agent(&diary).work(brief).await?;
        if done.cut.as_ref().is_some_and(|e| e.kind == ErrorKind::Cancelled) {
            return Err(stopped());
        }
        let left_out = diary.left_out.into_inner();
        // A model that goes on from what it has read sums it up itself, as soon as there is no more room.
        let itself = |id: &String| desk.warm.of(id).is_some_and(|r| r.run_id == self.run_id);
        if let Some(id) = self.conversation_id.clone().filter(|id| left_out || !itself(id)) {
            let desk = desk.clone();
            tokio::spawn(async move {
                if let Err(e) = desk.summarize(&id, &job, left_out).await {
                    tracing::warn!("a conversation could not be summed up: {e}");
                }
            });
        }
        let files = desk.toolbox.changed_files(&self.run_id, None).map_err(own)?;
        let unfinished = done.limited.is_some() || done.cut.is_some();
        let status = if unfinished { RunStatus::PartiallyCompleted } else { RunStatus::Completed };
        let changed: Vec<Value> = files.iter().map(|f| json!({ "path": f })).collect();
        let note = done.limited.map(|why| format!("It stopped at {why}.")).or(done.cut.map(|e| e.message));
        Ok(Ending { status, result: self.sums(json!({ "changed": changed, "note": note })) })
    }

    fn instructions(&self, summary: &str, b: &Begins) -> String {
        let (notes, overview) = (b.notes.as_slice(), Some(b.folder.as_str()));
        let skills = if b.skills { self.skills.words() } else { "" };
        self.desk.system(&Frame { skills, notes, summary, overview, ..self.frame(b.tools, "") })
    }

    /// The conversation as somebody gets it who has read nothing of it yet. `room`: for the instructions and what was said
    /// before the question.
    fn tell_from_the_start(&self, b: &Begins, room: u32) -> store::Result<Read> {
        let desk = &self.desk;
        let conversation = self.conversation_id.as_ref().map(|id| desk.chats.get(id)).transpose()?;
        let summary = conversation.as_ref().map_or("", |c| c.summary.as_str());
        let mut read = Read {
            system: self.instructions(summary, b),
            bare: self.instructions(summary, &Begins { tools: b.tools, skills: b.skills, ..Default::default() }),
            overview: b.folder.clone(),
            notes: b.notes.clone(),
            asked: Some(b.hint.clone()).filter(|h| !h.is_empty()).map(|text| Part::Text { text }).into_iter().collect(),
            ..Default::default()
        };
        if let Some(c) = &conversation {
            let left = room.saturating_sub(estimate_text(&read.system));
            let past = desk.past(c, &self.run_id, left.min(desk.settings.get().context.summarize_above))?;
            (read.before, read.left_out) = (past.messages, past.left_out);
            read.undone = desk.toolbox.undone(&c.id)?;
        }
        Ok(read)
    }

    /// Groups of tools the last answers used, so that "yes, do it" still finds them, and those the user wants to be there in
    /// any case. `there`: tools that go along anyway, for which no group has to be opened.
    pub fn groups_in_use(&self, there: &[ToolSpec]) -> store::Result<BTreeSet<String>> {
        let desk = &self.desk;
        let always = desk.servers.always(self.project.as_ref().map(|p| p.id.as_str()));
        let mut out: BTreeSet<String> = always.into_iter().collect();
        let Some(id) = self.conversation_id.as_ref().filter(|_| self.mode != Mode::Instant) else { return Ok(out) };
        let last = desk.chats.messages(id, None, 40)?;
        let calls = last.iter().flat_map(|m| &m.message.tool_calls).map(|c| c.name.as_str());
        // Whoever switched the administrator rights on wants them used.
        let rights = desk.admin.is_on(id).then_some(tools::admin::NAME);
        // And whoever has a video open beside the chat speaks about that.
        let film = desk.films.of_conversation(id).ok().flatten().map(|_| films::EDIT);
        let used = calls.chain(rights).chain(film).filter(|name| there.iter().all(|t| t.name != *name));
        let used: BTreeSet<&str> = used.collect();
        let kits = &desk.words().kits.kits;
        out.extend(kits.iter().filter(|k| k.tools.iter().any(|t| used.contains(t.as_str()))).map(|k| k.id.clone()));
        out.extend(desk.servers.in_use(&used));
        Ok(out)
    }

    // Several opinions ----------------------------------------------------------------------------

    pub async fn consensus(self: &Arc<Self>) -> Result<Ending, ProviderError> {
        let desk = &self.desk;
        let raw = self.messages()?;
        let question = desk.unpack(raw.iter().take(1).cloned().collect(), usize::MAX, FILE);
        let conversation = self.conversation_id.as_ref().map(|id| desk.chats.get(id)).transpose().map_err(own)?;
        let before = match &conversation {
            Some(c) => desk.past(c, &self.run_id, 12_000).map_err(own)?.messages,
            None => vec![],
        };
        let request = ChatRequest { messages: question.clone(), ..Default::default() };
        let notes = self.notes(&question.first().map(Message::text).unwrap_or_default(), true).await?;
        let kind = Job::of(&request, self.mode).kind;
        let job = self.job(if kind == TaskKind::Chat { TaskKind::Reasoning } else { kind }, Complexity::High);
        let mut voices: Vec<Task> =
            self.tasks.of_run(&self.run_id).map_err(own)?.into_iter().filter(|t| t.key.starts_with("~voice")).collect();
        if voices.is_empty() {
            // The best route of each line of models, so that they do not all make the same mistake.
            let decision = desk.router.decide(&request, &job).map_err(own)?;
            if decision.candidates.is_empty() {
                return Err(decision.refusal(desk.clock.now()));
            }
            let mut lines: Vec<(String, String, String)> = Vec::new();
            for c in &decision.candidates {
                let r = &c.view.route;
                if !lines.iter().any(|l| l.0 == r.lineage) {
                    lines.push((r.lineage.clone(), r.id.clone(), r.name.clone()));
                }
            }
            lines.truncate(desk.settings.get().agents.voices as usize);
            if lines.len() < 2 {
                self.warn("one_voice", "Only one kind of model is free right now, so this is a single opinion. Connect another provider for a real comparison.");
            }
            let list: Vec<NewTask> = lines
                .iter()
                .enumerate()
                .map(|(i, (lineage, route, name))| NewTask {
                    key: format!("~voice{}", i + 1),
                    role: "voice".into(),
                    title: format!("Opinion of {name}"),
                    // Which line it speaks for, and where it would like to be asked.
                    objective: json!({ "lineage": lineage, "route": route }).to_string(),
                    depth: 1,
                    ..Default::default()
                })
                .collect();
            voices = self.tasks.add(&self.run_id, &list).map_err(own)?;
        }
        let about = |t: &Task| serde_json::from_str::<Value>(&t.objective).unwrap_or_default();
        let lines: Vec<String> =
            voices.iter().filter_map(|t| about(t)["lineage"].as_str().map(str::to_string)).collect();
        let mut set = JoinSet::new();
        for t in voices.iter().filter(|t| t.status != TaskStatus::Completed) {
            let mine = about(t);
            let line = mine["lineage"].as_str().unwrap_or("").to_string();
            let job = Job {
                stay: mine["route"].as_str().map(str::to_string),
                other_than: lines.iter().filter(|l| **l != line).cloned().collect(),
                ..job.clone()
            };
            let (crew, id) = (self.clone(), t.id.clone());
            let (notes, before, question) = (notes.clone(), before.clone(), question.clone());
            set.spawn(async move { crew.voice(&id, job, &notes, before, question).await });
        }
        let mut last = None;
        while let Some(result) = set.join_next().await {
            if let Ok(Err(e)) = result {
                if e.kind == ErrorKind::Cancelled {
                    return Err(e);
                }
                last = Some(e);
            }
        }
        let done: Vec<TaskOutput> = self
            .tasks
            .of_run(&self.run_id)
            .map_err(own)?
            .into_iter()
            .filter(|t| t.key.starts_with("~voice"))
            .filter_map(|t| t.output)
            .collect();
        let Some(first) = done.first() else { return Err(last.unwrap_or_else(stopped)) };
        let turn = if done.len() == 1 {
            question
        } else {
            let answers: Vec<String> = done
                .iter()
                .zip('A'..)
                .map(|(o, letter)| format!("### Answer {letter}\n{}", middle_cut(o.report.trim(), 16_000)))
                .collect();
            let asked = question.first().map(Message::text).unwrap_or_default();
            vec![Message::user(
                desk.words().texts.fill("judge", &[("question", &asked), ("answers", &answers.join("\n\n"))]),
            )]
        };
        if done.len() == 1 {
            // Nothing to compare: the one opinion is the answer.
            let id = self.conversation_id.clone().unwrap_or_default();
            let origin = Origin {
                run_id: Some(self.run_id.clone()),
                route_label: Some(first.route.clone()),
                ..Default::default()
            };
            let stored = desk.chats.add(&id, &Message::assistant(&first.report), &origin).map_err(own)?;
            self.tell(None, RunEvent::MessageCompleted { message_id: stored.id, finish: domain::chat::Finish::Stop });
        } else {
            self.speak(turn, &notes, before, TaskKind::Reasoning).await?;
        }
        let routes: Vec<&String> = done.iter().map(|o| &o.route).collect();
        let status =
            if done.len() < voices.len().min(2) { RunStatus::PartiallyCompleted } else { RunStatus::Completed };
        Ok(Ending { status, result: self.sums(json!({ "voices": routes })) })
    }

    async fn voice(
        self: Arc<Self>,
        id: &str,
        job: Job,
        notes: &[Note],
        before: Vec<Message>,
        turn: Vec<Message>,
    ) -> Result<(), ProviderError> {
        let desk = &self.desk;
        let task = self.tasks.get(id).map_err(own)?;
        self.tasks.set(id, TaskStatus::Running, None).map_err(own)?;
        let mut scope = self.scope(Some(&task), self.control.cancel.clone());
        // An opinion may look at anything and change nothing.
        let kits = ["look", "documents", "helpers"].map(String::from);
        let mut names = desk.words().kits.tools(&kits);
        names.push(USE.into());
        scope.only = Some(names);
        let mut offers = desk.toolbox.offers(&scope);
        let mut room = desk.router.room(&job, !offers.is_empty(), false).map_err(own)?;
        if room.is_none() {
            offers.clear();
            room = desk.router.room(&job, false, false).map_err(own)?;
        }
        let role = desk.words().texts.fill("voice", &[]);
        let brief = Brief {
            system: desk.system(&Frame {
                skills: self.skills.list(&offers),
                notes,
                ..self.frame(!offers.is_empty(), &role)
            }),
            whole: None,
            before,
            turn,
            scope,
            job,
            purpose: "opinion".into(),
            quiet: true,
            offers,
            pick: None,
            limits: Limits { model_calls: 6, tool_calls: 8, ..self.limits() },
            room: self.fill(room),
            wait: self.wait,
            effort: self.effort.clone(),
            delivered: None,
            folded: Folded::default(),
        };
        let result = self.agent(&NoDiary).work(brief).await;
        let (status, error) = match &result {
            Ok(_) => (TaskStatus::Completed, None),
            Err(e) if e.kind == ErrorKind::Cancelled => (TaskStatus::Cancelled, None),
            Err(e) if waits(e) => (TaskStatus::WaitingForQuota, Some(e.message.clone())),
            Err(e) => (TaskStatus::Failed, Some(e.message.clone())),
        };
        if let Ok(done) = &result {
            self.tasks.keep_output(id, &output(done.clone(), vec![])).map_err(own)?;
        }
        self.end_task(id, status, error.as_deref())?;
        result.map(|_| ())
    }

    /// Writes an answer into the conversation, without tools.
    async fn speak(
        self: &Arc<Self>,
        turn: Vec<Message>,
        notes: &[Note],
        before: Vec<Message>,
        kind: TaskKind,
    ) -> Result<(), ProviderError> {
        let desk = &self.desk;
        let job = self.job(kind, Complexity::High);
        let room = desk.router.room(&job, false, false).map_err(own)?;
        let diary = ChatDiary::new(self);
        let brief = Brief {
            system: desk.system(&Frame { workspace: None, notes, ..self.frame(false, "") }),
            before,
            whole: None,
            turn,
            scope: self.scope(None, self.control.cancel.clone()),
            job,
            purpose: "answer".into(),
            quiet: false,
            offers: vec![],
            pick: None,
            limits: Limits { model_calls: 5, ..self.limits() },
            room: self.fill(room),
            wait: self.wait,
            effort: self.effort.clone(),
            delivered: None,
            folded: Folded::default(),
        };
        let done = self.agent(&diary).work(brief).await?;
        match done.cut {
            Some(e) if e.kind == ErrorKind::Cancelled => Err(e),
            _ => Ok(()),
        }
    }

    // A planned team ------------------------------------------------------------------------------

    pub async fn deep(self: &Arc<Self>) -> Result<Ending, ProviderError> {
        let desk = &self.desk;
        let conversation = self.conversation_id.as_ref().map(|id| desk.chats.get(id)).transpose().map_err(own)?;
        let before = match &conversation {
            Some(c) => desk.past(c, &self.run_id, 8_000).map_err(own)?.messages,
            None => vec![],
        };
        let notes = self.notes(&self.goal, true).await?;
        let real = |t: &Task| !t.key.starts_with('~');
        if !self.tasks.of_run(&self.run_id).map_err(own)?.iter().any(real) {
            let plan = self.plan(&notes, &before).await?;
            if !self.agreed(&plan).await? {
                let text = "You did not want this plan, so nothing was started. Tell me what should be different.";
                return self.say(text, RunStatus::Completed);
            }
            self.start_tasks(&plan)?;
        }
        let tasks = self.tasks.of_run(&self.run_id).map_err(own)?;
        let writes = tasks.iter().any(|t| real(t) && t.spec.writes);
        let project_is = |mode| self.project.as_ref().is_some_and(|p| p.permission_mode == mode);
        let read_only = self.look_only || project_is(PermissionMode::ReadOnly);
        let (crew, snapshot) = if writes && !read_only { self.in_a_copy().await? } else { (self.clone(), None) };

        crew.schedule().await?;
        let done = |crew: &Crew| crew.tasks.of_run(&crew.run_id).map_err(own);
        if !done(&crew)?.iter().any(|t| real(t) && t.output.is_some()) {
            // Not one task came to anything, so there is nothing to tell about either.
            let why =
                done(&crew)?.into_iter().find_map(|t| t.error).unwrap_or_else(|| "No task could be finished.".into());
            return Err(ProviderError::new(ErrorKind::UnknownProviderError, why));
        }
        let most = desk.settings.get().agents.repairs;
        let mut evidence = crew.evidence(snapshot.as_ref()).await?;
        let mut faults: Vec<String> = vec![];
        let worth_checking = !evidence.files.is_empty() || done(&crew)?.iter().filter(|t| real(t)).count() > 1;
        for round in 1..=most + 1 {
            if !worth_checking {
                break;
            }
            faults = crew.check(&mut evidence).await?;
            let spent = self.control.nearly_spent(6, desk.clock.now());
            if faults.is_empty() || round > most || spent {
                break;
            }
            crew.repair(&faults)?;
            crew.schedule().await?;
            evidence = crew.evidence(snapshot.as_ref()).await?;
        }
        let applied = match &snapshot {
            Some(s) if !evidence.files.is_empty() => Some(self.merge(&crew, s, &mut evidence).await?),
            _ => None,
        };
        if snapshot.is_some() && applied != Some(false) {
            remove_copy(&desk.data, &self.run_id);
        }
        let tasks = done(&crew)?;
        let reports: Vec<String> = tasks.iter().filter(|t| real(t) && t.parent_task_id.is_none()).map(report).collect();
        if !faults.is_empty() {
            evidence
                .text
                .push_str(&format!("\n\nFaults that a check found and nobody has put right:\n{}", faults.join("\n")));
        }
        let text = desk.words().texts.fill(
            "finish",
            &[("goal", &self.goal), ("reports", &reports.join("\n\n")), ("evidence", evidence.text.trim())],
        );
        // After a crash the answer may be there already. After another try it has to be a new one.
        let mine = self.messages()?;
        let answers = mine.iter().filter(|m| m.role == Role::Assistant).count();
        if answers <= self.tries as usize {
            let mut last = Message::user(text);
            // A skill that the user has called can also say how the answer has to look.
            let called = |p: &Part| matches!(p, Part::File { mime, .. } if mime == CALLED);
            last.parts.extend(mine.into_iter().take(1).flat_map(|m| m.parts).filter(called));
            self.speak(desk.unpack(vec![last], 0, FILE), &notes, before, TaskKind::Writing).await?;
        }
        let whole = |t: &Task| t.status == TaskStatus::Completed;
        // A clean check after a repair counts more than what went wrong before it.
        let repaired = tasks.iter().any(|t| t.key.starts_with(REPAIR) && whole(t));
        let good = repaired || tasks.iter().filter(|t| real(t) && t.parent_task_id.is_none()).all(whole);
        let status = if good && faults.is_empty() && evidence.tests != Some(false) && applied != Some(false) {
            RunStatus::Completed
        } else {
            RunStatus::PartiallyCompleted
        };
        let result =
            json!({ "changed": evidence.files, "applied": applied, "tests": evidence.tests, "faults": faults });
        Ok(Ending { status, result: self.sums(result) })
    }

    fn say(&self, text: &str, status: RunStatus) -> Result<Ending, ProviderError> {
        ChatDiary::new(self).note(&Message::assistant(text), None).map_err(own)?;
        Ok(Ending { status, result: self.sums(json!({})) })
    }

    async fn plan(self: &Arc<Self>, notes: &[Note], before: &[Message]) -> Result<Plan, ProviderError> {
        let desk = &self.desk;
        let words = desk.words();
        let most = desk.settings.get().agents.children;
        let old = self.tasks.of_run(&self.run_id).map_err(own)?.into_iter().find(|t| t.key == "~plan");
        let kept = old.as_ref().and_then(|t| serde_json::from_str::<Plan>(&t.output.as_ref()?.report).ok());
        if let Some(plan) = kept.filter(|p| p.check(&words.kits, most).is_ok()) {
            // The app was closed right after the plan was made.
            return Ok(plan);
        }
        let id = match old {
            Some(t) => t.id,
            None => {
                let new = NewTask {
                    key: "~plan".into(),
                    role: "orchestrator".into(),
                    title: "Make a plan".into(),
                    objective: self.goal.clone(),
                    ..Default::default()
                };
                self.tasks.add(&self.run_id, &[new]).map_err(own)?.remove(0).id
            }
        };
        self.tasks.set(&id, TaskStatus::Running, None).map_err(own)?;
        let roles: Vec<String> = words.kits.roles.iter().map(|r| format!("- {}: {}", r.id, r.duty)).collect();
        let mut question = desk.unpack(self.messages()?.into_iter().take(1).collect(), 0, FILE);
        let mut text = question.pop().map(|m| m.text()).unwrap_or_default();
        if let (Some(p), Some(w)) = (&self.project, &self.workspace) {
            let hits = desk.look_up(p, w, &self.goal, &self.control.cancel).await;
            text.push_str(&desk.hints(&hits, true));
        }
        let check = {
            let kits = words.kits.clone();
            Arc::new(move |v: &Value| {
                let plan: Plan = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                plan.check(&kits, most)
            })
        };
        let result = self
            .exact(Exact {
                task_id: id.clone(),
                purpose: "plan",
                role: words.texts.fill("plan", &[("most", &most.to_string()), ("roles", &roles.join("\n"))]),
                notes: notes.to_vec(),
                before: before.to_vec(),
                question: text,
                kits: vec!["look".into()],
                kind: TaskKind::Orchestration,
                other_than: vec![],
                form: Form {
                    tool: "submit_plan",
                    title: "Hand over the plan",
                    about: "Hands over the finished plan. This ends your work.",
                    schema: Plan::schema(&words.kits),
                    check,
                },
            })
            .await;
        match result {
            Ok((value, done)) => {
                let out = TaskOutput { report: value.to_string(), ..output(done, vec![]) };
                self.tasks.keep_output(&id, &out).map_err(own)?;
                self.end_task(&id, TaskStatus::Completed, None)?;
                serde_json::from_value(value).map_err(|e| ProviderError::new(ErrorKind::InvalidToolCall, e.to_string()))
            }
            Err(e) if e.kind == ErrorKind::Cancelled || waits(&e) => {
                let status = if waits(&e) { TaskStatus::WaitingForQuota } else { TaskStatus::Cancelled };
                self.end_task(&id, status, None)?;
                Err(e)
            }
            Err(e) => {
                self.end_task(&id, TaskStatus::Failed, Some(&e.message))?;
                self.warn("no_plan", "No model made a usable plan, so one agent does all of it.");
                let role = if self.workspace.is_some() { "coder" } else { "thinker" };
                let step = Step {
                    key: "all".into(),
                    title: "Do the whole task".into(),
                    role: role.into(),
                    objective: text_of_goal(&self.goal),
                    ..Default::default()
                };
                Ok(Plan { summary: "One agent does everything.".into(), tasks: vec![step] })
            }
        }
    }

    /// Shows the plan first, if the user wants that.
    async fn agreed(&self, plan: &Plan) -> Result<bool, ProviderError> {
        if !self.desk.settings.get().agents.approve_plan || self.alone {
            return Ok(true);
        }
        let question = Question {
            tool: "plan".into(),
            title: "Start this plan?".into(),
            summary: plan.summary.clone(),
            why: "You want to see every plan first.".into(),
            details: serde_json::to_value(plan).unwrap_or_default(),
            run_id: Some(self.run_id.clone()),
            conversation_id: self.conversation_id.clone(),
            project_id: self.project.as_ref().map(|p| p.id.clone()),
            ..Default::default()
        };
        let answer = self.desk.approvals.ask(&question, &self.control.cancel).await.map_err(own)?;
        answer.map(|v| v.yes).ok_or_else(stopped)
    }

    fn start_tasks(&self, plan: &Plan) -> Result<(), ProviderError> {
        let kits = &self.desk.words().kits;
        let writes = |s: &Step| kits.role(&s.role).is_some_and(|r| r.writes) && self.workspace.is_some();
        let mut list: Vec<NewTask> = Vec::new();
        for s in &plan.tasks {
            let mut depends_on = s.depends_on.clone();
            let files = self.names(&s.files);
            // Two tasks for the same file go one after the other, whatever the plan says.
            for earlier in &list {
                let same = files.iter().any(|f| earlier.spec.files.contains(f));
                if same && !depends_on.contains(&earlier.key) && !reaches(plan, &earlier.key, &s.key) {
                    depends_on.push(earlier.key.clone());
                }
            }
            list.push(NewTask {
                key: s.key.clone(),
                role: s.role.clone(),
                title: if s.title.trim().is_empty() { s.key.clone() } else { s.title.clone() },
                objective: s.objective.clone(),
                depth: 1,
                spec: TaskSpec { done_when: s.done_when.clone(), files, writes: writes(s) },
                depends_on,
                ..Default::default()
            });
        }
        self.tasks.add(&self.run_id, &list).map_err(own)?;
        self.tell(None, RunEvent::PlanReady { tasks: list.len() });
        Ok(())
    }

    /// The same team, at work in a copy of the project. When there cannot be one, it works in the folder itself,
    /// one writing agent at a time, and asks for every change as the project's rules say.
    async fn in_a_copy(self: &Arc<Self>) -> Result<(Arc<Self>, Option<Snapshot>), ProviderError> {
        let Some(original) = self.workspace.clone().filter(|_| self.desk.settings.get().agents.copies) else {
            return Ok((self.clone(), None));
        };
        let Some(place) = copy_of(&self.desk.data, &self.run_id) else { return Ok((self.clone(), None)) };
        let list = place.with_extension("json");
        let known = std::fs::read(&list).ok().and_then(|b| serde_json::from_slice::<Snapshot>(&b).ok());
        let failed = |e: String| ProviderError::not_sent(ErrorKind::UnknownProviderError, e);
        let snapshot = match known.filter(|_| place.is_dir()) {
            Some(s) => s,
            None => {
                let (to, cancel) = (place.clone(), self.control.cancel.clone());
                let made = tokio::task::spawn_blocking(move || {
                    // What is left of an attempt that was cut off.
                    tools::copy::remove(&to).map_err(|e| tools::Failure::failed(e.to_string()))?;
                    tools::copy::make(&original, &to, &cancel)
                });
                match made.await.map_err(|e| failed(e.to_string()))? {
                    Ok(s) => {
                        let text = serde_json::to_vec(&s).unwrap_or_default();
                        std::fs::write(&list, text).map_err(|e| failed(e.to_string()))?;
                        s
                    }
                    Err(e) if e.kind == tools::FailureKind::Cancelled => return Err(stopped()),
                    Err(e) => {
                        self.warn("no_copy", &format!("{} The agents work in the project folder itself.", e.message));
                        return Ok((self.clone(), None));
                    }
                }
            }
        };
        let workspace = Workspace::open(&place).map_err(|e| failed(e.to_string()))?;
        let crew = Self {
            desk: self.desk.clone(),
            tasks: self.tasks.clone(),
            permits: self.permits.clone(),
            control: self.control.clone(),
            run_id: self.run_id.clone(),
            conversation_id: self.conversation_id.clone(),
            goal: self.goal.clone(),
            mode: self.mode,
            project: self.project.clone(),
            workspace: Some(workspace),
            copy: true,
            claims: Arc::default(),
            base: self.base.clone(),
            effort: self.effort.clone(),
            alone: self.alone,
            away: self.away,
            at_home: self.at_home.clone(),
            answers_only: self.answers_only,
            planned: self.planned,
            by_program: self.by_program,
            look_only: self.look_only,
            wait: self.wait,
            watch: self.watch.clone(),
            files: self.files.clone(),
            skills: self.skills.clone(),
            tries: self.tries,
            live: Mutex::default(),
        };
        Ok((Arc::new(crew), Some(snapshot)))
    }

    /// Runs every task as soon as what it needs is there.
    async fn schedule(self: &Arc<Self>) -> Result<(), ProviderError> {
        let mut set: JoinSet<(String, Result<TaskOutput, ProviderError>)> = JoinSet::new();
        let mut running: HashMap<String, Task> = HashMap::new();
        let mut paused: Option<ProviderError> = None;
        loop {
            let ends = self.control.cancel.is_cancelled() || self.control.nearly_spent(2, self.desk.clock.now());
            if paused.is_none() && !ends {
                let all = self.tasks.of_run(&self.run_id).map_err(own)?;
                let state = |id: &str| all.iter().find(|t| t.id == id).map(|t| t.status);
                for t in &all {
                    let mine = !t.key.starts_with('~') && t.parent_task_id.is_none() && !running.contains_key(&t.id);
                    if !mine || !matches!(t.status, TaskStatus::Queued | TaskStatus::Blocked) {
                        continue;
                    }
                    let good = |s: Option<TaskStatus>| {
                        matches!(s, Some(TaskStatus::Completed | TaskStatus::PartiallyCompleted))
                    };
                    let over = |s: Option<TaskStatus>| s.is_none_or(TaskStatus::is_final);
                    let ready = t.depends_on.iter().all(|(id, anyway)| good(state(id)) || (*anyway && over(state(id))));
                    let hopeless = t.depends_on.iter().any(|(id, anyway)| {
                        !anyway
                            && (matches!(
                                state(id),
                                Some(TaskStatus::Failed | TaskStatus::Cancelled | TaskStatus::Blocked)
                            ))
                    });
                    if hopeless && t.status == TaskStatus::Queued {
                        self.tasks.set(&t.id, TaskStatus::Blocked, Some("A task it needs has failed.")).map_err(own)?;
                    }
                    if ready && t.status == TaskStatus::Queued && self.may_run(t, running.values()) {
                        running.insert(t.id.clone(), t.clone());
                        let (crew, id) = (self.clone(), t.id.clone());
                        set.spawn(async move {
                            let result = crew.perform(&id).await;
                            (id, result)
                        });
                    }
                }
            }
            let Some(result) = set.join_next().await else { break };
            let Ok((id, result)) = result else { continue };
            running.remove(&id);
            if let Err(e) = result
                && waits(&e)
            {
                // The others may finish what they have begun.
                paused = Some(e);
            }
        }
        if self.control.cancel.is_cancelled() {
            return Err(stopped());
        }
        paused.map_or(Ok(()), Err)
    }

    /// Two agents never write to the same file, and without a copy only one of them writes at all.
    fn may_run<'a>(&self, t: &Task, mut running: impl Iterator<Item = &'a Task>) -> bool {
        !t.spec.writes
            || !running.any(|r| r.spec.writes && (!self.copy || r.spec.files.iter().any(|f| t.spec.files.contains(f))))
    }

    async fn differences(&self, snapshot: &Snapshot) -> Result<Vec<Difference>, ProviderError> {
        let Some(w) = self.workspace.clone() else { return Ok(vec![]) };
        let (snapshot, cancel) = (snapshot.clone(), self.control.cancel.clone());
        let failed = |e: String| ProviderError::not_sent(ErrorKind::UnknownProviderError, e);
        let work = tokio::task::spawn_blocking(move || tools::copy::differences(&w, &snapshot, &cancel));
        work.await
            .map_err(|e| failed(e.to_string()))?
            .map_err(|e| if e.kind == tools::FailureKind::Cancelled { stopped() } else { failed(e.message) })
    }

    /// What changed, seen by the engine itself and not told by an agent.
    async fn evidence(self: &Arc<Self>, snapshot: Option<&Snapshot>) -> Result<Evidence, ProviderError> {
        let mut out = Evidence::default();
        let mut diffs = String::new();
        // All of this goes to a provider.
        let secret = |path: &str| tools::path::may_hold_secrets(Path::new(path));
        if let Some(s) = snapshot {
            let original = self.project.as_ref().and_then(|p| p.workspace().ok());
            for d in self.differences(s).await? {
                let shown = Merge::describe(&d, original.as_ref(), 40_000);
                if !secret(&d.path) {
                    diffs.push_str(shown["diff"].as_str().unwrap_or(""));
                }
                out.files
                    .push(json!({ "path": d.path, "kind": d.kind, "plus": shown["plus"], "minus": shown["minus"] }));
            }
        } else {
            let files = self.desk.toolbox.changed_files(&self.run_id, None).map_err(own)?;
            out.files.extend(files.iter().map(|f| json!({ "path": f, "kind": Kind::Changed })));
            for e in self.desk.toolbox.executions(&self.run_id).map_err(own)? {
                let mut paths = e["result"]["changes"].as_array().into_iter().flatten().map(|c| c["path"].as_str());
                if !paths.any(|p| p.is_none_or(secret)) {
                    diffs.push_str(e["result"]["data"]["diff"].as_str().unwrap_or(""));
                }
            }
        }
        if !out.files.is_empty() {
            let list: Vec<String> = out
                .files
                .iter()
                .map(|f| {
                    let (path, kind) = (f["path"].as_str().unwrap_or(""), f["kind"].as_str().unwrap_or(""));
                    let note = if secret(path) { "; may hold passwords or keys, so its text is not shown" } else { "" };
                    format!("- {path} ({kind}{note})")
                })
                .collect();
            out.text = format!(
                "Files that changed:\n{}\n\n```diff\n{}\n```",
                list.join("\n"),
                middle_cut(diffs.trim_end(), 24_000)
            );
        }
        Ok(out)
    }

    /// First the project's own tests, then the eyes of another line of models. Returns the faults.
    async fn check(self: &Arc<Self>, evidence: &mut Evidence) -> Result<Vec<String>, ProviderError> {
        let desk = &self.desk;
        let mut faults = Vec::new();
        let testable = self.workspace.as_ref().is_some_and(|w| {
            let own = self.project.as_ref().is_some_and(|p| !p.settings.commands.test.is_empty());
            own || tools::process::detect(w.root(), "run_tests").is_ok_and(|c| !c.is_empty())
        });
        if testable && !evidence.files.is_empty() {
            // They cost no allowance, so they simply run again after a crash.
            let call = ToolCall { id: new_id("tests"), name: "run_tests".into(), arguments: "{}".into() };
            let done = desk.toolbox.call(&call, &self.scope(None, self.control.cancel.clone())).await;
            if self.control.cancel.is_cancelled() {
                return Err(stopped());
            }
            let ran = done.failure.is_none();
            evidence.tests = ran.then(|| done.ok());
            let tail = middle_cut(&done.text, 5_000);
            evidence.text.push_str(&match evidence.tests {
                Some(true) => format!("\n\nThe project's tests ran and passed:\n{tail}"),
                Some(false) => format!("\n\nThe project's tests ran and FAILED:\n{tail}"),
                None => format!("\n\nThe project's tests were not run: {tail}"),
            });
            if evidence.tests == Some(false) {
                faults.push(format!("- The project's tests fail. → Find out why and repair it.\n{tail}"));
                return Ok(faults);
            }
        }
        let all = self.tasks.of_run(&self.run_id).map_err(own)?;
        let checks: Vec<&Task> =
            all.iter().filter(|t| t.key.starts_with("~check") && t.parent_task_id.is_none()).collect();
        let finished = all.iter().filter(|t| !t.key.starts_with('~')).filter_map(|t| t.completed_at).max();
        let good = checks.iter().rev().find(|t| t.status == TaskStatus::Completed && t.started_at >= finished);
        if let Some(t) = good {
            // Nothing was done since the last check, so it still holds.
            let value: Value = serde_json::from_str(&t.output.clone().unwrap_or_default().report).unwrap_or_default();
            return Ok(problems(&value));
        }
        let task = match checks.iter().find(|t| !t.status.is_final()) {
            Some(t) => (*t).clone(),
            None => {
                let new = NewTask {
                    key: format!("~check{}", checks.len() + 1),
                    role: "reviewer".into(),
                    title: if checks.is_empty() { "Check the result".into() } else { "Check it again".into() },
                    objective: self.goal.clone(),
                    ..Default::default()
                };
                self.tasks.add(&self.run_id, &[new]).map_err(own)?.remove(0)
            }
        };
        self.tasks.set(&task.id, TaskStatus::Running, None).map_err(own)?;
        let steps = all.iter().filter(|t| !t.key.starts_with('~') && t.parent_task_id.is_none());
        let asked: Vec<String> = steps
            .clone()
            .map(|t| format!("- {}: {} Done when: {}", t.title, t.objective, t.spec.done_when.join("; ")))
            .collect();
        let reports: Vec<String> = steps.clone().map(report).collect();
        let lines: Vec<String> = steps.filter_map(|t| t.output.as_ref().map(|o| o.lineage.clone())).collect();
        let words = desk.words();
        let values = [
            ("goal", self.goal.as_str()),
            ("asked", &asked.join("\n")),
            ("reports", &reports.join("\n\n")),
            ("evidence", evidence.text.trim()),
        ];
        let result = self
            .exact(Exact {
                task_id: task.id.clone(),
                purpose: "review",
                role: words.kits.role("reviewer").map(|r| r.duty.clone()).unwrap_or_default(),
                notes: vec![],
                before: vec![],
                question: words.texts.fill("review", &values),
                kits: vec!["look".into()],
                kind: TaskKind::Review,
                other_than: lines,
                form: review_form(),
            })
            .await;
        match result {
            Ok((value, done)) => {
                let out = TaskOutput { report: value.to_string(), ..output(done, vec![]) };
                self.tasks.keep_output(&task.id, &out).map_err(own)?;
                self.end_task(&task.id, TaskStatus::Completed, None)?;
                Ok(problems(&value))
            }
            Err(e) if e.kind == ErrorKind::Cancelled || waits(&e) => {
                let status = if waits(&e) { TaskStatus::WaitingForQuota } else { TaskStatus::Cancelled };
                self.end_task(&task.id, status, None)?;
                Err(e)
            }
            Err(e) => {
                // A result nobody checked is still a result, as long as it says so.
                self.end_task(&task.id, TaskStatus::Failed, Some(&e.message))?;
                evidence.text.push_str("\n\nNobody has checked this result, because the check itself failed.");
                Ok(faults)
            }
        }
    }

    fn repair(&self, faults: &[String]) -> Result<(), ProviderError> {
        let all = self.tasks.of_run(&self.run_id).map_err(own)?;
        let name = format!("{REPAIR}{}", all.iter().filter(|t| t.key.starts_with(REPAIR)).count() + 1);
        let writes = all.iter().any(|t| t.spec.writes);
        let new = NewTask {
            key: name,
            role: if writes { "debugger".into() } else { "thinker".into() },
            title: "Put the faults right".into(),
            objective: self.desk.words().texts.fill("repair", &[("problems", &faults.join("\n"))]).trim().to_string(),
            depth: 1,
            spec: TaskSpec { done_when: vec!["None of the faults is left.".into()], writes, ..Default::default() },
            depends_on: all
                .iter()
                .filter(|t| !t.key.starts_with('~') && t.parent_task_id.is_none())
                .map(|t| t.id.clone())
                .collect(),
            anyway: true,
            ..Default::default()
        };
        self.tasks.add(&self.run_id, &[new]).map_err(own)?;
        Ok(())
    }

    /// Asks the user once for all changes and puts them into the project.
    async fn merge(
        self: &Arc<Self>,
        crew: &Arc<Self>,
        snapshot: &Snapshot,
        evidence: &mut Evidence,
    ) -> Result<bool, ProviderError> {
        let desk = &self.desk;
        let mut scope = self.scope(None, self.control.cancel.clone());
        let helpers = scope.helpers.len();
        let mut again = 0;
        let done = loop {
            // Every question has a number of its own, so that its answer is found again after a crash.
            let id = match again {
                0 => format!("apply-{}", self.tries),
                n => format!("apply-{}-{n}", self.tries),
            };
            let call = ToolCall { id, name: crate::merge::NAME.into(), arguments: "{}".into() };
            // Whole files are written, so after a crash in the middle of it the same can simply be done once more.
            let known = desk.toolbox.recall(&call, &scope).map_err(own)?;
            let done = match known.filter(|d| d.status != ExecutionStatus::OutcomeUnknown) {
                Some(done) => done,
                None => {
                    if scope.helpers.len() == helpers {
                        let list = crew.differences(snapshot).await?;
                        let merge = Merge::new(desk.shelf.clone(), list, snapshot.clone());
                        // Whatever the answer is, the work itself is not lost.
                        let patch = merge.patch(self.workspace.as_ref());
                        match desk.shelf.add(&scope.owner(), "changes.patch", "text/x-diff", patch.as_bytes()) {
                            Ok(a) => self.tell(None, RunEvent::ArtifactAdded { artifact_id: a.id, name: a.name }),
                            Err(e) => tracing::warn!("the changes could not be kept as a file: {e}"),
                        }
                        scope.helpers.push(Arc::new(merge));
                    }
                    desk.toolbox.call(&call, &scope).await
                }
            };
            // The user worked on one of these files while the question was open: they are asked again, with that said.
            again += 1;
            if again > 5 || !done.text.contains(crate::merge::MEANWHILE) {
                break done;
            }
        };
        let good = done.status == ExecutionStatus::Succeeded;
        evidence.text.push_str(&if good {
            "\n\nThe user agreed, and the changes are in the project now.".to_string()
        } else if done.status == ExecutionStatus::Cancelled {
            return Err(stopped());
        } else {
            format!("\n\nThe changes are NOT in the project: {}", done.text)
        });
        Ok(good)
    }
}

/// Where the copy of the project is that a run works in. None: the app never gave out such an id.
pub fn copy_of(data: &Path, run_id: &str) -> Option<PathBuf> {
    domain::ids::is_plain(run_id).then(|| data.join("copies").join(run_id))
}

/// The copy of the project that a run worked in, and the list that goes with it.
pub fn remove_copy(data: &Path, run_id: &str) {
    let Some(place) = copy_of(data, run_id) else { return };
    if let Err(e) = tools::copy::remove(&place) {
        tracing::warn!("a copy could not be removed: {e}");
    }
    let _ = std::fs::remove_file(place.with_extension("json"));
}

/// Whether one step of a plan waits for another, directly or through others.
fn reaches(plan: &Plan, from: &str, to: &str) -> bool {
    let step = plan.tasks.iter().find(|t| t.key == from);
    step.is_some_and(|s| s.depends_on.iter().any(|d| d == to || reaches(plan, d, to)))
}

fn text_of_goal(goal: &str) -> String {
    if goal.trim().chars().count() < 12 { format!("Do what the user asks: {goal}") } else { goal.to_string() }
}

#[cfg(test)]
#[path = "modes_tests.rs"]
mod tests;
