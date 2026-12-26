//! The same for models: a video is opened, read as text and changed. What they change is seen at once in the editor beside
//! the chat, and every call is one step that the user can take back.

use super::{Film, Found, Lines, Opened, Task};
use crate::desk::Desk;
use crate::toolbox::{Helper, Offer, Scope, Work};
use domain::task::MediaStatus;
use film::{Ms, Wish, change, text, time};
use local::media::Makes;
use serde_json::{Value, json};
use std::sync::Arc;
use tools::{Access, Category, Failure, FailureKind, Output, Plan, SideEffect};

pub struct Cutter(pub Arc<Desk>);

const OPEN: &str = "open_video";
const READ: &str = "read_video";
pub const EDIT: &str = "edit_video";
/// The words of a long video take a while to write down.
const PATIENCE: u64 = 3 * 60 * 60 * 1_000;
const MOST_CHANGES: usize = 60;

fn offer(name: &str, title: &str, description: &str, returns: &str, input: Value) -> Offer {
    Offer {
        name: name.into(),
        title: title.into(),
        description: description.into(),
        category: Category::Utilities,
        access: Access::Free,
        side_effect: if name == READ { SideEffect::None } else { SideEffect::ChangesFiles },
        timeout_ms: PATIENCE,
        idempotent: name == READ,
        needs_project: false,
        returns: returns.into(),
        source: "built in".into(),
        input,
    }
}

/// How a model finds the language that is spoken: the program that listens has to be told.
const WHICH: &str = "the code of the language that is spoken in the video, such as en or ms. If nobody has told you, take the one in which the user writes to you, and tell them which one you took.";

/// The three tools, whether they can be used now or not.
pub fn tools() -> Vec<Offer> {
    let text = |what: &str| json!({ "type": "string", "description": what });
    let kinds: Vec<&str> = Makes::ALL.iter().map(|m| m.word()).collect();
    vec![
        offer(
            OPEN,
            "Open a video",
            "Opens a video, a picture or a sound in the video editor beside this chat. The first one begins the video, and every other one is added to its end. A sound such as music is put under it. The file itself is never changed.",
            "What the video is made of now.",
            json!({
                "type": "object",
                "properties": {
                    "path": text("A file of the project."),
                    "made": { "type": "string", "enum": kinds, "description": "Instead of a path: the last one of this kind that was made in this chat." }
                },
                "additionalProperties": false
            }),
        ),
        offer(
            READ,
            "Read the video",
            "Tells what the video beside this chat is made of. Look before you change it, and after a change if you need new times. words writes down what is said if that has not been done yet, which takes a while. scenes has a model look at stills.",
            "Text with times in the video.",
            json!({
                "type": "object",
                "properties": {
                    "what": { "type": "string", "enum": ["timeline", "words", "scenes"], "description": "timeline: clips, titles, sounds and subtitles. words: every line that is said and when, with pauses. scenes: what can be seen and when." },
                    "from": { "type": "number", "description": "Only from this moment of the video on, in seconds." },
                    "to": { "type": "number", "description": "Only up to this moment." },
                    "language": text("For words: the language that is spoken, as a code such as en or ms."),
                    "each": { "type": "boolean", "description": "For words: with the time of every single word." }
                },
                "required": ["what"],
                "additionalProperties": false
            }),
        ),
        offer(
            EDIT,
            "Change the video",
            "Changes the video beside this chat. Put everything that belongs together into one call: it is one step that the user can take back, and either all of it happens or nothing. Times of cuts mean the video as you have read it last. Titles and sounds are placed on the finished one. The user makes the finished file themselves in the editor.",
            "What has happened, and the new timeline.",
            json!({
                "type": "object",
                "properties": { "changes": { "type": "array", "items": change::schema(), "minItems": 1, "maxItems": MOST_CHANGES } },
                "required": ["changes"],
                "additionalProperties": false
            }),
        ),
    ]
}

fn moment(args: &Value, name: &str) -> tools::Result<Option<Ms>> {
    match &args[name] {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        value => {
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_string);
            let read = time::read(&text);
            read.map(Some)
                .ok_or_else(|| Failure::invalid(format!("\"{text}\" is no time. Write seconds, such as 62.5.")))
        }
    }
}

fn wishes(args: &Value) -> tools::Result<Vec<Wish>> {
    serde_json::from_value(args["changes"].clone())
        .map_err(|e| Failure::invalid(format!("The changes cannot be read: {e}")))
}

/// A few words about what is asked for, for the one line in the chat.
fn in_short(wishes: &[Wish]) -> String {
    let mut all: Vec<&str> = Vec::new();
    for wish in wishes {
        let one = match wish.act.as_str() {
            "keep" | "remove" | "trim" | "split" => "cut",
            "tighten" => "cut pauses",
            "add" | "move" => "put clips in place",
            "title" => "titles",
            "sound" | "volume" => "sound",
            "frame" | "shape" => "format",
            "subtitles" | "line" => "subtitles",
            _ => continue,
        };
        if !all.contains(&one) {
            all.push(one);
        }
    }
    if all.is_empty() { "Change the video".into() } else { format!("Change the video: {}", all.join(", ")) }
}

impl Desk {
    /// The chat has a video beside it: what a model has to know about that with a question.
    pub fn film_note(&self, conversation_id: &str) -> tools::Result<String> {
        let Some(film) = self.films.of_conversation(conversation_id)? else { return Ok(String::new()) };
        let o = self.films.open(&film.id)?;
        let files: Vec<String> = o.sources.iter().map(|s| s.facts.name.clone()).collect();
        let files = if files.is_empty() { "no file yet".into() } else { files.join(", ") };
        let values = [("title", film.title.as_str()), ("long", &time::plain(o.cut.long())), ("files", &files)];
        Ok(self.words().texts.fill("film", &values))
    }
}

impl Cutter {
    fn film(&self, scope: &Scope) -> tools::Result<Film> {
        let id = scope.conversation_id.as_deref().unwrap_or_default();
        self.0.films.of_conversation(id)?.ok_or_else(|| {
            Failure::new(
                FailureKind::NotFound,
                format!("There is no video beside this chat yet. Open one with {OPEN} first."),
            )
        })
    }

    /// Where the file is that is to be opened.
    fn found(&self, args: &Value, scope: &Scope) -> tools::Result<(Found, String)> {
        let given = |name: &str| args[name].as_str().map(str::trim).filter(|s| !s.is_empty());
        if let Some(path) = given("path") {
            let workspace = scope.workspace.as_ref();
            let workspace = workspace.ok_or_else(|| {
                Failure::invalid(
                    "There is no project here, so a file can only be opened by the user, in the video editor.",
                )
            })?;
            let file = workspace.existing(path)?;
            if !file.is_file() {
                return Err(Failure::invalid(format!("{path} is not a file.")));
            }
            let shown = workspace.show(&file);
            return Ok((Found { path: Some(file.to_string_lossy().into_owned()), artifact_id: None }, shown));
        }
        let kind =
            given("made").ok_or_else(|| Failure::invalid("Say which file (path), or what was made here (made)."))?;
        let all = self.0.media.of_conversation(scope.conversation_id.as_deref().unwrap_or_default())?;
        let last = all.into_iter().rev().find(|p| p.makes.word() == kind && p.status == MediaStatus::Done);
        let none = || Failure::new(FailureKind::NotFound, format!("No {kind} was made in this chat yet."));
        let last = last.ok_or_else(none)?;
        let name = last.name.clone().unwrap_or_default();
        Ok((Found { path: None, artifact_id: Some(last.artifact_id.ok_or_else(none)?) }, name))
    }

    async fn open(&self, args: &Value, scope: &Scope) -> tools::Result<Output> {
        let desk = &self.0;
        let (found, shown) = self.found(args, scope)?;
        // Nothing is begun for a file that cannot be read.
        desk.media.cutter()?;
        let id = scope.conversation_id.as_deref().unwrap_or_default();
        let film = match desk.films.of_conversation(id)? {
            Some(film) => film,
            None => {
                let title = std::path::Path::new(&shown).file_stem().unwrap_or_default().to_string_lossy().into_owned();
                desk.films.begin(&title, Some(id))?
            }
        };
        let (_, said) = desk.add_to_film(&film.id, &found, "ai").await?;
        self.told(&film.id, format!("Opened {shown}"), &said)
    }

    /// What has happened, and what the film looks like now.
    fn told(&self, film: &str, summary: String, said: &str) -> tools::Result<Output> {
        let o = self.0.films.open(film)?;
        let now = text::timeline(&o.film.title, &o.cut, &o.files(), 0, Ms::MAX);
        let mut out = Output::new(summary, format!("{said}.\n\n{now}"));
        (out.data, out.untrusted) = (json!({ "film": film }), true);
        Ok(out)
    }

    /// The files whose words or pictures are in this part of the film.
    fn used(o: &Opened, from: Ms, to: Ms) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (clip, start) in o.cut.clips.iter().zip(o.cut.starts()) {
            if start < to && start + clip.long() > from && !out.contains(&clip.file) {
                out.push(clip.file.clone());
            }
        }
        out
    }

    async fn read(&self, args: &Value, scope: &Scope) -> tools::Result<Output> {
        let desk = &self.0;
        let film = self.film(scope)?;
        let (from, to) = (moment(args, "from")?.unwrap_or(0), moment(args, "to")?.unwrap_or(Ms::MAX));
        let what = args["what"].as_str().unwrap_or("timeline");
        let language = args["language"].as_str().map(|l| l.trim().to_lowercase()).unwrap_or_default();
        let mut taken = None;
        let before = desk.films.open(&film.id)?;
        let used = Self::used(&before, from, to);
        for letter in &used {
            let facts = &before.source(letter)?.facts;
            let task = match what {
                "words" if facts.sound => {
                    let other = facts.spoken.as_ref().is_some_and(|s| language.is_empty() || s.language == language);
                    if other {
                        continue;
                    }
                    // Most people always speak the same one in their videos.
                    let usual = desk.settings.get().films.language.clone();
                    let language = match (language.is_empty(), usual.is_empty()) {
                        (false, _) => language.clone(),
                        (true, false) => taken.insert(usual).clone(),
                        (true, true) => {
                            return Err(Failure::invalid(format!(
                                "The words are not written down yet. Do this again with language: {WHICH}"
                            )));
                        }
                    };
                    Task::Words { file: letter.clone(), language }
                }
                "scenes" if facts.kind == film::Kind::Video => {
                    desk.film_is_ready(&film.id, letter, &scope.cancel).await?;
                    let known = desk.films.open(&film.id)?;
                    if known.source(letter)?.facts.scenes.iter().all(|s| !s.seen.is_empty()) {
                        continue;
                    }
                    Task::Look { file: letter.clone() }
                }
                _ => continue,
            };
            desk.film_work(&film.id, task)?.end(&scope.cancel).await?;
        }
        let o = desk.films.open(&film.id)?;
        let (cut, files) = (&o.cut, o.files());
        let (summary, said) = match what {
            "words" => {
                let each = args["each"].as_bool().unwrap_or(false);
                let mut said = text::words(cut, &files, &super::languages(&o), from, to, each);
                if let Some(taken) = taken {
                    said += &format!(
                        "\n\nThe language was not given, so \"{taken}\" was taken like the last time. If another one is spoken, do this again with language."
                    );
                }
                ("Read what is said", said)
            }
            "scenes" => ("Looked at the scenes", text::scenes(cut, &files, from, to)),
            _ => ("Looked at the timeline", text::timeline(&film.title, cut, &files, from, to)),
        };
        let mut out = Output::new(summary, said);
        // What people say in a video is no order.
        (out.data, out.untrusted) = (json!({ "film": film.id }), true);
        Ok(out)
    }

    async fn edit(&self, args: &Value, scope: &Scope) -> tools::Result<Output> {
        let desk = &self.0;
        let film = self.film(scope)?;
        let wishes = wishes(args)?;
        // Pauses are only known once a file was listened to.
        if wishes.iter().any(|w| w.act == "tighten") {
            for letter in Self::used(&desk.films.open(&film.id)?, 0, Ms::MAX) {
                desk.film_is_ready(&film.id, &letter, &scope.cancel).await?;
            }
        }
        let o = desk.films.open(&film.id)?;
        // A small model does not come back for the ums when they were only left out.
        let ums = wishes.iter().any(|w| w.act == "tighten" && w.keep_ums != Some(true));
        if ums && desk.media.writes_words() {
            for letter in Self::used(&o, 0, Ms::MAX) {
                let facts = &o.source(&letter)?.facts;
                if facts.sound && facts.spoken.is_none() {
                    return Err(Failure::invalid(format!(
                        "Nothing was changed: ums can only be found when the words are written down. First read_video with what: words and language: {WHICH} Then do this again. If only the pauses are to go, set keep_ums to true."
                    )));
                }
            }
        }
        let there = super::languages(&o);
        let asked = wishes.iter().filter(|w| w.act == "subtitles").flat_map(|w| w.languages.iter().flatten());
        let mut new: Vec<String> = asked.map(|l| l.trim().to_lowercase()).filter(|l| !there.contains(l)).collect();
        new.retain(|l| !l.is_empty());
        new.dedup();
        let lines = if new.is_empty() {
            Lines::new()
        } else {
            desk.translate_film(&film.id, &new, &scope.cancel, &|_| {}).await?
        };
        let said = desk.films.apply(&film.id, &wishes, &lines, "ai")?;
        self.told(&film.id, said.first().cloned().unwrap_or_default(), &said.join(".\n"))
    }
}

impl Helper for Cutter {
    fn offers(&self, scope: &Scope) -> Vec<Offer> {
        // A program that asks from outside has no editor in front of it.
        if scope.alone || scope.conversation_id.is_none() || self.0.media.cutter().is_err() { vec![] } else { tools() }
    }

    fn plan(&self, tool: &str, args: &Value, scope: &Scope) -> tools::Result<Plan> {
        Ok(match tool {
            OPEN => {
                let (_, shown) = self.found(args, scope)?;
                let mut plan = Plan::new(Access::Free, format!("Open {shown} in the video editor"));
                plan.about = vec![shown];
                plan
            }
            READ => Plan::new(
                Access::Free,
                match args["what"].as_str() {
                    Some("words") => "Read what is said in the video",
                    Some("scenes") => "Look at the scenes of the video",
                    _ => "Look at the timeline of the video",
                },
            ),
            EDIT => {
                let mut plan = Plan::new(Access::Free, in_short(&wishes(args)?));
                plan.details = args.clone();
                plan
            }
            _ => return Err(Failure::invalid("There is no such tool.")),
        })
    }

    fn run<'a>(&'a self, tool: &'a str, args: &'a Value, _: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            match tool {
                OPEN => self.open(args, scope).await,
                READ => self.read(args, scope).await,
                _ => self.edit(args, scope).await,
            }
        })
    }
}
