//! Brings skills in from files and folders, and packs the user's own ones for other programs and computers. Nothing is
//! written before the user has seen what would come.

use super::format::Sheet;
use super::{
    File, LEFT_OUT, MOST_BYTES, MOST_FILES, SHEET, Skill, Skills, ask_again, files_in, in_use, inside, is_name,
    too_much,
};
use crate::export::Zip;
use serde::Serialize;
use std::path::Path;
use store::{Error, Result};
use tools::hash;
use tools::path::{A_MOMENT, good_name, move_to};

/// All skills of one file together, which may be a whole collection.
const ALL_FILES: usize = 5_000;
const ALL_BYTES: u64 = 100 << 20;
/// Whoever picks a folder far too high up gets an answer soon.
const LOOKED_AT: usize = if cfg!(test) { 300 } else { 20_000 };
/// While one takes the place of another, both lie beside it under such names, and so does one that is on its way out.
const NEW: &str = ".new-";
const OLD: &str = ".old-";
pub(super) const GONE: &str = ".gone-";

pub enum Source<'a> {
    /// A zip file, or a single SKILL.md.
    File {
        name: &'a str,
        bytes: &'a [u8],
    },
    Folder(&'a Path),
}

/// A skill that could come in.
#[derive(Debug, Clone, Serialize)]
pub struct Found {
    #[serde(flatten)]
    pub skill: Skill,
    /// Its instructions, so that the user can read what models will be told.
    pub text: String,
    /// There is one with this name. It would go.
    pub replaces: bool,
    /// Exactly this one is here already.
    pub same: bool,
    /// What the user should know before they say yes.
    pub warnings: Vec<String>,
    /// There are signs in it that nobody can see, so reading it is not enough to know what it says.
    pub hides: bool,
    #[serde(skip)]
    content: Vec<(String, Vec<u8>)>,
}

/// A folder with a SKILL.md: its name, and its files or why they cannot be had.
type Raw = (String, std::result::Result<Vec<(String, Vec<u8>)>, String>);

/// A name as the format wants it: "PDF Forms" becomes "pdf-forms".
fn as_name(text: &str) -> String {
    let words = text.to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), " ");
    let name = words.split_whitespace().collect::<Vec<_>>().join("-");
    name[..name.len().min(64)].trim_end_matches('-').to_string()
}

fn last(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}

/// The outermost folders with a SKILL.md, each with a "/" at its end. An empty one stands for all of it.
fn roots<'a>(sheets: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut all: Vec<&str> = sheets.filter_map(|s| s.strip_suffix(SHEET)).collect();
    all.retain(|r| r.is_empty() || r.ends_with('/'));
    all.sort_by_key(|r| (r.matches('/').count(), *r));
    let mut out: Vec<String> = Vec::new();
    for root in all {
        if !out.iter().any(|o| root.starts_with(o.as_str())) {
            out.push(root.into());
        }
    }
    out
}

fn is_left_out(path: &str) -> bool {
    path.split('/').any(|p| LEFT_OUT.contains(&p))
}

fn in_a_file(name: &str, bytes: &[u8]) -> Result<Vec<Raw>> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    if !bytes.starts_with(b"PK") {
        if tools::decode(bytes).is_none() {
            return Err(Error::other(format!("This is neither a zip file nor a {SHEET}.")));
        }
        return Ok(vec![(name.into(), Ok(vec![(SHEET.into(), bytes.to_vec())]))]);
    }
    let failed = |e: tools::Failure| Error::other(e.message);
    // Some programs on Windows write their own slashes.
    let slashes = |name: &str| name.replace('\\', "/");
    let is_sheet = |name: &str| last(&slashes(name)) == SHEET && !is_left_out(&slashes(name));
    let sheets = tools::unpack(bytes, ALL_FILES, ALL_BYTES, is_sheet).map_err(failed)?;
    let sheets: Vec<String> = sheets.iter().map(|(name, _)| slashes(name)).collect();
    let roots = roots(sheets.iter().map(String::as_str));
    let wanted =
        |name: &str| roots.iter().any(|r| slashes(name).starts_with(r.as_str())) && !is_left_out(&slashes(name));
    let all = tools::unpack(bytes, ALL_FILES, ALL_BYTES, wanted).map_err(failed)?;
    let mut out: Vec<Raw> =
        roots.iter().map(|root| (if root.is_empty() { name } else { last(root) }.into(), Ok(vec![]))).collect();
    for (name, bytes) in all {
        let name = slashes(&name);
        let Some(at) = roots.iter().position(|r| name.starts_with(r.as_str())) else { continue };
        if let Ok(files) = &mut out[at].1 {
            files.push((name[roots[at].len()..].to_string(), bytes));
            if files.len() > MOST_FILES + 1 || files.iter().map(|f| f.1.len() as u64).sum::<u64>() > MOST_BYTES {
                out[at].1 = Err(too_much());
            }
        }
    }
    Ok(out)
}

fn in_a_folder(folder: &Path) -> Result<Vec<Raw>> {
    let mut out = Vec::new();
    let mut open = std::collections::VecDeque::from([(folder.to_path_buf(), 0)]);
    let mut looked = 0;
    while let Some((folder, depth)) = open.pop_front() {
        if folder.join(SHEET).is_file() {
            let files = files_in(&folder).and_then(|files| {
                let names = std::iter::once(SHEET.to_string()).chain(files.into_iter().map(|f| f.path));
                let read = |name: String| {
                    let bytes = std::fs::read(inside(&folder, &name));
                    bytes.map(|b| (name.clone(), b)).map_err(|e| format!("{name} cannot be read: {e}."))
                };
                names.map(read).collect::<std::result::Result<Vec<_>, _>>()
            });
            out.push((folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), files));
            continue;
        }
        let entries = std::fs::read_dir(&folder);
        let entries = if depth == 0 {
            entries?
        } else if let Ok(e) = entries {
            e
        } else {
            continue;
        };
        for entry in entries.flatten() {
            looked += 1;
            if looked > LOOKED_AT {
                let why = "There is too much in this folder. Pick the folder of the skill, or the one in which your skills lie.";
                return Err(Error::other(why));
            }
            let left_out = LEFT_OUT.iter().any(|l| entry.file_name() == *l);
            // The folder that was picked can hold links to skills that lie elsewhere. Deeper ones are not followed.
            let is_folder =
                entry.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && depth == 0 && entry.path().is_dir()));
            if is_folder && !left_out && depth < 6 {
                open.push_back((entry.path(), depth + 1));
            }
        }
    }
    Ok(out)
}

/// Signs that nobody sees. The two that join letters are left out: emoji and some languages need them.
fn cannot_be_seen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{feff}' | '\u{e0000}'..='\u{e01ef}')
}

fn is_a_program(path: &str) -> bool {
    let known = "bat cjs cmd com dll exe jar js lua mjs msi php pl ps1 py rb sh ts vbs wsf";
    let ending = last(path).rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    path.starts_with("scripts/") || ending.is_some_and(|e| known.split(' ').any(|k| k == e))
}

/// Some names, and how many there are besides.
fn some(names: &[&str]) -> String {
    let more = names.len().saturating_sub(3);
    let first = names[..names.len() - more].join(", ");
    if more > 0 { format!("{first} and {more} more") } else { first }
}

/// Those of its texts that have signs in them which nobody can see.
fn hidden_in(content: &[(String, Vec<u8>)]) -> Vec<&str> {
    let hides = |(path, bytes): &&(String, Vec<u8>)| {
        path.to_lowercase().ends_with(".md")
            && String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').contains(cannot_be_seen)
    };
    content.iter().filter(hides).map(|f| f.0.as_str()).collect()
}

/// What the user should know about a skill before they say yes to it.
fn to_know(skill: &Skill, content: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut out = Vec::new();
    let programs: Vec<&str> = skill.files.iter().map(|f| f.path.as_str()).filter(|p| is_a_program(p)).collect();
    if !programs.is_empty() {
        out.push(format!("It brings programs that a model can run: {}.", some(&programs)));
    }
    let hidden = hidden_in(content);
    if !hidden.is_empty() {
        let hidden = some(&hidden);
        out.push(format!("There are signs in it that nobody can see. They can hide instructions: {hidden}."));
    }
    if !skill.tools.is_empty() {
        let tools = &skill.tools;
        out.push(format!("It wants to use tools without asking you: {tools}. The app does not allow that."));
    }
    out
}

/// What lies in the folder of a skill and does not count as a part of it: what programs put there, and links.
fn beside_it(folder: &Path) -> Vec<String> {
    let (mut out, mut open) = (Vec::new(), vec![(folder.to_path_buf(), String::new())]);
    while let Some((folder, before)) = open.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{before}{name}");
            if kind.is_symlink() || (kind.is_dir() && LEFT_OUT.contains(&name.as_str())) {
                out.push(path);
            } else if kind.is_dir() && open.len() < MOST_FILES {
                open.push((entry.path(), format!("{path}/")));
            }
        }
    }
    out.sort();
    out
}

/// The same for one that lies in a project, where the app copies nothing and so leaves nothing out.
pub(super) fn warnings(skill: &Skill) -> Vec<String> {
    let files =
        in_a_folder(&skill.folder).ok().and_then(|all| all.into_iter().next()).and_then(|(_, files)| files.ok());
    let mut out = to_know(skill, &files.unwrap_or_default());
    let beside = beside_it(&skill.folder);
    if !beside.is_empty() {
        let beside: Vec<&str> = beside.iter().map(String::as_str).collect();
        out.push(format!(
            "There is more in its folder that is not shown here, and that can change without a new question: {}.",
            some(&beside)
        ));
    }
    out
}

impl Skills {
    /// What would come in. Nothing is written yet.
    pub fn read(&self, from: &Source) -> Result<Vec<Found>> {
        let raw = match from {
            Source::File { name, bytes } => in_a_file(name, bytes)?,
            Source::Folder(folder) => in_a_folder(folder)?,
        };
        let mut out: Vec<Found> = Vec::new();
        for (folder, files) in raw {
            let found = self.look_at(&folder, files);
            match out.iter_mut().find(|f| f.skill.name == found.skill.name) {
                Some(first) if !found.skill.name.is_empty() => {
                    let word = "There is another one with this name in it, which is left out.".to_string();
                    if !first.warnings.contains(&word) {
                        first.warnings.push(word);
                    }
                }
                _ => out.push(found),
            }
        }
        if out.is_empty() {
            return Err(Error::other(format!("There is no skill in it. A skill is a folder with a file {SHEET}.")));
        }
        out.sort_by(|a, b| a.skill.name.cmp(&b.skill.name));
        Ok(out)
    }

    fn look_at(&self, folder: &str, files: std::result::Result<Vec<(String, Vec<u8>)>, String>) -> Found {
        let mut skill = Skill::default();
        let (mut content, problem) = match files {
            Ok(files) => (files, None),
            Err(why) => (vec![], Some(why)),
        };
        let bad: Vec<String> = content
            .iter()
            .filter(|(p, _)| !p.split('/').all(|n| good_name(n) && n != ".."))
            .map(|f| f.0.clone())
            .collect();
        content.retain(|(path, _)| !bad.contains(path));
        content.sort_by(|a, b| (a.0 != SHEET, &a.0).cmp(&(b.0 != SHEET, &b.0)));
        let sheet = content.first().filter(|f| f.0 == SHEET).map(|f| f.1.clone()).unwrap_or_default();
        let read = skill.take(&sheet);
        skill.problem = problem.or(read.as_ref().err().cloned());
        let given = Sheet::read(&tools::decode(&sheet).unwrap_or_default()).map(|s| s.line("name")).unwrap_or_default();
        let given = if given.is_empty() { folder.to_string() } else { given };
        skill.name =
            [given.as_str(), folder, "skill"].into_iter().map(as_name).find(|n| !n.is_empty()).unwrap_or_default();
        if let Ok(mut sheet) = read
            && sheet.line("name") != skill.name
        {
            // Other programs refuse a skill whose folder has another name.
            sheet.set("name", &skill.name);
            content[0].1 = sheet.write().into_bytes();
        }
        skill.files = content[content.len().min(1)..]
            .iter()
            .map(|(path, bytes)| File { path: path.clone(), size: bytes.len() as u64 })
            .collect();
        skill.size = content.iter().map(|(_, b)| b.len() as u64).sum();
        let all: String = content.iter().map(|(name, bytes)| format!("{name}\n{}\n", hash(bytes))).collect();
        let here = Some(&skill.name).filter(|n| is_name(n)).and_then(|n| self.own_one(n));
        let same = here.as_ref().is_some_and(|h| h.mark().is_ok_and(|m| m == hash(all.as_bytes())));
        let mut warnings = to_know(&skill, &content);
        if as_name(&given) == skill.name && given != skill.name {
            warnings.push(format!("It was called \"{}\".", tools::short(&given, 80)));
        }
        if !bad.is_empty() {
            let bad: Vec<&str> = bad.iter().map(String::as_str).collect();
            warnings.push(format!("Files whose names cannot be used here stay out: {}.", some(&bad)));
        }
        let hides = !hidden_in(&content).is_empty();
        Found { text: skill.text.clone(), skill, replaces: here.is_some(), same, warnings, hides, content }
    }

    /// Puts away what is left of an attempt that was cut off. The old one comes back if the new one never took its place.
    pub(super) fn tidy(&self) {
        for entry in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let place = name.strip_prefix(OLD).map(|n| self.folder.join(n)).filter(|p| !p.exists());
            if let Some(place) = place {
                let _ = move_to(&entry.path(), &place, A_MOMENT);
            } else if [NEW, OLD, GONE].iter().any(|sign| name.starts_with(sign)) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    /// Writes down those of them that the user has picked, and switches them on. Returns their names.
    pub fn bring(&self, from: &Source, names: &[String]) -> Result<Vec<String>> {
        let _one = self.one();
        let mut out = Vec::new();
        for found in self.read(from)?.into_iter().filter(|f| names.contains(&f.skill.name)) {
            let name = found.skill.name;
            if let Some(why) = found.skill.problem {
                return Err(Error::other(format!("The skill \"{name}\" cannot come in. {why}")));
            }
            // First all of it beside its place, then one swap. So there is always the old one or the new one.
            let (new, old) = (self.folder.join(format!("{NEW}{name}")), self.folder.join(format!("{OLD}{name}")));
            self.tidy();
            let written = found.content.iter().try_for_each(|(path, bytes)| {
                let path = inside(&new, path);
                std::fs::create_dir_all(path.parent().unwrap_or(&new))?;
                std::fs::write(path, bytes)
            });
            let place = self.folder.join(&name);
            let swapped = written.map_err(Error::from).and_then(|()| {
                if place.exists() {
                    move_to(&place, &old, A_MOMENT).map_err(|e| in_use(&e, &name))?;
                }
                Ok(move_to(&new, &place, A_MOMENT)?)
            });
            self.tidy();
            swapped?;
            self.put_on(&name)?;
            self.db.write(|tx| ask_again(tx, &name, None))?;
            out.push(name);
        }
        Ok(out)
    }

    /// The user's own ones in a zip file, as other programs read them, and the name of that file. No names: all of them.
    pub fn pack(&self, names: &[String]) -> Result<(String, Vec<u8>)> {
        let skills =
            if names.is_empty() { self.own() } else { names.iter().map(|n| self.get(n)).collect::<Result<_>>()? };
        let (mut zip, mut out) = (Zip::default(), Vec::new());
        for skill in &skills {
            for path in std::iter::once(SHEET).chain(skill.files.iter().map(|f| f.path.as_str())) {
                let bytes = std::fs::read(inside(&skill.folder, path))?;
                out.extend(zip.add(&format!("{}/{path}", skill.name), self.clock.now(), &bytes)?);
            }
        }
        out.extend(zip.end());
        let name = if let [one] = skills.as_slice() { one.name.as_str() } else { "skills" };
        Ok((format!("{name}.zip"), out))
    }
}
