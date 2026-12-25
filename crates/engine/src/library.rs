//! What is known about a project: its files in a search index, and notes that outlive a conversation.
//! The search goes by words (BM25). Names in code are also indexed in their parts, so "user name" finds getUserName.

use crate::chats::match_words;
use crate::projects::Project;
use crate::toolbox::{Helper, Offer, Scope, Work};
use domain::clock::{SECOND, SharedClock};
use domain::ids::new_id;
use domain::tokens::estimate_text;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;
use store::{Connection, Db, Error, Result, params};
use tokio_util::sync::CancellationToken;
use tools::path::may_hold_secrets;
use tools::{Access, Category, Failure, Output, Plan, SideEffect, Workspace, document_text, hash, walk};

const MOST_FILES: usize = 20_000;
const MOST_TEXT: u64 = 600 * 1024;
const MOST_DOCUMENT: u64 = 20 * 1024 * 1024;
const PIECE: usize = 1_800;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct IndexReport {
    pub files: usize,
    pub changed: usize,
    pub removed: usize,
    /// Too large, not text, or probably holding passwords.
    pub skipped: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub path: String,
    pub first_line: i64,
    pub last_line: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub id: String,
    pub project_id: Option<String>,
    pub kind: String,
    pub text: String,
    pub source: Option<String>,
    pub pinned: bool,
    pub updated_at: i64,
}

pub const NOTE_KINDS: [&str; 7] = ["decision", "requirement", "constraint", "convention", "file", "bug", "note"];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NoteInput {
    pub kind: Option<String>,
    pub text: Option<String>,
    pub pinned: Option<bool>,
}

pub struct Library {
    db: Arc<Db>,
    clock: SharedClock,
    /// Projects that are being read, and when each was read last.
    busy: Mutex<HashMap<String, Option<i64>>>,
}

fn is_document(ext: &str) -> bool {
    matches!(ext, "pdf" | "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm" | "odt" | "ods" | "odp")
}

/// Files that are made by programs and only drown the ones people wrote.
fn worth_reading(name: &str, ext: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let made = name.ends_with(".min.js")
        || name.ends_with(".min.css")
        || name.ends_with("-lock.json")
        || name.ends_with(".lock")
        || matches!(name.as_str(), "pnpm-lock.yaml" | "npm-shrinkwrap.json" | "go.sum");
    let not_text = matches!(
        ext,
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "avif"
            | "ico"
            | "bmp"
            | "svg"
            | "psd"
            | "ai"
            | "mp3"
            | "mp4"
            | "mov"
            | "wav"
            | "ogg"
            | "webm"
            | "zip"
            | "gz"
            | "xz"
            | "7z"
            | "rar"
            | "tar"
            | "exe"
            | "dll"
            | "so"
            | "dylib"
            | "lib"
            | "a"
            | "o"
            | "obj"
            | "pdb"
            | "class"
            | "jar"
            | "wasm"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "eot"
            | "db"
            | "sqlite"
            | "sqlite3"
            | "map"
            | "bin"
            | "dat"
            | "pyc"
    );
    !made && !not_text
}

/// "getUserName" and "user_name" in their parts.
fn parts_of(word: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut now = String::new();
    let mut before = ' ';
    for c in word.chars() {
        let edge = c == '_' || (before.is_lowercase() && c.is_uppercase());
        if edge && !now.is_empty() {
            out.push(std::mem::take(&mut now));
        }
        if c != '_' {
            now.extend(c.to_lowercase());
        }
        before = c;
    }
    if !now.is_empty() {
        out.push(now);
    }
    if out.len() < 2 { vec![] } else { out.into_iter().filter(|p| p.chars().count() > 1).collect() }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty())
}

struct Piece {
    first: usize,
    last: usize,
    title: String,
    text: String,
}

/// Cuts a file into pieces that end where a thought ends: at an empty line, a heading or the start of something new.
fn pieces(path: &str, text: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut now = String::new();
    let mut first = 1;
    let mut heading = String::new();
    let mut finish = |now: &mut String, first: usize, last: usize, heading: &str| {
        if now.trim().is_empty() {
            now.clear();
            return;
        }
        let parts: BTreeSet<String> = words(now).flat_map(parts_of).collect();
        let parts: Vec<String> = parts.into_iter().take(80).collect();
        let place: Vec<String> = words(path).flat_map(|w| parts_of(w).into_iter().chain([w.to_lowercase()])).collect();
        out.push(Piece {
            first,
            last,
            title: format!("{path} {} {heading} {}", place.join(" "), parts.join(" ")),
            text: std::mem::take(now),
        });
    };
    let mut n = 0;
    for line in text.lines() {
        n += 1;
        let line: String = if line.len() > 1_000 { line.chars().take(1_000).collect() } else { line.to_string() };
        let starts_new =
            line.starts_with('#') || (line.starts_with(|c: char| c.is_alphabetic()) && now.ends_with("\n\n"));
        let full = now.len() + line.len() > PIECE;
        if full || (starts_new && now.len() > PIECE / 2) {
            finish(&mut now, first, n - 1, &heading);
            first = n;
        }
        if line.starts_with('#') && line.trim_start_matches('#').starts_with(' ') {
            heading = line.trim_start_matches('#').trim().chars().take(120).collect();
        }
        now.push_str(&line);
        now.push('\n');
    }
    finish(&mut now, first, n, &heading);
    out
}

fn note(r: &store::rusqlite::Row) -> store::rusqlite::Result<Note> {
    Ok(Note {
        id: r.get("id")?,
        project_id: r.get("project_id")?,
        kind: r.get("kind")?,
        text: r.get("text")?,
        source: r.get("source")?,
        pinned: r.get("pinned")?,
        updated_at: r.get("updated_at")?,
    })
}

fn wanted(c: &Connection, project_id: &str) -> Result<bool> {
    let sql = "SELECT json_extract(settings_json, '$.no_index') FROM projects WHERE id = ?1";
    let off: Option<Option<bool>> = store::optional(c.prepare_cached(sql)?.query_row([project_id], |r| r.get(0)))?;
    Ok(off.is_some_and(|off| off != Some(true)))
}

impl Library {
    pub fn new(db: Arc<Db>, clock: SharedClock) -> Self {
        Self { db, clock, busy: Mutex::default() }
    }

    /// Reads what changed in the folder since the last time. Slow for a new project, so never call it where something waits.
    pub fn refresh(&self, project_id: &str, w: &Workspace, cancel: &CancellationToken) -> Result<Option<IndexReport>> {
        {
            let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
            let now = self.clock.now();
            match busy.get(project_id) {
                // Somebody is at it, or was a moment ago.
                Some(None) => return Ok(None),
                Some(Some(at)) if now - at < 5 * SECOND => return Ok(None),
                _ => busy.insert(project_id.to_string(), None),
            };
        }
        let result = self.read_folder(project_id, w, cancel);
        let now = self.clock.now();
        self.busy.lock().unwrap_or_else(|e| e.into_inner()).insert(project_id.to_string(), Some(now));
        result.map(Some)
    }

    /// Whether the user wants the files of this project to be read. Asked anew every time, because a job goes on with what
    /// it knew at its beginning.
    pub fn may_read(&self, project_id: &str) -> Result<bool> {
        self.db.read(|c| wanted(c, project_id))
    }

    /// Forgets the files of projects where the user does not want them to be read. Earlier versions read some anyway.
    pub fn forget_unwanted(&self) -> Result<usize> {
        self.db.write(|tx| {
            let unwanted = "SELECT id FROM projects WHERE json_extract(settings_json, '$.no_index')";
            Ok(tx.execute(&format!("DELETE FROM documents WHERE project_id IN ({unwanted})"), [])?)
        })
    }

    fn read_folder(&self, project_id: &str, w: &Workspace, cancel: &CancellationToken) -> Result<IndexReport> {
        if !self.may_read(project_id)? {
            return Ok(IndexReport::default());
        }
        let mut known: HashMap<String, (String, i64, i64, String)> = self.db.read(|c| {
            let mut s =
                c.prepare("SELECT path, id, size, modified_at, content_hash FROM documents WHERE project_id = ?1")?;
            let rows = s.query_map([project_id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let mut report = IndexReport::default();
        for f in walk(w.root(), None, cancel).filter(|f| !f.is_dir && !f.is_link) {
            let shown = w.show(&f.path);
            let name = f.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let ext = f.path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            let document = is_document(&ext);
            let too_large = f.size > if document { MOST_DOCUMENT } else { MOST_TEXT };
            if may_hold_secrets(&f.path) || !worth_reading(&name, &ext) || too_large || report.files >= MOST_FILES {
                report.skipped += 1;
                continue;
            }
            let modified = modified_at(&f.path);
            let old = known.remove(&shown);
            if old.as_ref().is_some_and(|o| o.1 == f.size as i64 && o.2 == modified) {
                report.files += 1;
                continue;
            }
            let Ok(bytes) = std::fs::read(&f.path) else {
                report.skipped += 1;
                continue;
            };
            let content = hash(&bytes);
            if let Some((id, _, _, before)) = &old
                && *before == content
            {
                self.db.write(|tx| {
                    Ok(tx.execute("UPDATE documents SET modified_at = ?2 WHERE id = ?1", params![id, modified])?)
                })?;
                report.files += 1;
                continue;
            }
            // A document that cannot be read is written down without pieces, so that it is not tried every time.
            let text = document_text(&shown, bytes).ok();
            if text.is_none() {
                report.skipped += 1;
            } else {
                report.files += 1;
                report.changed += 1;
            }
            let pieces = text.map(|t| pieces(&shown, &t)).unwrap_or_default();
            let id = new_id("doc");
            let goes_on = self.db.write(|tx| {
                if !wanted(tx, project_id)? {
                    return Ok(false);
                }
                tx.prepare_cached("DELETE FROM documents WHERE project_id = ?1 AND path = ?2")?.execute(params![project_id, shown])?;
                tx.prepare_cached("INSERT INTO documents(id, project_id, path, mime, size, modified_at, content_hash, indexed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?
                    .execute(params![id, project_id, shown, ext, f.size as i64, modified, content, self.clock.now()])?;
                let mut s = tx.prepare_cached("INSERT INTO document_chunks(document_id, project_id, first_line, last_line, title, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
                for p in &pieces {
                    s.execute(params![id, project_id, p.first as i64, p.last as i64, p.title, p.text])?;
                }
                Ok(true)
            })?;
            // The user switched it off in the meantime. What was read until then is deleted by whoever did that.
            if !goes_on {
                return Ok(report);
            }
        }
        if !cancel.is_cancelled() {
            // What is left was not seen in the folder any more.
            report.removed = known.len();
            self.db.write(|tx| {
                let mut s = tx.prepare_cached("DELETE FROM documents WHERE id = ?1")?;
                for (id, ..) in known.values() {
                    s.execute([id])?;
                }
                Ok(())
            })?;
        }
        Ok(report)
    }

    /// The pieces that fit the words best, at most two of the same file.
    pub fn search(&self, project_id: &str, query: &str, limit: usize) -> Result<Vec<Hit>> {
        let mut all: Vec<String> = words(query).filter(|w| w.chars().count() > 1).map(str::to_lowercase).collect();
        let more: Vec<String> = words(query).flat_map(parts_of).collect();
        all.extend(more);
        let query = match_words(&all.join(" "), false);
        if query.is_empty() {
            return Ok(vec![]);
        }
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT d.path, c.first_line, c.last_line, c.text FROM document_chunks_fts JOIN document_chunks c ON c.n = document_chunks_fts.rowid
                 JOIN documents d ON d.id = c.document_id WHERE document_chunks_fts MATCH ?1 AND c.project_id = ?2
                 ORDER BY bm25(document_chunks_fts, 2.0, 1.0) LIMIT ?3",
            )?;
            let mut rows = s.query(params![query, project_id, (limit * 4) as i64])?;
            let mut out: Vec<Hit> = Vec::new();
            while let Some(r) = rows.next()? {
                let hit = Hit { path: r.get(0)?, first_line: r.get(1)?, last_line: r.get(2)?, text: r.get(3)? };
                if out.len() < limit && out.iter().filter(|h| h.path == hit.path).count() < 2 {
                    out.push(hit);
                }
            }
            Ok(out)
        })
    }

    pub fn size(&self, project_id: &str) -> Result<(i64, i64)> {
        self.db.read(|c| {
            Ok(c.query_row(
                "SELECT (SELECT count(*) FROM documents WHERE project_id = ?1), (SELECT count(*) FROM document_chunks WHERE project_id = ?1)",
                [project_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
    }

    pub fn clear(&self, project_id: &str) -> Result<()> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner()).remove(project_id);
        self.db.write(|tx| {
            tx.execute("DELETE FROM documents WHERE project_id = ?1", [project_id])?;
            Ok(())
        })
    }

    // Notes --------------------------------------------------------------------------------------

    /// None: notes that hold everywhere.
    pub fn notes(&self, project_id: Option<&str>) -> Result<Vec<Note>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT * FROM memories WHERE project_id IS ?1 ORDER BY pinned DESC, updated_at DESC, n DESC",
            )?;
            Ok(s.query_map([project_id], note)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn add_note(&self, project_id: Option<&str>, input: &NoteInput, source: &str) -> Result<Note> {
        let text = input.text.as_deref().unwrap_or("").trim();
        if text.is_empty() {
            return Err(Error::other("The note is empty."));
        }
        let kind = input.kind.as_deref().filter(|k| NOTE_KINDS.contains(k)).unwrap_or("note");
        if let Some(same) = self.notes(project_id)?.into_iter().find(|n| n.text == text) {
            return Ok(same);
        }
        let id = new_id("note");
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO memories(id, project_id, kind, text, source, pinned, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![id, project_id, kind, text, source, input.pinned.unwrap_or(false), now],
            )?;
            Ok(())
        })?;
        self.note(&id)
    }

    fn note(&self, id: &str) -> Result<Note> {
        let found =
            self.db.read(|c| store::optional(c.query_row("SELECT * FROM memories WHERE id = ?1", [id], note)))?;
        found.ok_or_else(|| Error::other("This note is no longer there."))
    }

    pub fn change_note(&self, id: &str, input: &NoteInput) -> Result<Note> {
        let old = self.note(id)?;
        let text = input.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&old.text);
        let kind = input.kind.as_deref().filter(|k| NOTE_KINDS.contains(k)).unwrap_or(&old.kind);
        self.db.write(|tx| {
            tx.execute(
                "UPDATE memories SET text = ?2, kind = ?3, pinned = ?4, updated_at = ?5 WHERE id = ?1",
                params![id, text, kind, input.pinned.unwrap_or(old.pinned), self.clock.now()],
            )?;
            Ok(())
        })?;
        self.note(id)
    }

    pub fn remove_note(&self, id: &str) -> Result<()> {
        self.db.write(|tx| {
            tx.execute("DELETE FROM memories WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// The notes that belong in a request: the pinned ones, then the others that fit the words, up to so many tokens.
    pub fn notes_for(&self, project_id: Option<&str>, query: &str, tokens: u32) -> Result<Vec<Note>> {
        let mut all = self.notes(None)?;
        if project_id.is_some() {
            all.extend(self.notes(project_id)?);
        }
        let cost = |n: &Note| estimate_text(&n.text) + 4;
        if all.iter().map(cost).sum::<u32>() > tokens {
            let asked: BTreeSet<String> =
                words(query).map(str::to_lowercase).filter(|w| w.chars().count() > 2).collect();
            let fit = |n: &Note| {
                let hits = words(&n.text).filter(|w| asked.contains(&w.to_lowercase())).count();
                (n.pinned, hits)
            };
            all.sort_by_key(|n| std::cmp::Reverse(fit(n)));
        }
        let mut left = tokens;
        all.retain(|n| {
            let c = cost(n);
            let fits = c <= left;
            left -= if fits { c } else { 0 };
            fits
        });
        Ok(all)
    }
}

fn modified_at(path: &Path) -> i64 {
    let time = path.metadata().and_then(|m| m.modified()).ok();
    time.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

/// The first two levels of a folder, so that a model knows where it is.
pub fn overview(w: &Workspace) -> String {
    const MOST: usize = 70;
    let cancel = CancellationToken::new();
    let mut lines = Vec::new();
    let mut more = 0;
    for f in walk(w.root(), Some(2), &cancel).take(5_000) {
        if lines.len() < MOST {
            lines.push(format!("{}{}", w.show(&f.path), if f.is_dir { "/" } else { "" }))
        } else {
            more += 1
        }
    }
    if more > 0 {
        lines.push(format!("… and {more} more"));
    }
    if lines.is_empty() { "(empty)".into() } else { lines.join("\n") }
}

const SEARCH: &str = "retrieve_relevant_context";

/// The library as tools for a model.
pub struct Shelves {
    pub library: Arc<Library>,
    pub project: Arc<Project>,
    /// The agents work in a copy. The index stays that of the user's own files.
    pub changed: bool,
}

pub fn offers() -> Vec<Offer> {
    let object = |required: &[&str], properties: Value| json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false });
    let base = Offer {
            name: SEARCH.into(),
            title: "Find relevant parts".into(),
            description: "Finds the parts of the project's files that fit a question best, by meaning-bearing words. Quicker than reading files one by one when you do not know where something is.".into(),
            category: Category::Documents,
            access: Access::Read,
            side_effect: SideEffect::ReadOnly,
            timeout_ms: 60_000,
            idempotent: true,
            needs_project: true,
            returns: "Pieces of files with their path and line numbers.".into(),
            source: "built in".into(),
            input: object(
                &["query"],
                json!({ "query": { "type": "string", "description": "What you are looking for, with the words that probably stand there." },
                        "max_results": { "type": "integer", "minimum": 1, "maximum": 20, "description": "How many pieces. Usually 6." } }),
            ),
        };
    let remember = Offer {
            name: "remember".into(),
            title: "Keep a note".into(),
            description: "Keeps a short note about this project for later conversations, such as a decision and its reason. Only for things that stay true.".into(),
            access: Access::Commit,
            side_effect: SideEffect::ChangesFiles,
            timeout_ms: 5_000,
            returns: "A confirmation.".into(),
            input: object(
                &["kind", "text"],
                json!({ "kind": { "type": "string", "enum": NOTE_KINDS, "description": "What it is." },
                        "text": { "type": "string", "maxLength": 1_000, "description": "The note in one or two sentences." } }),
            ),
            ..base.clone()
        };
    vec![base, remember]
}

impl Helper for Shelves {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        let searches = !self.project.settings.no_index;
        offers().into_iter().filter(|o| searches || o.name != SEARCH).collect()
    }

    fn plan(&self, name: &str, args: &Value, _: &Scope) -> tools::Result<Plan> {
        Ok(match name {
            "remember" => {
                let mut plan =
                    Plan::new(Access::Commit, format!("Keep a note: {}", args["text"].as_str().unwrap_or("")));
                plan.details = args.clone();
                plan
            }
            _ => {
                Plan::new(Access::Read, format!("Look for \"{}\" in the project", args["query"].as_str().unwrap_or("")))
            }
        })
    }

    fn run<'a>(&'a self, name: &'a str, args: &'a Value, _: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            let own = |e: Error| Failure::failed(e.to_string());
            if name == "remember" {
                let input = NoteInput {
                    kind: args["kind"].as_str().map(Into::into),
                    text: args["text"].as_str().map(Into::into),
                    pinned: None,
                };
                self.library.add_note(Some(&self.project.id), &input, "agent").map_err(own)?;
                return Ok(Output::new("Kept a note", "The note is kept."));
            }
            let query = args["query"].as_str().unwrap_or("").to_string();
            let most = args["max_results"].as_u64().unwrap_or(6) as usize;
            let (library, id, cancel) = (self.library.clone(), self.project.id.clone(), scope.cancel.clone());
            let w = scope.workspace.clone().ok_or_else(|| Failure::refused("There is no project folder."))?;
            if !library.may_read(&id).map_err(own)? {
                return Err(Failure::refused(
                    "The user has switched off the search index of this project. Look for files by their names and by the text in them instead.",
                ));
            }
            let copy = self.changed;
            let hits = tokio::task::spawn_blocking(move || {
                if !copy {
                    library.refresh(&id, &w, &cancel)?;
                }
                library.search(&id, &query, most)
            })
            .await
            .map_err(|e| Failure::failed(e.to_string()))?
            .map_err(own)?;
            let text = hits
                .iter()
                .map(|h| format!("{}:{}-{}\n{}", h.path, h.first_line, h.last_line, h.text))
                .collect::<Vec<_>>()
                .join("\n");
            let text = if hits.is_empty() { "Nothing in the project fits these words.".into() } else { text };
            Ok(Output { untrusted: true, ..Output::new(format!("{} places found", hits.len()), text) })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::ProjectInput;
    use crate::testkit::Lab;

    fn read(lab: &Lab, project: &str, w: &Workspace) -> IndexReport {
        // Past the pause between two looks.
        lab.library.busy.lock().unwrap().clear();
        lab.library.refresh(project, w, &CancellationToken::new()).unwrap().unwrap()
    }

    #[tokio::test]
    async fn finds_the_right_place_and_keeps_up_with_changes() {
        let lab = Lab::empty();
        let filler: String = (0..200).map(|i| format!("fn helper_{i}() {{ work({i}); }}\n\n")).collect();
        let scope = lab.project(
            &[
                ("src/auth.rs", &format!("{filler}/// Checks the password of somebody who signs in.\nfn verifyUserPassword(name: &str) -> bool {{\n    compare(name)\n}}\n")),
                ("docs/tea.md", "# Tea\n\nGreen tea needs 80 degrees.\n\n# Coffee\n\nCoffee needs 92 degrees.\n"),
                ("node_modules/x/index.js", "password password password"),
                (".env", "PASSWORD=hunter2"),
                ("app.min.js", "password"),
                ("logo.png", "password"),
            ],
            "ASK_BEFORE_WRITE",
        );
        let (id, w) = (scope.project.as_ref().unwrap().id.clone(), scope.workspace.clone().unwrap());
        assert_eq!(read(&lab, &id, &w), IndexReport { files: 2, changed: 2, removed: 0, skipped: 3 });
        assert_eq!(read(&lab, &id, &w).changed, 0, "nothing is read twice");
        let hits = lab.library.search(&id, "where is the user password checked?", 5).unwrap();
        assert!(
            hits[0].path == "src/auth.rs" && hits[0].text.contains("verifyUserPassword") && hits[0].first_line > 300,
            "{hits:?}"
        );
        assert!(hits.iter().all(|h| !h.text.contains("hunter2")));
        assert_eq!(lab.library.search(&id, "How hot for coffee?", 1).unwrap()[0].path, "docs/tea.md");
        assert!(lab.library.search(&id, "?! \" * ( AND", 5).unwrap().is_empty());
        std::fs::write(w.root().join("docs/tea.md"), "# Juice\n").unwrap();
        std::fs::remove_file(w.root().join("src/auth.rs")).unwrap();
        let report = read(&lab, &id, &w);
        assert_eq!((report.changed, report.removed), (1, 1));
        assert!(lab.library.search(&id, "coffee password", 5).unwrap().is_empty());
        assert_eq!(lab.library.size(&id).unwrap(), (1, 1));
        assert!(overview(&w).contains("docs/tea.md"));
    }

    fn switch(lab: &Lab, project: &Project, off: bool) -> Project {
        let settings = json!({ "no_index": off }).as_object().cloned();
        lab.projects.change(&project.id, &ProjectInput { settings, ..Default::default() }).unwrap()
    }

    #[tokio::test]
    async fn nothing_is_read_where_the_user_does_not_want_it() {
        let lab = Lab::empty();
        let files = [("a.png", "tea"), ("tea.md", "# Tea\n\nGreen tea needs 80 degrees.\n")];
        let scope = lab.project(&files, "ASK_BEFORE_WRITE");
        let (project, w) = (scope.project.clone().unwrap(), scope.workspace.clone().unwrap());
        let shelves =
            |project: Project| Shelves { library: lab.library.clone(), project: Arc::new(project), changed: false };
        let names = |s: &Shelves| s.offers(&scope).into_iter().map(|o| o.name).collect::<Vec<_>>();
        // A job that began before the switch was thrown still has the tool.
        let early = shelves(switch(&lab, &project, false));
        assert_eq!(names(&early), [SEARCH, "remember"]);
        assert_eq!(names(&shelves(switch(&lab, &project, true))), ["remember"]);
        let args = json!({ "query": "How hot for green tea?" });
        let plan = early.plan(SEARCH, &args, &scope).unwrap();
        let said = early.run(SEARCH, &args, &plan, &scope).await.unwrap_err();
        assert!(said.message.contains("switched off the search index"), "{said:?}");
        assert_eq!(read(&lab, &project.id, &w), IndexReport::default(), "no file is even looked at");
        assert_eq!(lab.library.size(&project.id).unwrap(), (0, 0));
        switch(&lab, &project, false);
        assert_eq!(read(&lab, &project.id, &w).files, 1);
        // What an earlier version has read in such a project goes as well.
        assert_eq!(lab.library.forget_unwanted().unwrap(), 0);
        switch(&lab, &project, true);
        assert_eq!(lab.library.forget_unwanted().unwrap(), 1);
        assert_eq!(lab.library.size(&project.id).unwrap(), (0, 0));
    }

    #[tokio::test]
    async fn reading_stops_when_the_user_switches_it_off() {
        let lab = Lab::empty();
        let files: Vec<(String, String)> = (0..400).map(|i| (format!("{i}.md"), format!("# Tea {i}\n"))).collect();
        let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
        let scope = lab.project(&files, "ASK_BEFORE_WRITE");
        let (project, w) = (scope.project.clone().unwrap(), scope.workspace.clone().unwrap());
        let (library, id) = (lab.library.clone(), project.id.clone());
        let reader = std::thread::spawn(move || library.refresh(&id, &w, &CancellationToken::new()).unwrap().unwrap());
        while lab.library.size(&project.id).unwrap().0 == 0 {
            std::thread::yield_now();
        }
        switch(&lab, &project, true);
        lab.library.clear(&project.id).unwrap();
        let report = reader.join().unwrap();
        assert!(report.files < 400, "it went on to the end");
        assert_eq!(lab.library.size(&project.id).unwrap(), (0, 0));
    }

    #[test]
    fn names_are_found_by_their_parts() {
        assert_eq!(parts_of("getUserName"), ["get", "user", "name"]);
        assert_eq!(parts_of("max_output_tokens"), ["max", "output", "tokens"]);
        assert!(parts_of("plain").is_empty() && parts_of("___").is_empty());
        let text = "a\n".repeat(3_000);
        let all = pieces("x.txt", &text);
        assert!(
            all.len() > 2
                && all[0].first == 1
                && all.windows(2).all(|p| p[0].last + 1 == p[1].first)
                && all.last().unwrap().last == 3_000
        );
        assert!(pieces("x.txt", "").is_empty());
    }

    #[test]
    fn notes_that_fit_come_first_when_room_is_short() {
        let lab = Lab::empty();
        let p = lab.project(&[], "ASK_BEFORE_WRITE").project.unwrap();
        let add = |text: &str, pinned: bool, project: Option<&str>| {
            let input = NoteInput { text: Some(text.into()), pinned: Some(pinned), ..Default::default() };
            lab.library.add_note(project, &input, "you").unwrap()
        };
        add("Payments go through Stripe only.", false, Some(&p.id));
        add("The colour is blue.", false, Some(&p.id));
        add("Always answer in British English.", true, None);
        let same = add("The colour is blue.", false, Some(&p.id));
        assert_eq!(lab.library.notes(Some(&p.id)).unwrap().len(), 2, "the same note is kept once");
        let texts = |tokens| -> Vec<String> {
            lab.library
                .notes_for(Some(&p.id), "How do payments work?", tokens)
                .unwrap()
                .into_iter()
                .map(|n| n.text)
                .collect()
        };
        assert_eq!(texts(1_000).len(), 3);
        assert_eq!(texts(24), ["Always answer in British English.", "Payments go through Stripe only."]);
        lab.library.change_note(&same.id, &NoteInput { kind: Some("decision".into()), ..Default::default() }).unwrap();
        lab.library.remove_note(&same.id).unwrap();
        assert!(lab.library.change_note(&same.id, &NoteInput::default()).is_err());
        assert!(lab.library.add_note(None, &NoteInput::default(), "you").is_err());
    }
}
