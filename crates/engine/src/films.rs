//! Videos that are cut here: which films there are, the files they are made of, and every state they have been in. What a
//! film is and what FFmpeg is told stands in the crate `film`, and what goes on for one meanwhile in `films/work.rs`.

mod asked;
mod said;
#[cfg(test)]
mod tests;
mod work;

pub use asked::{Cutter, EDIT, tools};
pub use work::{Export, Task, Waits};

use crate::hub::Hub;
use crate::media::Media;
use crate::shelf::Shelf;
use domain::clock::SharedClock;
use domain::ids::{new_id, new_secret};
use film::change::{RATES, SHAPES};
use film::lines::shown;
use film::{Cut, File, Kind, Wish, apply, ffmpeg, run};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;
use store::rusqlite::{self, Connection, Row};
use store::{Db, optional, params};
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};
use work::State;

/// So many states of a film can be gone back to.
const STEPS: i64 = 200;
const LONGEST_TITLE: usize = 120;
/// How the files of a film are named. Clips, titles and sounds are called c1, t2 and s3, so those letters are left out.
const LETTERS: &str = "abdefghijklmnopqruvwxyz";
/// The wave of a file, a byte for every point.
const WAVE: &str = "wave";
/// What the window may play and show of a file.
pub const SHOWN: [&str; 5] = ["preview.mp4", "preview.jpg", "preview.m4a", ffmpeg::STRIP, WAVE];

/// Words of lines: language, line, text.
pub type Lines = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Debug, Clone, Serialize)]
pub struct Film {
    pub id: String,
    pub title: String,
    pub conversation_id: Option<String>,
    pub step: i64,
    pub made: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A file of a film, as it stands in the app's books.
#[derive(Debug, Clone)]
pub struct Source {
    pub facts: File,
    pub path: String,
    pub artifact_id: Option<String>,
    stamp: String,
    pub ready: bool,
    pub problem: Option<String>,
}

/// A film with everything that belongs to it.
#[derive(Debug, Clone)]
pub struct Opened {
    pub film: Film,
    pub cut: Cut,
    pub sources: Vec<Source>,
}

impl Opened {
    pub fn files(&self) -> Vec<File> {
        self.sources.iter().map(|s| s.facts.clone()).collect()
    }
    pub fn source(&self, letter: &str) -> Result<&Source> {
        let found = self.sources.iter().find(|s| s.facts.letter == letter);
        found.ok_or_else(|| Failure::new(FailureKind::NotFound, format!("The film has no file {letter}.")))
    }
}

/// Where a file for a film comes from.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Found {
    pub path: Option<String>,
    /// Something out of the gallery.
    pub artifact_id: Option<String>,
}

pub struct Films {
    db: Arc<Db>,
    clock: SharedClock,
    hub: Arc<Hub>,
    shelf: Shelf,
    media: Arc<Media>,
    /// Each film has a folder of its own in here, with a small copy of every file. All of it can be made again.
    folder: PathBuf,
    state: Mutex<State>,
    /// FFmpeg takes the whole processor, so one thing is done after the other.
    turn: tokio::sync::Mutex<()>,
    closed: CancellationToken,
}

const FILM: &str = "id, title, conversation_id, step, made, created_at, updated_at FROM films";

fn read_film(r: &Row) -> rusqlite::Result<Film> {
    Ok(Film {
        id: r.get(0)?,
        title: r.get(1)?,
        conversation_id: r.get(2)?,
        step: r.get(3)?,
        made: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

fn load(c: &Connection, id: &str) -> store::Result<Option<Opened>> {
    let film = optional(c.prepare_cached(&format!("SELECT {FILM} WHERE id = ?1"))?.query_row([id], read_film))?;
    let Some(film) = film else { return Ok(None) };
    let sql = "SELECT cut_json FROM film_steps WHERE film_id = ?1 AND n = ?2";
    let cut: String = c.prepare_cached(sql)?.query_row(params![id, film.step], |r| r.get(0))?;
    let sql = "SELECT letter, path, artifact_id, stamp, ready, problem, facts_json FROM film_files WHERE film_id = ?1 ORDER BY rowid";
    let mut all = c.prepare_cached(sql)?;
    let rows = all.query_map([id], |r| {
        let facts: String = r.get(6)?;
        let source = Source {
            facts: File { letter: r.get(0)?, ..Default::default() },
            path: r.get(1)?,
            artifact_id: r.get(2)?,
            stamp: r.get(3)?,
            ready: r.get(4)?,
            problem: r.get(5)?,
        };
        Ok((source, facts))
    })?;
    let mut sources = Vec::new();
    for row in rows {
        let (mut source, facts) = row?;
        source.facts = File { letter: source.facts.letter, ..serde_json::from_str(&facts)? };
        sources.push(source);
    }
    Ok(Some(Opened { film, cut: serde_json::from_str(&cut)?, sources }))
}

fn faulty(e: store::Error) -> Failure {
    Failure::failed(e.to_string())
}

fn stopped() -> Failure {
    Failure::new(FailureKind::Cancelled, "Stopped.")
}

fn gone() -> Failure {
    Failure::new(FailureKind::NotFound, "This video is no longer in the list.")
}

fn titled(text: &str) -> String {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST_TITLE).collect();
    if text.is_empty() { "Video".into() } else { text }
}

/// The size of a file and when it was changed last.
fn stamp(path: &Path) -> std::io::Result<String> {
    let about = std::fs::metadata(path)?;
    let at = about.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Ok(format!("{} {at}", about.len()))
}

/// A film has the shape of its first video, and as many pictures a second.
fn like(file: &File, cut: &mut Cut) {
    let of = |w: u32, h: u32| (f64::from(w.max(1)) / f64::from(h.max(1))).ln();
    let far = |s: &(&str, u32, u32)| (of(s.1, s.2) - of(file.width, file.height)).abs();
    if let Some(shape) = SHAPES.iter().min_by(|a, b| far(a).total_cmp(&far(b))) {
        (cut.width, cut.height) = (shape.1, shape.2);
    }
    if file.kind == Kind::Video {
        let far = |rate: u32| (f64::from(rate) - file.fps).abs();
        cut.fps = RATES.into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(cut.fps);
    }
}

/// Lines that are there already count more than those a model has just written: somebody may have corrected them.
fn add_lines(cut: &mut Cut, lines: &Lines) {
    for (language, texts) in lines {
        let all = cut.says.entry(language.clone()).or_default();
        for (line, text) in texts {
            all.entry(line.clone()).or_insert_with(|| text.clone());
        }
    }
}

impl Films {
    pub fn new(db: Arc<Db>, clock: SharedClock, hub: Arc<Hub>, shelf: Shelf, media: Arc<Media>, data: &Path) -> Self {
        Self {
            db,
            clock,
            hub,
            shelf,
            media,
            folder: data.join("film"),
            state: Mutex::default(),
            turn: Default::default(),
            closed: CancellationToken::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the program for it is here.
    pub fn can_cut(&self) -> bool {
        self.media.cutter().is_ok()
    }

    // Which there are -------------------------------------------------------------------------------

    fn find(&self, rest: &str, with: &str) -> Result<Option<Film>> {
        let sql = format!("SELECT {FILM} {rest}");
        self.db.read(|c| optional(c.prepare_cached(&sql)?.query_row([with], read_film))).map_err(faulty)
    }
    pub fn get(&self, id: &str) -> Result<Film> {
        self.find("WHERE id = ?1", id)?.ok_or_else(gone)
    }
    /// The film beside this chat.
    pub fn of_conversation(&self, id: &str) -> Result<Option<Film>> {
        self.find("WHERE conversation_id = ?1", id)
    }
    pub fn open(&self, id: &str) -> Result<Opened> {
        self.db.read(|c| load(c, id)).map_err(faulty)?.ok_or_else(gone)
    }

    /// Everything for the page with the list, the last one that was changed first.
    pub fn list(&self) -> Result<Vec<Value>> {
        let rows = self.db.read(|c| {
            let sql = "SELECT f.id, f.title, f.conversation_id, f.step, f.made, f.created_at, f.updated_at, s.cut_json,
                              (SELECT count(*) FROM film_files x WHERE x.film_id = f.id),
                              (SELECT json_extract(x.facts_json, '$.kind') FROM film_files x
                               WHERE x.film_id = f.id AND x.letter = json_extract(s.cut_json, '$.clips[0].file'))
                       FROM films f JOIN film_steps s ON s.film_id = f.id AND s.n = f.step ORDER BY f.updated_at DESC, f.rowid DESC";
            let mut s = c.prepare_cached(sql)?;
            let all =
                s.query_map([], |r| Ok((read_film(r)?, r.get::<_, String>(7)?, r.get::<_, i64>(8)?, r.get::<_, Option<String>>(9)?)))?;
            Ok(all.collect::<rusqlite::Result<Vec<_>>>()?)
        });
        let shown = rows.map_err(faulty)?.into_iter().map(|(film, cut, files, kind)| {
            let cut: Cut = serde_json::from_str(&cut).unwrap_or_default();
            let cover = cut.clips.first().map(|c| c.file.clone());
            json!({ "film": film, "long": cut.long(), "width": cut.width, "height": cut.height, "files": files, "cover": cover, "cover_kind": kind })
        });
        Ok(shown.collect())
    }

    pub fn begin(&self, title: &str, conversation_id: Option<&str>) -> Result<Film> {
        let (id, now, title) = (new_id("film"), self.clock.now(), titled(title));
        let cut = serde_json::to_string(&Cut::default()).map_err(|e| Failure::failed(e.to_string()))?;
        let there = "SELECT count(*) FROM films WHERE conversation_id = ?1";
        let done = self.db.write(|tx| {
            if tx.query_row(there, [conversation_id], |r| r.get::<_, i64>(0))? > 0 {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO films(id, title, conversation_id, step, created_at, updated_at) VALUES (?1, ?2, ?3, 0, ?4, ?4)",
                params![id, title, conversation_id, now],
            )?;
            tx.execute(
                "INSERT INTO film_steps(film_id, n, who, what, cut_json, created_at) VALUES (?1, 0, 'you', 'Began', ?2, ?3)",
                params![id, cut, now],
            )?;
            Ok(true)
        });
        if !done.map_err(faulty)? {
            return Err(Failure::refused("This chat has a video already. Begin another one in a new chat."));
        }
        self.hub.changed("films");
        self.get(&id)
    }

    fn update(&self, id: &str, set: &str, value: Option<&str>) -> Result<()> {
        let sql = format!("UPDATE films SET {set} = ?2, updated_at = ?3 WHERE id = ?1");
        let now = self.clock.now();
        let found = self.db.write(|tx| Ok(tx.execute(&sql, params![id, value, now])?)).map_err(faulty)?;
        self.hub.changed("films");
        if found == 0 { Err(gone()) } else { Ok(()) }
    }
    pub fn rename(&self, id: &str, title: &str) -> Result<()> {
        self.update(id, "title", Some(&titled(title)))
    }
    /// The chat that stands beside it from now on.
    pub fn set_chat(&self, id: &str, conversation_id: &str) -> Result<()> {
        self.update(id, "conversation_id", Some(conversation_id))
    }

    /// Takes it out of the list. The files it was made of stay, and so do finished videos.
    pub fn delete(&self, id: &str) -> Result<()> {
        self.get(id)?;
        self.stop_all_of(id);
        self.db.write(|tx| Ok(tx.execute("DELETE FROM films WHERE id = ?1", [id])?)).map_err(faulty)?;
        let _ = std::fs::remove_dir_all(self.folder.join(id));
        self.hub.changed("films");
        Ok(())
    }

    // Its files -------------------------------------------------------------------------------------

    /// Where the small copy of a file lies, and what else was made of it.
    fn folder(&self, id: &str, letter: &str) -> PathBuf {
        self.folder.join(id).join(letter)
    }
    /// Whether the window has something to play.
    fn is_here(&self, id: &str, source: &Source) -> bool {
        source.ready && self.folder(id, &source.facts.letter).join(ffmpeg::small_copy(source.facts.kind)).is_file()
    }
    /// Whether the same file still lies there. Another one may have taken its name.
    fn is_same(&self, source: &Source) -> bool {
        self.path_of(source).ok().and_then(|p| stamp(&p).ok()).is_none_or(|now| now == source.stamp)
    }
    fn path_of(&self, source: &Source) -> Result<PathBuf> {
        let path = match &source.artifact_id {
            Some(id) => self.shelf.path(id).ok(),
            None => Some(PathBuf::from(&source.path)).filter(|p| p.is_file()),
        };
        path.ok_or_else(|| {
            let why = if source.artifact_id.is_some() {
                format!("{} is no longer in the gallery.", source.facts.name)
            } else {
                format!("{} is no longer there. Put it back to this place: {}", source.facts.name, source.path)
            };
            Failure::new(FailureKind::NotFound, why)
        })
    }

    /// Asks FFmpeg what a file holds.
    async fn look_into(&self, path: &Path, name: &str) -> Result<File> {
        let (_, probe) = self.media.cutter()?;
        let folder = path.parent().unwrap_or(path);
        let answer = run::ask(&probe, ffmpeg::probe(path), folder).await?;
        ffmpeg::read_probe(name, &answer).map_err(Failure::invalid)
    }

    /// Adds a file and puts it at the end of the film. The original is only ever read. Gives back its letter, and what has
    /// happened in words.
    pub async fn add(&self, id: &str, from: &Found, who: &str) -> Result<(String, String)> {
        let (path, name, artifact) = match (&from.artifact_id, &from.path) {
            (Some(artifact), _) => {
                let found = self.shelf.get(artifact).map_err(faulty)?;
                (self.shelf.path(artifact).map_err(faulty)?, found.name, Some(artifact.clone()))
            }
            (None, Some(path)) => {
                let path = PathBuf::from(path.trim().trim_matches('"'));
                if !path.is_absolute() || !path.is_file() {
                    let shown = path.display();
                    return Err(Failure::new(FailureKind::NotFound, format!("There is no file \"{shown}\".")));
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                (path, name, None)
            }
            (None, None) => return Err(Failure::invalid("Say which file.")),
        };
        let own = |e: std::io::Error| Failure::failed(format!("{name} cannot be read: {e}"));
        let stamp = stamp(&path).map_err(own)?;
        let shown = path.to_string_lossy().into_owned();
        let known = self.open(id)?;
        let same = |s: &&Source| s.artifact_id == artifact && (artifact.is_some() || s.path == shown);
        let letter = match known.sources.iter().find(same).filter(|s| s.stamp == stamp) {
            Some(source) => source.facts.letter.clone(),
            None => {
                let facts = self.look_into(&path, &name).await?;
                self.put(id, &facts, &shown, artifact.as_deref(), &stamp)?
            }
        };
        let said = self.change(id, who, &Lines::new(), |o| {
            let file = o.sources.iter().find(|s| s.facts.letter == letter).map(|s| s.facts.clone()).unwrap_or_default();
            let mut cut = o.cut.clone();
            if cut.clips.is_empty() {
                if file.kind == Kind::Sound {
                    return Ok((
                        cut,
                        vec![format!("{name} is there as {letter}. It is heard once the film has a picture")],
                    ));
                }
                like(&file, &mut cut);
            }
            apply(&cut, &o.files(), &[Wish { act: "add".into(), file: Some(letter.clone()), ..Default::default() }])
        })?;
        Ok((letter, said.join(". ")))
    }

    /// Writes a file down under the next letter.
    fn put(&self, id: &str, facts: &File, path: &str, artifact: Option<&str>, stamp: &str) -> Result<String> {
        let (facts_json, now) = (json!(facts).to_string(), self.clock.now());
        let letter = self.db.write(|tx| {
            let count: i64 = tx.query_row("SELECT count(*) FROM film_files WHERE film_id = ?1", [id], |r| r.get(0))?;
            let n = count as usize;
            let of = |n: usize| LETTERS.chars().nth(n % LETTERS.len()).unwrap_or('a');
            let letter = match n / LETTERS.len() {
                0 => of(n).to_string(),
                before => format!("{}{}", of(before - 1), of(n)),
            };
            tx.execute(
                "INSERT INTO film_files(film_id, letter, path, artifact_id, stamp, ready, facts_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7)",
                params![id, letter, path, artifact, stamp, facts_json, now],
            )?;
            Ok(letter)
        });
        letter.map_err(faulty)
    }

    /// Writes down what was found out about a file. What others have found out about it meanwhile stays.
    fn note(&self, id: &str, letter: &str, change: impl FnOnce(&mut Source)) -> Result<()> {
        let done = self.db.write(|tx| {
            let Some(opened) = load(tx, id)? else { return Ok(false) };
            let Some(mut source) = opened.sources.into_iter().find(|s| s.facts.letter == letter) else {
                return Ok(false);
            };
            change(&mut source);
            tx.execute(
                "UPDATE film_files SET stamp = ?3, ready = ?4, problem = ?5, facts_json = ?6 WHERE film_id = ?1 AND letter = ?2",
                params![id, letter, source.stamp, source.ready, source.problem, serde_json::to_string(&source.facts)?],
            )?;
            Ok(true)
        });
        if done.map_err(faulty)? { Ok(()) } else { Err(gone()) }
    }

    // Changes ---------------------------------------------------------------------------------------

    /// Changes the film as it is at this moment, whoever has changed it before. All of it is one step that can be taken back.
    fn change(
        &self,
        id: &str,
        who: &str,
        lines: &Lines,
        work: impl FnOnce(&Opened) -> std::result::Result<(Cut, Vec<String>), String>,
    ) -> Result<Vec<String>> {
        let now = self.clock.now();
        let done = self.db.write(|tx| {
            let Some(mut opened) = load(tx, id)? else { return Ok(Err(gone())) };
            let before = opened.cut.clone();
            add_lines(&mut opened.cut, lines);
            let (cut, said) = match work(&opened) {
                Ok(done) => done,
                Err(why) => return Ok(Err(Failure::invalid(why))),
            };
            if cut == before {
                return Ok(Ok(said));
            }
            let step = opened.film.step + 1;
            tx.execute(
                "DELETE FROM film_steps WHERE film_id = ?1 AND (n >= ?2 OR n < ?2 - ?3)",
                params![id, step, STEPS],
            )?;
            tx.execute(
                "INSERT INTO film_steps(film_id, n, who, what, cut_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, step, who, said.join(". "), serde_json::to_string(&cut)?, now],
            )?;
            tx.execute("UPDATE films SET step = ?2, updated_at = ?3 WHERE id = ?1", params![id, step, now])?;
            Ok(Ok(said))
        });
        let said = done.map_err(faulty)??;
        self.hub.changed("films");
        Ok(said)
    }

    /// Does what the window or a model asks for. `lines`: texts in other languages that belong to it.
    pub fn apply(&self, id: &str, wishes: &[Wish], lines: &Lines, who: &str) -> Result<Vec<String>> {
        self.change(id, who, lines, |o| apply(&o.cut, &o.files(), wishes))
    }

    /// Shows the film as it was after this step. Nothing is lost by that until something new is changed.
    pub fn go_to(&self, id: &str, step: i64) -> Result<()> {
        let now = self.clock.now();
        let sql = "UPDATE films SET step = ?2, updated_at = ?3 WHERE id = ?1 AND EXISTS (SELECT 1 FROM film_steps WHERE film_id = ?1 AND n = ?2)";
        if self.db.write(|tx| Ok(tx.execute(sql, params![id, step, now])?)).map_err(faulty)? == 0 {
            self.get(id)?;
            return Err(Failure::new(FailureKind::NotFound, "The app has not kept this step."));
        }
        self.hub.changed("films");
        Ok(())
    }

    /// One state back or forward from the one that is shown now. The window may be a moment behind, so it does not say
    /// from which one. At the end nothing happens.
    pub fn go_by(&self, id: &str, steps: i64) -> Result<()> {
        let now = self.clock.now();
        let sql = "UPDATE films SET step = step + ?2, updated_at = ?3 WHERE id = ?1 AND EXISTS (SELECT 1 FROM film_steps WHERE film_id = ?1 AND n = films.step + ?2)";
        if self.db.write(|tx| Ok(tx.execute(sql, params![id, steps, now])?)).map_err(faulty)? == 0 {
            return self.get(id).map(drop);
        }
        self.hub.changed("films");
        Ok(())
    }

    // For the window --------------------------------------------------------------------------------

    /// An address under which the window can play the small copies of a film. A player cannot send a key along, so the
    /// address itself is one. `device`: the other device that asks, which may be put out later.
    pub fn ticket(&self, id: &str, device: Option<&str>) -> String {
        let mut state = self.state();
        let same = |t: &&work::Ticket| t.film == id && t.device.as_deref() == device;
        if let Some(ticket) = state.tickets.iter().find(same) {
            return ticket.key.clone();
        }
        let key = new_secret("play");
        state.tickets.push(work::Ticket { key: key.clone(), film: id.into(), device: device.map(Into::into) });
        key
    }
    /// The file behind such an address, and for which device it was made.
    pub fn behind(&self, ticket: &str, letter: &str, name: &str) -> Option<(PathBuf, Option<String>)> {
        let known = SHOWN.contains(&name) && !letter.is_empty() && letter.bytes().all(|b| b.is_ascii_lowercase());
        let (film, device) = {
            let state = self.state();
            let found = state.tickets.iter().find(|t| t.key == ticket).filter(|_| known)?;
            (found.film.clone(), found.device.clone())
        };
        Some((self.folder(&film, letter).join(name), device))
    }

    /// Everything the editor shows.
    pub fn view(&self, id: &str, device: Option<&str>) -> Result<Value> {
        let o = self.open(id)?;
        let steps = self.db.read(|c| {
            let sql = "SELECT n, who, what, created_at FROM film_steps WHERE film_id = ?1 ORDER BY n";
            let mut s = c.prepare_cached(sql)?;
            let one = |r: &Row| {
                Ok(json!({ "n": r.get::<_, i64>(0)?, "who": r.get::<_, String>(1)?, "what": r.get::<_, String>(2)?, "at": r.get::<_, i64>(3)? }))
            };
            Ok(s.query_map([id], one)?.collect::<rusqlite::Result<Vec<Value>>>()?)
        });
        let files: Vec<Value> = o
            .sources
            .iter()
            .map(|s| {
                let f = &s.facts;
                let spoken = f.spoken.as_ref().map(|s| json!({ "language": s.language, "lines": s.lines.len() }));
                json!({
                    "letter": f.letter, "name": f.name, "kind": f.kind, "long": f.long, "width": f.width, "height": f.height,
                    "sound": f.sound, "scenes": f.scenes, "spoken": spoken, "path": s.path, "stills": ffmpeg::stills(f.long),
                    "ready": self.is_here(id, s) && self.is_same(s), "problem": s.problem, "missing": self.path_of(s).is_err(),
                })
            })
            .collect();
        let languages = languages(&o);
        let cut = {
            // The lines are given as they are shown, so nobody needs them twice.
            let mut cut = json!(o.cut);
            cut["says"] = json!(o.cut.says.iter().map(|(l, all)| (l.clone(), all.len())).collect::<BTreeMap<_, _>>());
            cut
        };
        let (work, problems) = self.state().shown(id);
        Ok(json!({
            "film": o.film, "cut": cut, "long": o.cut.long(), "files": files, "languages": languages,
            "lines": shown(&o.cut, &o.files(), &languages), "steps": steps.map_err(faulty)?, "work": work, "problems": problems,
            "play": self.ticket(id, device), "layout": ffmpeg::LAYOUT, "rates": RATES,
            "shapes": SHAPES.map(|(name, width, height)| json!({ "name": name, "width": width, "height": height })),
            "point": film::loud::POINT,
        }))
    }
}

/// The languages that are spoken in it, and then every other one of which there are lines.
fn languages(o: &Opened) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let spoken = o.sources.iter().filter_map(|s| s.facts.spoken.as_ref()).map(|s| &s.language);
    for language in spoken.chain(&o.cut.subtitles.show).chain(o.cut.says.keys()) {
        if !out.contains(language) {
            out.push(language.clone());
        }
    }
    out
}
