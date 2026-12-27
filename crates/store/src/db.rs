use crate::{Error, Result};
use domain::clock::{Clock, SystemClock};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// Each file is applied once, in order. A file that has been released is never changed: add a new one.
const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_init", include_str!("../../../migrations/0001_init.sql")),
    ("0002_local", include_str!("../../../migrations/0002_local.sql")),
    ("0003_away", include_str!("../../../migrations/0003_away.sql")),
    ("0004_pcs", include_str!("../../../migrations/0004_pcs.sql")),
    ("0005_brain", include_str!("../../../migrations/0005_brain.sql")),
    ("0006_websites", include_str!("../../../migrations/0006_websites.sql")),
    ("0007_programs", include_str!("../../../migrations/0007_programs.sql")),
    ("0008_planned", include_str!("../../../migrations/0008_planned.sql")),
    ("0009_skills", include_str!("../../../migrations/0009_skills.sql")),
    ("0010_media", include_str!("../../../migrations/0010_media.sql")),
    ("0011_films", include_str!("../../../migrations/0011_films.sql")),
    ("0012_workflows", include_str!("../../../migrations/0012_workflows.sql")),
];

pub struct Db {
    connection: Mutex<Connection>,
    path: Option<PathBuf>,
}

impl Db {
    /// The shape of the data this app writes. Data with a higher number is from a newer app.
    pub const LATEST: i64 = MIGRATIONS.len() as i64;

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut connection = Connection::open(path)?;
        // Only counts while the file is new. Messages are long, and larger pages make the file smaller and quicker.
        connection.pragma_update(None, "page_size", 8_192)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        // At most 64 MB, instead of the 2 MB that were usual when SQLite was young.
        connection.pragma_update(None, "cache_size", -65_536)?;
        Self::prepare(&mut connection, Some(path))?;
        Ok(Self { connection: Mutex::new(connection), path: Some(path.to_path_buf()) })
    }

    pub fn memory() -> Result<Self> {
        let mut connection = Connection::open_in_memory()?;
        Self::prepare(&mut connection, None)?;
        Ok(Self { connection: Mutex::new(connection), path: None })
    }

    fn prepare(connection: &mut Connection, path: Option<&Path>) -> Result<()> {
        // Another window or the command line may be writing: wait for it instead of failing.
        connection.busy_timeout(Duration::from_secs(10))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.set_prepared_statement_cache_capacity(64);
        let latest = Self::LATEST;
        let current = version(connection)?;
        if current > latest {
            return Err(Error::other(format!(
                "This data was written by a newer version of the app (data {current}, app {latest}). Update the app to open it."
            )));
        }
        if current == latest {
            return Ok(());
        }
        if let Some(path) = path.filter(|_| current > 0) {
            let copy = path.with_extension(format!("before-{latest}.db"));
            if !copy.exists() {
                connection.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
            }
        }
        // Two programs may start at the same moment, so the version is read again inside the lock.
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = version(&tx)?;
        for (name, sql) in &MIGRATIONS[current as usize..] {
            tx.execute_batch(sql).map_err(|e| Error::other(format!("the database step {name} failed: {e}")))?;
        }
        if current == 0 {
            // Tells copies of this data from the data of another computer.
            let born = serde_json::to_string(&domain::ids::new_id("data"))?;
            tx.execute(
                "INSERT OR IGNORE INTO settings(key, value_json, updated_at) VALUES ('born', ?1, ?2)",
                params![born, SystemClock.now()],
            )?;
        }
        tx.pragma_update(None, "user_version", latest)?;
        tx.commit()?;
        Ok(())
    }

    /// Puts everything into the one file and closes it, so that the file can be moved.
    pub fn close(self) -> Result<()> {
        let connection = self.connection.into_inner().unwrap_or_else(|e| e.into_inner());
        connection.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(()))?;
        connection.close().map_err(|(_, e)| e.into())
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic in another thread rolled its transaction back, so the connection is still good.
        self.connection.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn read<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        work(&self.lock())
    }

    /// Everything in `work` happens or nothing does. The write lock is taken at the start, so what is read
    /// inside cannot change before it is written, not even by another program.
    pub fn write<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut connection = self.lock();
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = work(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.read(|c| {
            let text: Option<String> =
                c.query_row("SELECT value_json FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?;
            Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
        })
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let text = serde_json::to_string(value)?;
        self.write(|tx| {
            tx.execute(
                "INSERT INTO settings(key, value_json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![key, text, SystemClock.now()],
            )?;
            Ok(())
        })
    }

    pub fn audit(&self, at: i64, kind: &str, detail: &serde_json::Value) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO audit(at, kind, detail_json) VALUES (?1, ?2, ?3)",
                params![at, kind, detail.to_string()],
            )?;
            Ok(())
        })
    }

    /// Whether the file has exactly the tables, indexes and triggers that the app makes. A trigger that somebody added to
    /// it would go on working inside the app.
    pub fn has_only_our_parts(&self) -> Result<bool> {
        let ours = Self::memory()?.read(parts)?;
        Ok(self.read(parts)? == ours)
    }

    /// A complete copy in one file, also while the app is working.
    pub fn backup(&self, to: &Path) -> Result<()> {
        self.read(|c| {
            c.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
            Ok(())
        })
    }
}

/// Kind, name, table and definition of everything in a database.
fn parts(c: &Connection) -> Result<BTreeSet<[String; 4]>> {
    let mut s = c.prepare(
        "SELECT type, name, tbl_name, coalesce(sql, '') FROM sqlite_master
         WHERE name NOT IN ('sqlite_sequence', 'sqlite_stat1', 'sqlite_stat4')",
    )?;
    let rows = s.query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]))?;
    let mut all: Vec<[String; 4]> = rows.collect::<rusqlite::Result<_>>()?;
    let search: Vec<String> =
        all.iter().filter(|p| p[3].starts_with("CREATE VIRTUAL TABLE")).map(|p| format!("{}_", p[1])).collect();
    for part in &mut all {
        // The search makes these itself, and another version of SQLite may word them differently.
        if part[3].starts_with("CREATE TABLE") && search.iter().any(|s| part[1].starts_with(s.as_str())) {
            part[3].truncate("CREATE TABLE".len());
        }
    }
    Ok(all.into_iter().collect())
}

fn version(connection: &Connection) -> Result<i64> {
    Ok(connection.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Reads JSON columns out of a row with an error that names the column.
pub trait Row {
    fn json<T: DeserializeOwned>(&self, column: &str) -> rusqlite::Result<T>;
}

impl Row for rusqlite::Row<'_> {
    fn json<T: DeserializeOwned>(&self, column: &str) -> rusqlite::Result<T> {
        let text: String = self.get(column)?;
        serde_json::from_str(&text).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, format!("{column}: {e}").into())
        })
    }
}

pub fn optional<T>(result: rusqlite::Result<T>) -> Result<Option<T>> {
    Ok(result.optional()?)
}

pub fn now_or(value: Option<i64>) -> i64 {
    value.unwrap_or_else(|| SystemClock.now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn folder() -> PathBuf {
        let path = std::env::temp_dir().join(domain::ids::new_id("savtest"));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_new_database_has_every_table_and_opens_twice() {
        let folder = folder();
        let path = folder.join("data").join("app.db");
        for _ in 0..2 {
            let db = Db::open(&path).unwrap();
            let tables: i64 = db
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE '%fts%'",
                        [],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            assert!(tables >= 25, "{tables}");
            let problems: i64 = db
                .read(|c| Ok(c.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?))
                .unwrap();
            assert_eq!(problems, 0);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_part_the_app_did_not_make_is_noticed() {
        let folder = folder();
        for (n, more) in [
            "",
            "CREATE TRIGGER t AFTER DELETE ON permissions BEGIN INSERT INTO permissions VALUES (old.id, NULL, old.tool, 'allow', NULL, NULL, NULL, 0); END",
            "CREATE VIEW v AS SELECT 1",
            "CREATE INDEX i ON settings(value_json)",
            "DROP TRIGGER messages_added",
            "ALTER TABLE settings ADD COLUMN more TEXT",
        ]
        .into_iter()
        .enumerate()
        {
            let path = folder.join(format!("{n}.db"));
            let db = Db::open(&path).unwrap();
            db.read(|c| Ok(c.execute_batch(&format!("{more}; ANALYZE;"))?)).unwrap();
            let copy = folder.join(format!("{n}.copy.db"));
            db.backup(&copy).unwrap();
            assert_eq!(Db::open(&copy).unwrap().has_only_our_parts().unwrap(), more.is_empty(), "{more}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn data_of_every_older_version_is_brought_up_to_date() {
        let folder = folder();
        for made_by in 1..MIGRATIONS.len() {
            let path = folder.join(format!("{made_by}.db"));
            let old = Connection::open(&path).unwrap();
            MIGRATIONS[..made_by].iter().for_each(|(_, sql)| old.execute_batch(sql).unwrap());
            old.execute_batch(
                "INSERT INTO settings VALUES ('kept', '7', 0);
                 INSERT INTO conversations(id, title, created_at, updated_at) VALUES ('old', '-', 0, 0);
                 INSERT INTO messages(n, id, conversation_id, role, content_json, created_at) VALUES (7, 'm', 'old', 'user', '{}', 0);
                 INSERT INTO memories(id, kind, text, created_at, updated_at) VALUES ('note', 'fact', 'Tea is green.', 0, 0);",
            )
            .unwrap();
            old.pragma_update(None, "user_version", made_by as i64).unwrap();
            drop(old);
            let db = Db::open(&path).unwrap();
            assert_eq!(db.setting::<i64>("kept").unwrap(), Some(7));
            // Nothing is learned from what was said before the app could do that, and what comes after it waits for a yes.
            let chat = |c: &Connection| {
                let sql = "SELECT learned_upto, at_home, outside IS NOT NULL FROM conversations";
                Ok(c.query_row(sql, [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?, r.get::<_, bool>(2)?)))?)
            };
            let could_learn = made_by >= 5;
            let expected = if could_learn { (0, false, false) } else { (7, false, true) };
            assert_eq!(db.read(chat).unwrap(), expected, "from version {made_by}");
            let note = |c: &Connection| Ok(c.query_row("SELECT state || private FROM memories", [], |r| r.get(0))?);
            assert_eq!(db.read::<String>(note).unwrap(), "on0");
            assert!(db.has_only_our_parts().unwrap(), "from version {made_by}");
            let before = path.with_extension(format!("before-{}.db", Db::LATEST));
            assert!(before.exists(), "a copy of how it was before is kept");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn data_from_a_newer_app_is_left_alone() {
        let folder = folder();
        let path = folder.join("app.db");
        Db::open(&path).unwrap().read(|c| Ok(c.pragma_update(None, "user_version", 999)?)).unwrap();
        let error = Db::open(&path).err().unwrap().to_string();
        assert!(error.contains("newer version"), "{error}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let db = Db::memory().unwrap();
        let result: Result<()> = db.write(|tx| {
            tx.execute("INSERT INTO settings VALUES ('a', '1', 0)", [])?;
            Err(Error::other("stop"))
        });
        assert!(result.is_err());
        assert_eq!(db.setting::<i64>("a").unwrap(), None);
    }

    #[test]
    fn two_programs_can_write_to_the_same_file() {
        let folder = folder();
        let path = folder.join("app.db");
        // Two connections, as when the window and the command line are both open.
        let both = [Arc::new(Db::open(&path).unwrap()), Arc::new(Db::open(&path).unwrap())];
        let threads: Vec<_> = both.iter().cloned().map(|db| std::thread::spawn(move || {
            for _ in 0..100 {
                db.write(|tx| {
                    let n: i64 = tx.query_row("SELECT coalesce(max(CAST(value_json AS INTEGER)), 0) FROM settings WHERE key='n'", [], |r| r.get(0))?;
                    tx.execute("INSERT INTO settings VALUES ('n', ?1, 0) ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json", [(n + 1).to_string()])?;
                    Ok(())
                }).unwrap();
            }
        })).collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(both[0].setting::<i64>("n").unwrap(), Some(200));
        drop(both);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn search_finds_words_with_and_without_accents() {
        let db = Db::memory().unwrap();
        db.write(|tx| {
            tx.execute("INSERT INTO conversations(id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)", [])?;
            tx.execute("INSERT INTO messages(id, conversation_id, role, text, content_json, created_at) VALUES ('m', 'c', 'user', 'Résumé of the café', '{}', 0)", [])?;
            Ok(())
        }).unwrap();
        let hits = |word: &str| -> i64 {
            db.read(|c| {
                Ok(c.query_row("SELECT count(*) FROM messages_fts WHERE messages_fts MATCH ?1", [word], |r| r.get(0))?)
            })
            .unwrap()
        };
        assert_eq!((hits("resume"), hits("tea")), (1, 0));
        db.write(|tx| Ok(tx.execute("DELETE FROM conversations", [])?)).unwrap();
        assert_eq!(hits("resume"), 0);
    }
}
