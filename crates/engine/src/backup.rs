//! A copy of everything in one file, and the way back.
//!
//! The file is the database with two more tables: what the copy is, and the files that are kept beside the database. Any
//! program for SQLite can open it. Keys are not in it, because they are not in the database.
//!
//! The way back is taken at the next start, before anything is open. What is there now becomes a copy first. The new
//! database is finished under another name and takes the place of the old one in a single step, so that a cut in the
//! middle leaves either the old state or the new one.

use crate::local_models::{Runs, engine_setting};
use crate::media::Side;
use crate::settings::Settings;
use domain::brand::{VERSION, brand};
use domain::clock::{DAY, local_fields};
use domain::ids::new_id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use store::rusqlite::{Connection, OpenFlags};
use store::{Db, Error, Result, params};
use tools::path::{A_MINUTE, A_MOMENT, move_to};

/// The user's own texts.
const TEXTS: [&str; 5] = ["prompts.toml", "roles.toml", "kits.toml", "ums.toml", "benchmarks.toml"];
/// Folders in which everything is the user's own.
const OWN: [&str; 3] = ["providers", "benchmarks", "skills"];
/// Files of chats and jobs. Each has a name of its own, so one more does no harm.
const KEPT: &str = "artifacts";
/// Says at the next start which copy is to be brought back.
const NOTE: &str = "bring-back.json";
const BASE: &str = "app.db";
const FRESH: &str = "app.fresh.db";
const PART: &str = "bring-back.part";
/// The fingerprints of the copies that this app made here. See `foreign.rs` for what this decides.
const MADE: &str = "backups.json";
/// Copies that a step of an update made. Older ones help nobody.
const KEEP_UPDATES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The user asked for it.
    You,
    Itself,
    /// Made before another copy was brought back.
    Before,
    /// Made by an update that changes the shape of the data.
    Update,
}

impl Why {
    const ALL: [(Why, &str); 4] =
        [(Why::You, "you"), (Why::Itself, "itself"), (Why::Before, "before"), (Why::Update, "update")];
    fn word(self) -> &'static str {
        Self::ALL.iter().find(|(w, _)| *w == self).map_or("you", |(_, t)| t)
    }
    fn of(word: &str) -> Self {
        Self::ALL.iter().find(|(_, t)| *t == word).map_or(Why::You, |(w, _)| *w)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Backup {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub made_at: i64,
    pub why: Why,
    /// The version of the app that made it.
    pub version: String,
    pub conversations: i64,
    /// Files beside the database. None: this is only the database, and such files stay as they are.
    pub files: Option<i64>,
    /// Why it cannot be brought back, if so.
    pub problem: Option<String>,
    /// This app made it here. In a list this goes by size and time. Before it is brought back, the whole file is looked at.
    pub ours: bool,
}

/// What bringing one back has done.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Back {
    #[serde(flatten)]
    pub backup: Backup,
    /// What did not come along, because the file was not made here. In words for the user.
    pub left_out: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Made {
    hash: String,
    size: u64,
    made_at: i64,
}

/// Every copy made here. Without this list each file counts as one from elsewhere, which only costs a few questions.
fn made(data: &Path) -> Vec<Made> {
    let text = std::fs::read(data.join(MADE)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn note_made(data: &Path, file: &Path, made_at: i64) -> std::io::Result<()> {
    let mut all = made(data);
    all.push(Made { hash: tools::hash_file(file)?, size: std::fs::metadata(file)?.len(), made_at });
    let from = all.len().saturating_sub(1_000);
    let part = data.join(format!("{MADE}.part"));
    std::fs::write(&part, serde_json::to_vec(&all[from..])?)?;
    move_to(&part, &data.join(MADE), A_MOMENT)
}

/// Copies made by a step of an update lie in the app's own folder, where nothing is taken in from outside.
fn is_from_update(data: &Path, file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let real = |p: &Path| p.canonicalize().ok();
    name.starts_with("app.before-") && file.parent().and_then(real).is_some_and(|p| Some(p) == real(data))
}

fn nothing_of_ours() -> Error {
    Error::other(format!("This is not a backup of {}, or it is damaged.", brand().name))
}

fn walk(base: &Path, name: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(base.join(name)).into_iter().flatten().flatten() {
        let inner = format!("{name}/{}", entry.file_name().to_string_lossy());
        // A link is neither: it could lead anywhere.
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(base, &inner, out),
            Ok(t) if t.is_file() => out.push(inner),
            _ => {}
        }
    }
}

/// What is kept beside the database, as names inside the app's folder.
fn files(data: &Path) -> Vec<String> {
    let mut out: Vec<String> = TEXTS.iter().filter(|n| data.join(n).is_file()).map(|n| n.to_string()).collect();
    for folder in OWN.into_iter().chain([KEPT]) {
        walk(data, folder, &mut out);
    }
    out
}

/// A name out of a file that somebody else may have made. It must lead to one of the known places and nowhere else.
fn is_safe(name: &str) -> bool {
    let plain = |part: &str| {
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c.is_control() || r#"\:*?"<>|"#.contains(c))
    };
    let mut parts = name.split('/');
    let first = parts.next().unwrap_or_default();
    let known = if name.contains('/') { OWN.contains(&first) || first == KEPT } else { TEXTS.contains(&name) };
    known && name.split('/').all(plain) && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

fn blocked(e: &std::io::Error, path: &Path) -> Error {
    Error::other(tools::path::explain(e, path, &path.to_string_lossy()))
}

fn whole(c: &Connection) -> Result<()> {
    let answer: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if answer == "ok" { Ok(()) } else { Err(Error::other(format!("The file is damaged: {answer}"))) }
}

/// A moment as a part of a file's name.
fn stamp(ms: i64) -> String {
    let [year, month, day, hour, minute, second] = local_fields(ms);
    format!("{year:04}-{month:02}-{day:02}-{hour:02}{minute:02}{second:02}")
}

/// Where copies go when nobody says otherwise.
pub fn usual_folder(data: &Path) -> PathBuf {
    data.join("backups")
}

/// Makes a copy, also while the app is working.
pub fn make(db: &Db, data: &Path, folder: &Path, why: Why, now: i64) -> Result<Backup> {
    std::fs::create_dir_all(folder).map_err(|e| blocked(&e, folder))?;
    let part = folder.join(format!("{}.part", new_id("backup")));
    let made = write(db, data, &part, why, now).and_then(|()| {
        let stamp = stamp(now);
        let name = |n: u32| match n {
            1 => format!("{}-{stamp}.db", brand().slug),
            n => format!("{}-{stamp}-{n}.db", brand().slug),
        };
        let to = (1..).map(|n| folder.join(name(n))).find(|p| !p.exists()).unwrap_or_else(|| part.clone());
        move_to(&part, &to, A_MOMENT).map_err(|e| blocked(&e, &to))?;
        if let Err(e) = note_made(data, &to, now) {
            tracing::warn!("this backup will count as one from elsewhere: {e}");
        }
        read(data, &to)
    });
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

fn write(db: &Db, data: &Path, to: &Path, why: Why, now: i64) -> Result<()> {
    // The system says in words why a folder cannot be written. The database only says that it cannot open a file.
    std::fs::File::create(to).map_err(|e| blocked(&e, to))?;
    db.backup(to)?;
    let mut c = Connection::open(to)?;
    c.query_row("PRAGMA journal_mode = MEMORY", [], |_| Ok(()))?;
    let tx = c.transaction()?;
    tx.execute_batch(
        "CREATE TABLE backup_about(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
         CREATE TABLE backup_files(name TEXT PRIMARY KEY, content BLOB NOT NULL) STRICT;",
    )?;
    for (key, value) in [("made_at", now.to_string()), ("why", why.word().into()), ("version", VERSION.into())] {
        tx.execute("INSERT INTO backup_about(key, value) VALUES (?1, ?2)", [key, &value])?;
    }
    {
        let mut put = tx.prepare("INSERT INTO backup_files(name, content) VALUES (?1, ?2)")?;
        for name in files(data) {
            match std::fs::read(data.join(&name)) {
                Ok(bytes) => {
                    put.execute(params![name, bytes])?;
                }
                Err(e) => tracing::warn!("{name} is not in the backup: {e}"),
            }
        }
    }
    tx.commit()?;
    whole(&c)
}

/// Keeps a file that came from elsewhere beside the other copies, if it is one. `name` is what it was called there.
pub fn take_in(data: &Path, part: &Path, name: &str) -> Result<Backup> {
    check(data, part)?;
    let folder = usual_folder(data);
    let stem: String = name.trim_end_matches(".db").chars().map(|c| if plain_letter(c) { c } else { '-' }).collect();
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "backup" } else { &stem[..stem.len().min(80)] };
    let name = |n: u32| if n == 1 { format!("{stem}.db") } else { format!("{stem}-{n}.db") };
    let to = (1..).map(|n| folder.join(name(n))).find(|p| !p.exists()).unwrap_or_default();
    move_to(part, &to, A_MOMENT).map_err(|e| blocked(&e, &to))?;
    read(data, &to)
}

fn plain_letter(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// Looks at a file without changing it.
pub fn read(data: &Path, path: &Path) -> Result<Backup> {
    look(data, path, &made(data))
}

fn look(data: &Path, path: &Path, known: &[Made]) -> Result<Backup> {
    let there = std::fs::metadata(path).map_err(|_| Error::other("This file is not there."))?;
    let only_look = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c = Connection::open_with_flags(path, only_look).map_err(|_| nothing_of_ours())?;
    let has = |table: &str| {
        c.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |_| Ok(())).is_ok()
    };
    if !["settings", "conversations", "provider_accounts"].into_iter().all(has) {
        return Err(nothing_of_ours());
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let marked = has("backup_about");
    let about = |key: &str| {
        let read = |r: &store::rusqlite::Row| r.get::<_, String>(0);
        marked.then(|| c.query_row("SELECT value FROM backup_about WHERE key = ?1", [key], read).ok()).flatten()
    };
    let changed = there.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
    let shape = count("PRAGMA user_version");
    let problem = (shape > Db::LATEST)
        .then(|| "A newer version of the app made it. Update the app, then it can be brought back.".to_string());
    let made_at = about("made_at").and_then(|t| t.parse().ok()).unwrap_or(changed as i64);
    Ok(Backup {
        size: there.len(),
        made_at,
        ours: is_from_update(data, path) || known.iter().any(|m| (m.size, m.made_at) == (there.len(), made_at)),
        why: match about("why") {
            Some(word) => Why::of(&word),
            None if name.starts_with("app.before-") => Why::Update,
            None => Why::You,
        },
        version: about("version").unwrap_or_default(),
        conversations: count("SELECT count(*) FROM conversations"),
        files: has("backup_files").then(|| count("SELECT count(*) FROM backup_files")),
        problem,
        path: path.to_path_buf(),
        name,
    })
}

/// The same, and it has to be in good order.
pub fn check(data: &Path, path: &Path) -> Result<Backup> {
    let found = read(data, path)?;
    if let Some(problem) = found.problem {
        return Err(Error::other(problem));
    }
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    whole(&c)?;
    Ok(found)
}

/// All copies that can be found, the newest first. `folder`: the place the user chose for them.
pub fn list(data: &Path, folder: &Path) -> Vec<Backup> {
    let usual = usual_folder(data);
    let slug = format!("{}-", brand().slug);
    let in_folder = |folder: &Path, ours: &dyn Fn(&str) -> bool| -> Vec<PathBuf> {
        let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
        all.filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.ends_with(".db") && ours(&name)
        })
        .map(|e| e.path())
        .collect()
    };
    let mut paths = in_folder(&usual, &|_| true);
    if folder != usual {
        // This may be a folder full of other things.
        paths.extend(in_folder(folder, &|n| n.starts_with(&slug)));
    }
    paths.extend(in_folder(data, &|n| n.starts_with("app.before-")));
    let known = made(data);
    let mut out: Vec<Backup> = paths
        .iter()
        .map(|path| {
            look(data, path, &known).unwrap_or_else(|e| Backup {
                name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                size: std::fs::metadata(path).map_or(0, |m| m.len()),
                path: path.clone(),
                made_at: 0,
                why: Why::You,
                version: String::new(),
                conversations: 0,
                files: None,
                problem: Some(e.to_string()),
                ours: false,
            })
        })
        .collect();
    out.sort_by(|a, b| b.made_at.cmp(&a.made_at).then_with(|| b.name.cmp(&a.name)));
    out
}

/// The one to offer when the database itself cannot be read any more: the newest made here that is in good order.
pub fn newest_good(data: &Path) -> Option<Backup> {
    list(data, &usual_folder(data)).into_iter().find(|b| b.ours && check(data, &b.path).is_ok())
}

/// Whether it is time for the next one. 0 days: never.
pub fn is_due(all: &[Backup], every_days: u32, now: i64) -> bool {
    let counts = |b: &&Backup| b.ours && b.problem.is_none() && matches!(b.why, Why::You | Why::Itself);
    let last = all.iter().filter(counts).map(|b| b.made_at);
    every_days > 0 && last.max().is_none_or(|t| now - t >= i64::from(every_days) * DAY)
}

/// Removes old copies that nobody asked for. Those the user made or brought here stay.
pub fn prune(all: &[Backup], keep: usize) -> usize {
    let mut gone = 0;
    for (why, keep) in [(Why::Itself, keep.max(1)), (Why::Before, keep.max(1)), (Why::Update, KEEP_UPDATES)] {
        for old in all.iter().filter(|b| b.ours && b.why == why && b.problem.is_none()).skip(keep) {
            gone += usize::from(std::fs::remove_file(&old.path).is_ok());
        }
    }
    gone
}

// The way back ------------------------------------------------------------------------------------

/// Notes which copy is brought back at the next start.
pub fn plan(data: &Path, from: &Path) -> Result<Backup> {
    let found = check(data, from)?;
    std::fs::write(data.join(NOTE), json!({ "from": from, "tries": 0 }).to_string())?;
    Ok(found)
}

/// Does at the start what `plan` noted. Nothing may be open yet. None: there was nothing to do.
pub fn finish(data: &Path, now: i64) -> Option<std::result::Result<Back, String>> {
    let note = data.join(NOTE);
    let text = std::fs::read_to_string(&note).ok()?;
    let plan: Value = serde_json::from_str(&text).unwrap_or_default();
    let from = PathBuf::from(plan["from"].as_str().unwrap_or_default());
    let tries = plan["tries"].as_u64().unwrap_or(9) + 1;
    let result = if tries > 2 {
        Err(Error::other("The app was cut off twice while it did this."))
    } else {
        // An app that fails at every start would be worse than an old state.
        let counted = std::fs::write(&note, json!({ "from": from, "tries": tries }).to_string());
        counted.map_err(Error::Io).and_then(|()| bring(data, &from, now))
    };
    clear(data);
    let _ = std::fs::remove_file(&note);
    Some(result.map_err(|e| format!("The backup could not be brought back. {e} Everything is as it was before.")))
}

/// Takes away what a try left behind. The files go first: files that wait without a new database beside them mean that the
/// database was already exchanged.
fn clear(data: &Path) {
    let _ = std::fs::remove_dir_all(data.join(PART));
    for left in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(data.join(format!("{FRESH}{left}")));
    }
}

fn bring(data: &Path, from: &Path, now: i64) -> Result<Back> {
    let (base, fresh, part) = (data.join(BASE), data.join(FRESH), data.join(PART));
    let mut found = check(data, from)?;
    if part.is_dir() && !fresh.exists() {
        // The database was already exchanged when the last try was cut off.
        place(data, &part)?;
        return Ok(Back { backup: found, left_out: vec![] });
    }
    clear(data);

    // What is there now is kept, whatever state it is in.
    let old = if base.exists() { Db::open(&base).ok() } else { None };
    match &old {
        Some(old) => drop(make(old, data, &usual_folder(data), Why::Before, now)?),
        None => set_aside(data, now)?,
    }

    std::fs::copy(from, &fresh).map_err(|e| blocked(&e, &fresh))?;
    // Our own copy of it is looked at, which nobody can exchange any more.
    found.ours = is_from_update(data, from) || {
        let hash = tools::hash_file(&fresh)?;
        made(data).iter().any(|m| m.hash == hash)
    };
    // The copy of a file that may only be read may only be read as well.
    let mut rights = std::fs::metadata(&fresh)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(false);
    std::fs::set_permissions(&fresh, rights)?;
    if found.files.is_some() {
        std::fs::create_dir_all(&part)?;
        unpack(&fresh, &part)?;
    }
    let new = Db::open(&fresh)?;
    let mut left_out = Vec::new();
    if !found.ours {
        let today = old.as_ref().and_then(|o| o.setting::<Settings>("settings").ok().flatten()).unwrap_or_default();
        left_out = crate::foreign::tame(&new, &part, &today, now)?;
    } else if old.is_some() {
        learn(&new, &base, now)?;
    }
    new.close()?;
    // A step of an update made a copy of the copy.
    for entry in std::fs::read_dir(data)?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("app.fresh.before-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    match old {
        Some(old) => old.close()?,
        // What the broken one had not written yet must not get into the new one. It is among what was set aside.
        None => ["-wal", "-shm", "-journal"].iter().for_each(|left| {
            let _ = std::fs::remove_file(data.join(format!("{BASE}{left}")));
        }),
    }
    move_to(&fresh, &base, A_MINUTE)?;
    if part.is_dir() {
        place(data, &part)?;
    }
    Ok(Back { backup: found, left_out })
}

/// A database that cannot be opened cannot be copied in the usual way.
fn set_aside(data: &Path, now: i64) -> Result<()> {
    let to = data.join(format!("broken-{}", stamp(now)));
    for name in [BASE.to_string(), format!("{BASE}-wal"), format!("{BASE}-journal")] {
        if data.join(&name).exists() {
            std::fs::create_dir_all(&to)?;
            std::fs::copy(data.join(&name), to.join(&name))?;
        }
    }
    for name in files(data).iter().filter(|n| !n.starts_with(KEPT)) {
        let place = to.join(name);
        std::fs::create_dir_all(place.parent().unwrap_or(&to))?;
        std::fs::copy(data.join(name), place)?;
    }
    Ok(())
}

/// Takes the files out of the copy and makes a plain database of it.
fn unpack(fresh: &Path, part: &Path) -> Result<()> {
    let c = Connection::open(fresh)?;
    {
        let mut all = c.prepare("SELECT name, content FROM backup_files")?;
        let mut rows = all.query([])?;
        while let Some(row) = rows.next()? {
            let (name, content): (String, Vec<u8>) = (row.get(0)?, row.get(1)?);
            if !is_safe(&name) {
                return Err(Error::other(format!("It has a file with a name that is not allowed: {name}")));
            }
            let place = part.join(&name);
            std::fs::create_dir_all(place.parent().unwrap_or(part))?;
            std::fs::write(place, content)?;
        }
    }
    c.execute_batch("DROP TABLE backup_files; DROP TABLE backup_about; VACUUM;")?;
    Ok(())
}

/// Puts the files where they belong. Doing it twice does no harm.
fn place(data: &Path, part: &Path) -> Result<()> {
    let mut now = Vec::new();
    OWN.iter().for_each(|folder| walk(data, folder, &mut now));
    now.extend(TEXTS.iter().map(|t| t.to_string()));
    for name in now.iter().filter(|n| !part.join(n).exists() && data.join(n).exists()) {
        std::fs::remove_file(data.join(name))?;
        // An empty folder would still look like something of this name. One that is not empty stays by itself.
        for folder in Path::new(name).ancestors().skip(1).filter(|f| f.components().count() > 1) {
            let _ = std::fs::remove_dir(data.join(folder));
        }
    }
    for name in files(part) {
        let to = data.join(&name);
        std::fs::create_dir_all(to.parent().unwrap_or(data))?;
        std::fs::copy(part.join(&name), &to).map_err(|e| blocked(&e, &to))?;
    }
    Ok(())
}

/// A few things are known better by the state of today, and forgetting them would cost the user something: what is used of
/// the allowances, that a provider took money, that only free models may be used, what was forbidden since, and which yes
/// was taken back. The models on this computer and the programs that run them are no part of a copy, so what is known about
/// them stays too. So does who may reach the app from elsewhere, which PCs help each other, and what a bot has read and
/// said already. Nothing is made up for that was planned between the copy and today.
fn learn(new: &Db, today: &Path, now: i64) -> Result<()> {
    new.read(|c| Ok(c.execute("ATTACH DATABASE ?1 AS today", [today.to_string_lossy()])?))?;
    let done = new.write(|tx| {
        tx.execute_batch(
            "DELETE FROM main.quota_reservations WHERE bucket_id IN (SELECT id FROM today.quota_buckets);
             INSERT OR REPLACE INTO main.quota_buckets
               SELECT * FROM today.quota_buckets WHERE account_id IN (SELECT id FROM main.provider_accounts);
             INSERT INTO main.quota_reservations(reservation_id, bucket_id, request_id, reserved, settled, state, created_at, expires_at, settled_at)
               SELECT reservation_id, bucket_id, request_id, reserved, settled, state, created_at, expires_at, settled_at
               FROM today.quota_reservations WHERE bucket_id IN (SELECT id FROM main.quota_buckets);
             UPDATE main.model_routes AS r SET suspended = (SELECT t.suspended FROM today.model_routes t WHERE t.id = r.id)
               WHERE r.id IN (SELECT id FROM today.model_routes WHERE suspended IS NOT NULL);
             DELETE FROM main.search_credits;
             INSERT INTO main.search_credits SELECT * FROM today.search_credits;
             DELETE FROM main.local_models;
             INSERT INTO main.local_models SELECT * FROM today.local_models;
             DELETE FROM main.local_downloads;
             INSERT INTO main.local_downloads SELECT * FROM today.local_downloads;",
        )?;
        let models = Runs::ALL.map(|runs| engine_setting(runs).to_string());
        for program in Side::ALL.map(Side::setting).into_iter().chain(models) {
            tx.execute("DELETE FROM main.settings WHERE key = ?1", [&program])?;
            tx.execute("INSERT INTO main.settings SELECT * FROM today.settings WHERE key = ?1", [&program])?;
        }
        tx.execute("UPDATE main.planned_jobs SET since = ?1, seen_json = 'null'", [now])?;
        let of = |db: &str, key: &str| -> Option<Value> {
            let sql = format!("SELECT value_json FROM {db}.settings WHERE key = ?1");
            tx.query_row(&sql, [key], |r| r.get::<_, String>(0)).ok().and_then(|t| serde_json::from_str(&t).ok())
        };
        if of("main", "born").is_none() || of("main", "born") != of("today", "born") {
            // Another line of data was in use since then, for example a backup from another computer that is taken back
            // now. What was decided there says nothing about this one.
            return Ok(());
        }
        let rank = |mode: &str| {
            format!("CASE {mode} WHEN 'READ_ONLY' THEN 0 WHEN 'ASK_BEFORE_WRITE' THEN 1 WHEN 'WORKSPACE_WRITE' THEN 2 ELSE 3 END")
        };
        tx.execute_batch(&format!(
            "INSERT OR IGNORE INTO main.permissions
               SELECT * FROM today.permissions WHERE decision = 'deny' AND (project_id IS NULL OR project_id IN (SELECT id FROM main.projects));
             DELETE FROM main.permissions WHERE decision = 'allow' AND id NOT IN (SELECT id FROM today.permissions WHERE decision = 'allow');
             DELETE FROM main.api_keys;
             INSERT INTO main.api_keys SELECT * FROM today.api_keys;
             DELETE FROM main.devices;
             INSERT INTO main.devices SELECT * FROM today.devices;
             DELETE FROM main.pcs;
             INSERT INTO main.pcs SELECT * FROM today.pcs;
             DELETE FROM main.bot_letters;
             DELETE FROM main.bot_answers;
             DELETE FROM main.bots;
             INSERT INTO main.bots SELECT * FROM today.bots;
             INSERT INTO main.bot_letters
               SELECT service, id, place, what_json, sent_at, came_at, (SELECT c.id FROM main.conversations c WHERE c.id = l.conversation_id), begun
               FROM today.bot_letters l;
             INSERT INTO main.bot_answers
               SELECT run_id, service, place, open, note, min(upto, (SELECT coalesce(max(n), 0) FROM main.messages)), told_at, parts, created_at
               FROM today.bot_answers WHERE run_id IN (SELECT id FROM main.runs);
             UPDATE main.bot_chats AS b SET current = 0
               WHERE EXISTS (SELECT 1 FROM today.bot_chats t WHERE t.service = b.service AND t.bot_id = b.bot_id AND t.place = b.place);
             INSERT OR REPLACE INTO main.bot_chats
               SELECT * FROM today.bot_chats WHERE conversation_id IN (SELECT id FROM main.conversations);
             UPDATE main.mcp_servers AS s SET enabled = 0, approved_at = NULL, approved_hash = NULL
               WHERE NOT EXISTS (SELECT 1 FROM today.mcp_servers t WHERE t.id = s.id AND t.approved_hash IS s.approved_hash);
             DELETE FROM main.project_skills AS p
               WHERE NOT EXISTS (SELECT 1 FROM today.project_skills t WHERE t.project_id = p.project_id AND t.name = p.name AND t.hash = p.hash);
             UPDATE main.projects AS p SET permission_mode = (SELECT t.permission_mode FROM today.projects t WHERE t.id = p.id)
               WHERE EXISTS (SELECT 1 FROM today.projects t WHERE t.id = p.id AND {} < {});",
            rank("t.permission_mode"),
            rank("p.permission_mode"),
        ))?;
        tx.execute(
            "UPDATE main.planned_jobs AS j SET is_on = 0, noted_at = ?1, note = 'Switched off, because it was not on like this when the backup came back.'
               WHERE is_on AND NOT EXISTS (SELECT 1 FROM today.planned_jobs t WHERE t.id = j.id AND t.is_on AND t.text = j.text AND t.mode = j.mode
                 AND t.project_id IS j.project_id AND t.route_id IS j.route_id AND t.when_json = j.when_json AND t.ways_json = j.ways_json)",
            [now],
        )?;
        let parse = |v: Option<Value>| v.and_then(|v| serde_json::from_value::<Settings>(v).ok()).unwrap_or_default();
        let (mut then, now) = (parse(of("main", "settings")), parse(of("today", "settings")));
        let before = then.clone();
        then.cost.strict_free |= now.cost.strict_free;
        then.tools.hosts.retain(|h| now.tools.hosts.contains(h));
        then.away.remote &= now.away.remote;
        then.away.projects.retain(|p| now.away.projects.contains(p));
        then.pcs.help &= now.pcs.help;
        let more: Vec<String> = now.skills.off.iter().filter(|n| !then.skills.off.contains(n)).cloned().collect();
        then.skills.off.extend(more);
        if then != before {
            let text = serde_json::to_string(&then)?;
            tx.execute("UPDATE main.settings SET value_json = ?1 WHERE key = 'settings'", [text])?;
        }
        Ok(())
    });
    new.read(|c| Ok(c.execute_batch("DETACH DATABASE today")?))?;
    done
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
