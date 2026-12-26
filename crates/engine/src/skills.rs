//! Skills: instructions for one kind of work, written down once, in the open format of agentskills.io. A skill is a folder
//! with a SKILL.md in it and whatever belongs to that. Models know what each of them is for, and read one when it fits.

pub mod carry;
mod format;
#[cfg(test)]
mod tests;

use crate::chats::KEPT;
use crate::desk::Desk;
use crate::projects::Project;
use crate::results::{has_to_wait, part};
use crate::settings::Shared;
use crate::shelf::Owner;
use crate::texts::Texts;
use crate::toolbox::{Helper, Offer, Scope, Work};
use domain::chat::{Message, Part, Role};
use domain::clock::SharedClock;
use domain::ids::new_id;
use domain::tokens::estimate_text;
use format::Sheet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use store::{Db, Error, Result, Transaction, params};
use tools::path::{A_MOMENT, move_to};
use tools::{Access, Category, Failure, Output, Plan, SideEffect, SkillFiles, document_text, hash, hash_file, short};

/// The file that makes a folder a skill.
pub const SHEET: &str = "SKILL.md";
/// The folder with the user's own skills, beside the database.
pub const FOLDER: &str = "skills";
/// The tool with which a model reads one, and the group it belongs to.
pub const USE: &str = "use_skill";
pub const KIT: &str = "skills";
/// What goes along with a question whose user calls a skill: the skill as it is at that moment.
pub const CALLED: &str = "application/x-skill+json";
/// Where projects keep theirs. The first is the place that the format names, the second the one of Claude Code.
const PLACES: [&str; 2] = [".agents/skills", ".claude/skills"];
/// What nobody means when they speak of the files of a skill. Programs make it by themselves, or systems do.
const LEFT_OUT: [&str; 8] =
    [".git", ".DS_Store", "__MACOSX", "node_modules", "__pycache__", ".venv", "Thumbs.db", "desktop.ini"];
const MOST_FILES: usize = 500;
const MOST_BYTES: u64 = 20 << 20;
const LONGEST_SHEET: usize = 1 << 20;
/// As the format has it, in letters.
const LONGEST_ABOUT: usize = 1_024;
/// So many of its files are named to a model.
const NAMED: usize = 80;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct File {
    /// Inside of the skill, with forward slashes.
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Skill {
    /// The name of its folder, with which models and the user call it.
    pub name: String,
    /// What it is for, and when it is the right one.
    pub about: String,
    /// Only the user calls it. No model is told about it.
    pub by_hand: bool,
    pub license: String,
    /// What it says that it needs, such as a program.
    pub needs: String,
    /// The tools it wants to use without a question. They are only shown: a skill never gives rights.
    pub tools: String,
    pub files: Vec<File>,
    /// Bytes of all of it.
    pub size: u64,
    /// One of the user's own is switched on, and one of a project has the user's yes.
    pub on: bool,
    /// Where it lies in the project. None: it is one of the user's own.
    pub place: Option<String>,
    /// It had the user's yes, and something in it is different since.
    pub changed: bool,
    /// Why it cannot be used.
    pub problem: Option<String>,
    /// Stands for everything in it. Only those of a project have one.
    pub hash: String,
    #[serde(skip)]
    pub text: String,
    #[serde(skip)]
    pub folder: PathBuf,
}

/// What the user writes. What is missing stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Input {
    pub name: Option<String>,
    pub about: Option<String>,
    pub text: Option<String>,
    pub by_hand: Option<bool>,
}

/// Small letters, digits and hyphens, so that it is a name in every system, in a command and in a sentence.
pub fn is_name(text: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=64).contains(&text.len()) && text.bytes().all(plain) && !text.starts_with('-') && !text.ends_with('-')
}

/// A file inside of a folder, as it is named in a skill.
fn inside(folder: &Path, path: &str) -> PathBuf {
    path.split('/').fold(folder.to_path_buf(), |at, part| at.join(part))
}

fn too_much() -> String {
    format!("It has more than {MOST_FILES} files or more than {} MB.", MOST_BYTES >> 20)
}

/// The files of a skill besides its SKILL.md, by name. Links are left out, because they could lead anywhere.
fn files_in(folder: &Path) -> std::result::Result<Vec<File>, String> {
    let (mut out, mut size) = (Vec::new(), 0);
    let mut open = vec![(folder.to_path_buf(), String::new())];
    while let Some((folder, before)) = open.pop() {
        let entries = std::fs::read_dir(&folder).map_err(|e| format!("Its folder cannot be read: {e}."))?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{before}{name}");
            let Ok(kind) = entry.file_type() else { continue };
            if LEFT_OUT.contains(&name.as_str()) || path == SHEET {
                continue;
            }
            if kind.is_dir() {
                open.push((entry.path(), format!("{path}/")));
            } else if kind.is_file() {
                let file = File { path, size: entry.metadata().map_or(0, |m| m.len()) };
                size += file.size;
                out.push(file);
            }
            if out.len() + open.len() > MOST_FILES || size > MOST_BYTES {
                return Err(too_much());
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// The folders in a folder, by name.
pub(crate) fn folders(folder: &Path, links: bool) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let fits = |e: &std::fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir() || (links && t.is_symlink()));
    let names = entries.filter(fits).map(|e| e.file_name().to_string_lossy().into_owned());
    let mut names: Vec<String> = names.filter(|n| !n.starts_with('.')).collect();
    names.sort();
    names
}

impl Skill {
    /// The skill that lies in a folder. None: there is no SKILL.md in it.
    fn look(name: &str, folder: &Path, place: Option<&str>) -> Option<Self> {
        if !folder.join(SHEET).is_file() {
            return None;
        }
        let (name, folder, place) = (name.to_string(), folder.to_path_buf(), place.map(str::to_string));
        let mut out = Self { name, folder, place, ..Default::default() };
        out.problem = out.read().err();
        Some(out)
    }

    fn read(&mut self) -> std::result::Result<(), String> {
        let bytes = std::fs::read(self.folder.join(SHEET)).map_err(|e| format!("Its {SHEET} cannot be read: {e}."))?;
        self.files = files_in(&self.folder)?;
        self.size = bytes.len() as u64 + self.files.iter().map(|f| f.size).sum::<u64>();
        self.take(&bytes)?;
        if is_name(&self.name) { Ok(()) } else { Err(WRONG_NAME.into()) }
    }

    /// What its SKILL.md says.
    fn take(&mut self, bytes: &[u8]) -> std::result::Result<Sheet, String> {
        if bytes.len() > LONGEST_SHEET {
            return Err(format!("Its {SHEET} is longer than 1 MB."));
        }
        // Also when something is wrong with it, so that the user can put it right.
        self.text = tools::decode(bytes).ok_or_else(|| format!("Its {SHEET} is not a text."))?;
        let sheet = Sheet::read(&self.text)?;
        self.text.clone_from(&sheet.body);
        self.about = sheet.line("description");
        self.license = sheet.line("license");
        self.needs = sheet.line("compatibility");
        self.tools = sheet.line("allowed-tools");
        self.by_hand = sheet.is_on(BY_HAND);
        if self.about.is_empty() {
            return Err("It does not say what it is for, so no model would know when to use it.".into());
        }
        Ok(sheet)
    }

    /// Another letter anywhere in it gives another hash.
    fn mark(&self) -> std::io::Result<String> {
        let names = std::iter::once(SHEET).chain(self.files.iter().map(|f| f.path.as_str()));
        let all = names.map(|n| Ok(format!("{n}\n{}\n", hash_file(&inside(&self.folder, n))?)));
        Ok(hash(all.collect::<std::io::Result<String>>()?.as_bytes()))
    }

    /// The place of one of its files, or of a folder with some of them. Nothing else can be reached by a name.
    fn find(&self, file: &str) -> tools::Result<PathBuf> {
        let name = file.trim().replace('\\', "/");
        let name = name.trim_start_matches("./").trim_end_matches('/');
        let is_it = |f: &File| f.path == name || f.path.strip_prefix(name).is_some_and(|rest| rest.starts_with('/'));
        if !matches!(name, "" | SHEET) && !self.files.iter().any(is_it) {
            let all: Vec<&str> = self.files.iter().take(NAMED).map(|f| f.path.as_str()).collect();
            let has =
                if all.is_empty() { "It has no other files.".into() } else { format!("It has {}.", all.join(", ")) };
            let why = format!("The skill \"{}\" has no file \"{name}\". {has}", self.name);
            return Err(Failure::new(tools::FailureKind::NotFound, why));
        }
        Ok(if name.is_empty() { self.folder.clone() } else { inside(&self.folder, name) })
    }
}

const BY_HAND: &str = "disable-model-invocation";
const WRONG_NAME: &str = "Its name may have up to 64 small letters, digits and hyphens, such as release-notes.";

/// The skills on this computer.
pub struct Skills {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    folder: PathBuf,
    /// Whoever writes a skill down holds this, so that nobody puts away what somebody else has just begun.
    writes: Mutex<()>,
}

impl Skills {
    pub fn new(db: Arc<Db>, clock: SharedClock, settings: Shared, data: &Path) -> Self {
        let out = Self { db, clock, settings, folder: data.join(FOLDER), writes: Mutex::default() };
        out.tidy();
        out
    }

    /// Where the user's own ones lie.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The user's own ones, by name.
    pub fn own(&self) -> Vec<Skill> {
        let names = folders(&self.folder, false);
        names.iter().filter_map(|name| self.own_one(name)).collect()
    }

    fn own_one(&self, name: &str) -> Option<Skill> {
        let mut skill = Skill::look(name, &self.folder.join(name), None)?;
        skill.on = skill.problem.is_none() && !self.settings.get().skills.off.contains(&skill.name);
        Some(skill)
    }

    pub fn get(&self, name: &str) -> Result<Skill> {
        // Only what is there under exactly this name. A text such as "../x" is no name of a folder.
        let found = folders(&self.folder, false).iter().find(|n| *n == name).and_then(|n| self.own_one(n));
        found.ok_or_else(|| Error::other(format!("There is no skill \"{name}\".")))
    }

    /// Those that lie in a project. They may have come with something that was downloaded, so each of them counts only
    /// after the user has said yes to it as it is.
    pub fn of_project(&self, project: &Project) -> Result<Vec<Skill>> {
        let Ok(w) = project.workspace() else { return Ok(vec![]) };
        let known = self.allowed(&project.id)?;
        let mut all: Vec<Skill> = Vec::new();
        for place in PLACES {
            let Ok(folder) = w.existing(place) else { continue };
            for name in folders(&folder, true) {
                let place = format!("{place}/{name}");
                // The same one often lies in both places. And a link may lead out of the project.
                let (Ok(folder), Ok(_)) = (w.existing(&place), w.existing(&format!("{place}/{SHEET}"))) else {
                    continue;
                };
                if all.iter().any(|s| s.name == name) {
                    continue;
                }
                let Some(mut skill) = Skill::look(&name, &folder, Some(&place)) else { continue };
                match skill.mark() {
                    Ok(mark) => skill.hash = mark,
                    Err(e) => skill.problem = Some(format!("It cannot be read: {e}.")),
                }
                let allowed = known.get(&skill.name);
                skill.on = skill.problem.is_none() && allowed == Some(&skill.hash);
                skill.changed = allowed.is_some() && allowed != Some(&skill.hash);
                all.push(skill);
            }
        }
        all.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(all)
    }

    fn in_project(&self, project: &Project, name: &str) -> Result<Skill> {
        let skill = self.of_project(project)?.into_iter().find(|s| s.name == name);
        skill.ok_or_else(|| Error::other(format!("There is no skill \"{name}\" in this project.")))
    }

    /// One of a project as the user looks at it before they say yes, and what they should know about it. Their yes is for
    /// exactly this, so nothing in it may change while it is read.
    pub fn shown(&self, project: &Project, name: &str) -> Result<(Skill, Vec<String>)> {
        let before = self.in_project(project, name)?;
        let warnings = carry::warnings(&before);
        let now = self.in_project(project, name)?;
        if now.hash != before.hash {
            return Err(Error::conflict("Something in it is changing right now. Look at it once more in a moment."));
        }
        Ok((now, warnings))
    }

    /// Those of a project that have the user's yes, each with the hash it had then.
    fn allowed(&self, project_id: &str) -> Result<HashMap<String, String>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT name, hash FROM project_skills WHERE project_id = ?1")?;
            Ok(s.query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Whatever has this name here, those of the project first.
    fn around(&self, project: Option<&Project>, own: bool) -> Result<Vec<Skill>> {
        let mut all = project.map(|p| self.of_project(p)).transpose()?.unwrap_or_default();
        if own {
            // One of the project counts more than the user's own of the same name, as soon as it has a yes.
            let more: Vec<Skill> =
                self.own().into_iter().filter(|o| !all.iter().any(|s| s.on && s.name == o.name)).collect();
            all.extend(more);
        }
        all.sort_by(|a, b| a.name.cmp(&b.name).then(b.on.cmp(&a.on)));
        Ok(all)
    }

    /// Those that can be used, by name.
    pub fn usable(&self, project: Option<&Project>, own: bool) -> Result<Vec<Skill>> {
        Ok(self.around(project, own)?.into_iter().filter(|s| s.on).collect())
    }

    /// The skill as it is right now. Between the start of a run and this moment it can have changed, and the user can have
    /// taken their yes back.
    fn fresh(&self, old: &Skill, project_id: Option<&str>) -> tools::Result<Skill> {
        let now = Skill::look(&old.name, &old.folder, old.place.as_deref());
        let now = now.ok_or_else(|| Failure::invalid(format!("The skill \"{}\" is no longer there.", old.name)))?;
        if let Some(why) = &now.problem {
            return Err(Failure::failed(format!("The skill \"{}\" cannot be used. {why}", old.name)));
        }
        let still = match (&now.place, now.mark()) {
            (Some(_), Ok(mark)) => {
                let known = self.allowed(project_id.unwrap_or_default()).map_err(|e| Failure::failed(e.to_string()))?;
                known.get(&now.name) == Some(&mark)
            }
            (Some(_), Err(_)) => false,
            (None, _) => !self.settings.get().skills.off.contains(&now.name),
        };
        if !still {
            let why = if now.place.is_some() { "waits for a new yes of the user" } else { "is switched off" };
            return Err(Failure::refused(format!("The skill \"{}\" {why}. Go on without it.", old.name)));
        }
        Ok(now)
    }

    /// One change of the files after the other.
    fn one(&self) -> MutexGuard<'_, ()> {
        self.writes.lock().unwrap_or_else(|e| e.into_inner())
    }

    // What the user does with them -----------------------------------------------------------------

    /// Makes a new one, or changes the one that is called `old`.
    pub fn save(&self, old: Option<&str>, input: &Input) -> Result<Skill> {
        let _one = self.one();
        let before = old.map(|name| self.get(name)).transpose()?;
        let name = input.name.as_deref().map(str::trim).or(old).unwrap_or_default();
        if !is_name(name) {
            return Err(Error::other(WRONG_NAME.replace("Its", "The")));
        }
        let (renamed, folder) = (old.is_some_and(|o| o != name), self.folder.join(name));
        // Windows sees no difference between large and small letters. And an empty folder is nobody's.
        if !old.is_some_and(|o| o.eq_ignore_ascii_case(name))
            && std::fs::remove_dir(&folder).is_err()
            && folder.exists()
        {
            let what = if folder.join(SHEET).exists() { "skill" } else { "folder" };
            return Err(Error::conflict(format!("There is a {what} \"{name}\" among your skills already.")));
        }
        let text =
            before.as_ref().and_then(|b| std::fs::read(b.folder.join(SHEET)).ok()).and_then(|b| tools::decode(&b));
        let mut sheet = match text.map(|t| (Sheet::read(&t), t)) {
            Some((Ok(sheet), _)) => sheet,
            // The user sees all of it in the window and puts it right there.
            Some((Err(_), text)) => Sheet::of(&text),
            None => Sheet::default(),
        };
        if sheet.line("name") != name {
            sheet.set("name", name);
        }
        if let Some(about) = &input.about {
            if about.trim().chars().count() > LONGEST_ABOUT {
                return Err(Error::other(format!("What it is for may have up to {LONGEST_ABOUT} letters.")));
            }
            sheet.set("description", about);
        }
        if let Some(by_hand) = input.by_hand.filter(|b| *b != sheet.is_on(BY_HAND)) {
            sheet.switch(BY_HAND, by_hand);
        }
        if let Some(text) = &input.text {
            sheet.body.clone_from(text);
        }
        if sheet.line("description").is_empty() {
            return Err(Error::other("Say what it is for. Models read that to know when to use it."));
        }
        if sheet.body.trim().is_empty() {
            return Err(Error::other("Write down what a model has to do."));
        }
        if let Some(before) = before.filter(|_| renamed) {
            move_to(&before.folder, &folder, A_MOMENT).map_err(|e| in_use(&e, &before.name))?;
        }
        std::fs::create_dir_all(&folder)?;
        let place = folder.join(SHEET);
        tools::write_whole(&place, SHEET, sheet.write().as_bytes()).map_err(|e| Error::other(e.message))?;
        if let Some(old) = old.filter(|_| renamed) {
            self.settings.change(|s| {
                let was_off = s.skills.off.iter().any(|n| n == old);
                s.skills.off.retain(|n| n != old && n != name);
                s.skills.off.extend(was_off.then(|| name.to_string()));
            })?;
            self.db.write(|tx| ask_again(tx, old, None))?;
        } else if old.is_none() {
            self.put_on(name)?;
        }
        self.get(name)
    }

    fn put_on(&self, name: &str) -> Result<()> {
        if self.settings.get().skills.off.iter().any(|n| n == name) {
            self.settings.change(|s| s.skills.off.retain(|n| n != name))?;
        }
        Ok(())
    }

    /// Switches one of the user's own on or off.
    pub fn switch(&self, name: &str, on: bool) -> Result<Skill> {
        let skill = self.get(name)?;
        if let Some(why) = skill.problem.filter(|_| on) {
            return Err(Error::other(why));
        }
        if on {
            self.put_on(name)?;
        } else if skill.on {
            self.settings.change(|s| s.skills.off.push(name.into()))?;
        }
        self.get(name)
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        let _one = self.one();
        let skill = self.get(name)?;
        // First out of its place in one step. A file that is in use would otherwise leave half a skill behind.
        let away = self.folder.join(format!("{}{}", carry::GONE, new_id("skill")));
        move_to(&skill.folder, &away, A_MOMENT).map_err(|e| in_use(&e, name))?;
        self.tidy();
        self.put_on(name)?;
        self.db.write(|tx| ask_again(tx, name, None))
    }

    /// Whether one of a project may be used. `seen`: the hash of what the user looked at. None: it may not.
    pub fn allow(&self, project: &Project, name: &str, seen: Option<&str>) -> Result<()> {
        let Some(seen) = seen else {
            return self.db.write(|tx| {
                tx.execute("DELETE FROM project_skills WHERE project_id = ?1 AND name = ?2", [&project.id, name])?;
                ask_again(tx, name, Some(&project.id))
            });
        };
        let skill = self.in_project(project, name)?;
        if let Some(why) = skill.problem {
            return Err(Error::other(why));
        }
        if skill.hash != seen {
            return Err(Error::conflict("Something in it has changed since you looked at it. Look at it once more."));
        }
        if skill.on {
            return Ok(());
        }
        let now = self.clock.now();
        self.db.write(|tx| {
            ask_again(tx, name, Some(&project.id))?;
            tx.execute(
                "INSERT INTO project_skills(project_id, name, hash, allowed_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(project_id, name) DO UPDATE SET hash = excluded.hash, allowed_at = excluded.allowed_at",
                params![project.id, name, seen, now],
            )?;
            Ok(())
        })
    }

    // Called by the user ---------------------------------------------------------------------------

    /// "/pdf fill in this form" calls the skill pdf. What is not the name of one is an ordinary word.
    pub fn called(&self, text: &str, project: Option<&Project>) -> Result<Option<Skill>> {
        let first = text.trim_start().strip_prefix('/').and_then(|t| t.split(char::is_whitespace).next());
        let Some(name) = first.map(str::to_ascii_lowercase).filter(|n| is_name(n)) else { return Ok(None) };
        let Some(skill) = self.around(project, true)?.into_iter().find(|s| s.name == name) else { return Ok(None) };
        if skill.on {
            return Ok(Some(skill));
        }
        let why = match (&skill.problem, &skill.place) {
            (Some(why), _) => format!("The skill \"{name}\" cannot be used. {why}"),
            (None, Some(_)) => format!(
                "The skill \"{name}\" came with the project and waits for your yes. You find it under Projects, on the page of this project."
            ),
            (None, None) => format!("The skill \"{name}\" is switched off. You can switch it on under Tools > Skills."),
        };
        Err(Error::other(why))
    }

    /// The skills that the user has called themselves in a conversation.
    fn called_in(&self, conversation_id: &str) -> Result<BTreeSet<String>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT DISTINCT json_extract(p.value, '$.name') FROM messages m, json_each(m.content_json, '$.parts') p
                 WHERE m.conversation_id = ?1 AND instr(m.content_json, ?2) AND json_extract(p.value, '$.mime') = ?2",
            )?;
            Ok(s.query_map([conversation_id, CALLED], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })
    }
}

/// Windows moves no folder while a program uses something in it.
fn in_use(e: &std::io::Error, name: &str) -> Error {
    Error::other(format!(
        "The folder of the skill \"{name}\" cannot be changed: {e}. Close the programs that use something in it, and try again."
    ))
}

/// Commands that the user has allowed for good were allowed with the scripts as they were then.
fn ask_again(tx: &Transaction, name: &str, project_id: Option<&str>) -> Result<()> {
    tx.execute(
        "DELETE FROM permissions WHERE decision = 'allow' AND instr(coalesce(subject, ''), ?1) AND (?2 IS NULL OR project_id IS NULL OR project_id = ?2)",
        params![format!("skill:{name}/"), project_id],
    )?;
    Ok(())
}

// What models read -----------------------------------------------------------------------------------

/// A skill as it is told to a model.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    name: String,
    needs: String,
    text: String,
    files: Vec<String>,
    /// Programs can be started where it is read.
    runs: bool,
}

impl Told {
    fn of(s: &Skill, runs: bool) -> Self {
        let files = s.files.iter().map(|f| f.path.clone()).collect();
        Self { name: s.name.clone(), needs: s.needs.clone(), text: s.text.clone(), files, runs }
    }

    /// `key`: the text around it. A model has asked for it, or the user has called it.
    fn words(&self, texts: &Texts, key: &str) -> String {
        // Most of them say it in a sentence, such as "Requires git and docker".
        let needs = if self.needs.is_empty() { String::new() } else { format!("Compatibility: {}", self.needs) };
        let mut list: Vec<String> = self.files.iter().take(NAMED).map(|f| format!("- {f}")).collect();
        if self.files.len() > NAMED {
            list.push(format!("- and {} more", self.files.len() - NAMED));
        }
        let files =
            if list.is_empty() { String::new() } else { texts.fill("skill_files", &[("list", &list.join("\n"))]) };
        let script = self.files.iter().find(|f| f.starts_with("scripts/")).or(self.files.first()).filter(|_| self.runs);
        let scripts = script.map(|f| texts.fill("skill_scripts", &[("file", &format!("skill:{}/{f}", self.name))]));
        let values = [
            ("name", self.name.as_str()),
            ("needs", &needs),
            ("text", self.text.trim()),
            ("files", &files),
            ("scripts", scripts.as_deref().unwrap_or("")),
        ];
        texts.fill(key, &values)
    }
}

/// Programs can be started here, and so they can use the files of skills.
fn starts_programs(desk: &Desk, scope: &Scope) -> bool {
    desk.toolbox.offers(scope).iter().any(|o| o.name == "run_command")
}

/// Keeps a skill that the user calls beside their question. A change after that says nothing about this question any more.
pub fn call(desk: &Desk, skill: &Skill, scope: &Scope) -> Result<Part> {
    let mut told = Told::of(skill, starts_programs(desk, scope));
    // As with everything that tools say: no provider gets a key that stands in it.
    told.text = desk.redactor.clean(&told.text);
    let kept = desk.shelf.add(&Owner::default(), &skill.name, CALLED, &serde_json::to_vec(&told)?)?;
    Ok(Part::File { name: kept.name, mime: kept.mime, data: format!("{KEPT}{}", kept.id) })
}

/// The skill that is called with this message.
pub fn called_with(m: &Message) -> Option<&str> {
    m.parts.iter().find_map(|p| match p {
        Part::File { name, mime, .. } if mime == CALLED => Some(name.as_str()),
        _ => None,
    })
}

/// The skills that are called with these messages.
pub fn all_called<'a>(messages: impl Iterator<Item = &'a Message>) -> HashSet<String> {
    messages.filter_map(called_with).map(str::to_string).collect()
}

/// The words for a skill that the user has called. Half of the instructions would lead astray, so they go along whole or
/// not at all.
pub fn in_words(texts: &Texts, bytes: &[u8], most: usize) -> String {
    let told: Told = serde_json::from_slice(bytes).unwrap_or_default();
    let words = told.words(texts, "skill_called");
    if words.len() <= most { words } else { gone(texts, &[&told.name]) }
}

/// The same for somebody who can neither read its files nor run them.
pub fn for_a_website(texts: &Texts, bytes: &[u8]) -> String {
    let told: Told = serde_json::from_slice(bytes).unwrap_or_default();
    Told { files: vec![], runs: false, ..told }.words(texts, "skill_called")
}

/// Stands where instructions have been that no longer go along.
pub fn gone(texts: &Texts, names: &[&str]) -> String {
    texts.fill("skill_gone", &[("names", &names.join(", "))])
}

/// The file of a skill that a model asks for, by the name it has there. None: the instructions.
fn wanted(args: &Value) -> Option<String> {
    let given = args["file"].as_str()?.trim().replace('\\', "/");
    let whole = format!("skill:{}/", args["name"].as_str().unwrap_or(""));
    let mut file = given.strip_prefix(&whole).unwrap_or(&given);
    while let Some(rest) = file.strip_prefix("./").or(file.strip_prefix('/')) {
        file = rest;
    }
    let file = file.trim_end_matches('/');
    (!matches!(file, "" | "." | SHEET)).then(|| file.to_string())
}

/// The calls with which a model has read the instructions of a skill, each with the name of that skill. To read one of its
/// other files, or on in a long text, is something else.
pub fn read_in(messages: &[Message]) -> HashMap<String, String> {
    let calls = messages.iter().flat_map(|m| &m.tool_calls).filter(|c| c.name == USE);
    let first = |line: &Value| line.is_null() || line == 1 || line == "1";
    let name = |arguments: &str| {
        let args: Value = serde_json::from_str(arguments).ok()?;
        let all = wanted(&args).is_none() && first(&args["start_line"]);
        args["name"].as_str().filter(|_| all).map(str::to_string)
    };
    calls.filter_map(|c| Some((c.id.clone(), name(&c.arguments)?))).collect()
}

/// Instructions that were read in the first `upto` steps, which are put away now. They hold until the work is done, so they
/// go along as far as there is room for so many tokens. For the others a word stands there how to get them again.
/// `good`: the calls that worked.
pub fn still_hold(texts: &Texts, turn: &[Message], upto: usize, good: &HashSet<&str>, room: u32) -> String {
    let read = read_in(turn);
    // The skill whose instructions really stand in a message. A call that went wrong, or whose result still has to wait,
    // has shown nobody anything.
    let its = |m: &Message| {
        let id = m.tool_call_id.as_deref().filter(|id| m.role == Role::Tool && good.contains(id) && !has_to_wait(m));
        id.and_then(|id| read.get(id)).map(String::as_str)
    };
    let (first, rest) = turn.split_at(upto);
    let mut seen: HashSet<&str> = rest.iter().filter_map(its).collect();
    let (mut whole, mut others, mut left) = (Vec::new(), Vec::new(), room);
    for m in first.iter().rev() {
        let Some(name) = its(m).filter(|n| seen.insert(n)) else { continue };
        let text = m.text();
        match left.checked_sub(estimate_text(&text)) {
            Some(rest) => {
                left = rest;
                whole.push(text);
            }
            None => others.push(name),
        }
    }
    others.reverse();
    let word = (!others.is_empty()).then(|| gone(texts, &others));
    whole.into_iter().rev().chain(word).map(|t| format!("\n\n{}", t.trim())).collect()
}

/// One line for each. When there is no room for all of what they are for, everything gets shorter by the same measure. The
/// names stay in any case: what nobody knows about is never used.
fn listed(skills: &[&Skill], room: u32) -> String {
    let line = |s: &Skill, most: usize| match most {
        0 => format!("- {}", s.name),
        _ => format!("- {}: {}", s.name, short(&s.about, most)),
    };
    let all = |most: usize| skills.iter().map(|s| line(s, most)).collect::<Vec<_>>().join("\n");
    let lengths = [LONGEST_ABOUT, 700, 500, 360, 250, 180, 120, 80, 50];
    lengths.into_iter().map(all).find(|text| estimate_text(text) <= room).unwrap_or_else(|| all(0))
}

/// The skills of one run.
pub struct Book {
    desk: Arc<Desk>,
    project: Option<String>,
    all: Vec<Skill>,
    list: String,
    /// The user has called one of them in this conversation.
    pub called: bool,
}

impl Book {
    /// `alone`: another program asks. What the user has written down for themselves is none of its business.
    pub fn of(desk: &Arc<Desk>, project: Option<&Project>, conversation: Option<&str>, alone: bool) -> Result<Self> {
        let called = conversation.map(|id| desk.skills.called_in(id)).transpose()?.unwrap_or_default();
        let mut all = desk.skills.usable(project, !alone)?;
        all.retain(|s| !s.by_hand || called.contains(&s.name));
        let told: Vec<&Skill> = all.iter().filter(|s| !s.by_hand).collect();
        let list = if told.is_empty() {
            String::new()
        } else {
            let room = desk.settings.get().skills.tokens;
            desk.words().texts.fill("skills", &[("list", &listed(&told, room))])
        };
        let project = project.map(|p| p.id.clone());
        Ok(Self { desk: desk.clone(), project, all, list, called: !called.is_empty() })
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// So many bytes can be told in one answer. What is longer would lose its middle, so it comes page by page.
    fn at_once(&self) -> usize {
        self.desk.settings.get().tools.output_kb as usize * 1024
    }

    /// What the instructions say about them when these tools go along. It never depends on the question, so that a model on
    /// the user's own computer can go on from what it has read.
    pub fn list(&self, offers: &[Offer]) -> &str {
        if offers.iter().any(|o| o.name == USE) { self.words() } else { "" }
    }

    pub fn words(&self) -> &str {
        &self.list
    }

    fn get(&self, name: &str) -> tools::Result<Skill> {
        let known = self.all.iter().find(|s| s.name == name);
        let known = known.ok_or_else(|| Failure::invalid(format!("There is no skill \"{name}\" here.")))?;
        self.desk.skills.fresh(known, self.project.as_deref())
    }
}

/// `files`: one of them has more than its instructions. `long`: the instructions of one do not come at once. Small models
/// fill in every field there is: they ask for files they have made up, and look for words of the question in instructions
/// they have not read. So nothing is offered that has no use.
pub fn offer(names: &[&str], files: bool, long: bool) -> Offer {
    let mut input = json!({ "type": "object", "required": ["name"], "additionalProperties": false, "properties": {
        "name": { "type": "string", "enum": names, "description": "The skill." },
        "file": { "type": "string", "description": "One of its other files, such as references/forms.md. Without it you get the instructions." },
        "start_line": { "type": "integer", "minimum": 1, "description": "The first line to read, in a long text." },
        "find": { "type": "string", "description": "Only the places with these words, in a long file." } } });
    if let Some(fields) = input["properties"].as_object_mut() {
        fields.retain(|name, _| name == "name" || files || (name == "start_line" && long));
    }
    let more = if files { ", or another file that belongs to it" } else { "" };
    Offer {
        name: USE.into(),
        title: "Read a skill".into(),
        description: format!(
            "Shows the instructions of a skill{more}. Read the instructions before you begin with work that the skill is for."
        ),
        category: Category::Documents,
        access: Access::Free,
        side_effect: SideEffect::None,
        timeout_ms: 60_000,
        idempotent: true,
        needs_project: false,
        returns: "The instructions, or the text of the file.".into(),
        source: "built in".into(),
        input,
    }
}

impl Helper for Book {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        let names: Vec<&str> = self.all.iter().map(|s| s.name.as_str()).collect();
        let files = self.all.iter().any(|s| !s.files.is_empty());
        // The words around them count too, so this is on the safe side.
        let long = self.all.iter().any(|s| s.text.len() > self.at_once() / 2);
        if names.is_empty() { vec![] } else { vec![offer(&names, files, long)] }
    }

    fn plan(&self, _: &str, args: &Value, _: &Scope) -> tools::Result<Plan> {
        let name = args["name"].as_str().unwrap_or("");
        Ok(Plan::new(
            Access::Free,
            match wanted(args) {
                Some(file) => format!("Read {file} of the skill {name}"),
                None => format!("Read the skill {name}"),
            },
        ))
    }

    fn run<'a>(&'a self, _: &'a str, args: &'a Value, plan: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            let skill = self.get(args["name"].as_str().unwrap_or(""))?;
            let desk = &self.desk;
            let Some(name) = wanted(args) else {
                let texts = &desk.words().texts;
                let mut told = Told::of(&skill, starts_programs(desk, scope));
                let whole = told.words(texts, "skill");
                // Whatever else is asked for: whoever has read only some lines of them does not know what to do.
                if whole.len() <= self.at_once() {
                    return Ok(Output::new(&plan.summary, whole));
                }
                told.text = part(&told.text, &json!({ "start_line": args["start_line"] }))?.1;
                return Ok(Output::new(&plan.summary, told.words(texts, "skill")));
            };
            // Whoever asks for a file that is not there may not have read the instructions either.
            let advice = |f: Failure| Failure {
                message: format!("{} Without \"file\" you get its instructions.", f.message),
                ..f
            };
            let path = skill.find(&name).map_err(advice)?;
            if path.is_dir() {
                let its = skill.files.iter().map(|f| f.path.as_str()).filter(|f| f.starts_with(&format!("{name}/")));
                let its = its.take(NAMED).collect::<Vec<_>>().join(", ");
                return Err(Failure::invalid(format!("\"{name}\" is a folder. In it are {its}.")));
            }
            let text = tokio::task::spawn_blocking(move || {
                let bytes =
                    std::fs::read(&path).map_err(|e| Failure::failed(format!("\"{name}\" cannot be read: {e}")))?;
                document_text(&name, bytes)
            });
            let text = text.await.map_err(|e| Failure::failed(e.to_string()))??;
            let text = if text.len() > self.at_once() { part(&text, args)?.1 } else { text };
            Ok(Output::new(&plan.summary, text))
        })
    }
}

impl SkillFiles for Book {
    fn find(&self, skill: &str, file: &str) -> tools::Result<PathBuf> {
        self.get(skill)?.find(file)
    }

    fn hide(&self, text: String) -> String {
        let own = self.desk.skills.folder.join("");
        let of_projects = self.all.iter().filter(|s| s.place.is_some());
        let places =
            of_projects.map(|s| (s.folder.clone(), format!("skill:{}", s.name))).chain([(own, "skill:".into())]);
        places.fold(text, |text, (place, name)| {
            let place = place.to_string_lossy();
            // Also as programs write it into JSON, and with the other slashes.
            let forms = [place.replace('\\', "\\\\"), place.to_string(), place.replace('\\', "/")];
            forms.iter().fold(text, |text, form| if text.contains(form) { text.replace(form, &name) } else { text })
        })
    }
}
