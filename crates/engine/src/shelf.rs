//! Artifacts: files that agents make, large results, and changed files as they were before. Stored next to the database
//! and known by an id, so that a conversation carries only the id.

use domain::clock::SharedClock;
use domain::ids::{is_plain, new_id};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use store::{Db, Error, Result, params};
use tools::{Keep, hash};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Artifact {
    pub id: String,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub hash: String,
    pub created_at: i64,
}

/// Whom an artifact belongs to.
#[derive(Debug, Clone, Default)]
pub struct Owner {
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
}

/// What kind of file it is. Its name says it better than the program that sent it.
pub fn kind_of(name: &str, said: &str) -> String {
    let end = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let known = match end.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "webm" => "video/webm",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "json" => "application/json",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "html" | "htm" => "text/html",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "",
    };
    match (known, said) {
        ("", "" | "application/octet-stream") => "text/plain".into(),
        ("", said) => said.chars().filter(|c| c.is_ascii_graphic()).take(100).collect(),
        (known, _) => known.into(),
    }
}

#[derive(Clone)]
pub struct Shelf {
    db: Arc<Db>,
    clock: SharedClock,
    folder: PathBuf,
}

/// The folder with the copies of projects in which programs were run, each under the name of its project.
pub const MIRROR: &str = "mirror";

const COLUMNS: &str = "id, project_id, run_id, task_id, name, mime_type, file_size, content_hash, created_at";

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Artifact> {
    Ok(Artifact {
        id: r.get(0)?,
        project_id: r.get(1)?,
        run_id: r.get(2)?,
        task_id: r.get(3)?,
        name: r.get(4)?,
        mime: r.get(5)?,
        size: r.get(6)?,
        hash: r.get(7)?,
        created_at: r.get(8)?,
    })
}

impl Shelf {
    pub fn new(db: Arc<Db>, clock: SharedClock, data: &Path) -> Self {
        Self { db, clock, folder: data.join("artifacts") }
    }

    /// A folder for something else of the app that is only files.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.folder.with_file_name(name)
    }

    /// Worked out from the id alone. The table also names a place, but the table could have come with a backup that
    /// somebody else made.
    fn place(&self, id: &str) -> Result<PathBuf> {
        if !is_plain(id) {
            return Err(Error::other("This file is no longer kept."));
        }
        // The last letters are random, so the folders fill evenly.
        Ok(self.folder.join(&id[id.len() - 2..]).join(id))
    }

    pub fn add(&self, owner: &Owner, name: &str, mime: &str, bytes: &[u8]) -> Result<Artifact> {
        let id = new_id("art");
        let path = self.place(&id)?;
        let place = format!("{}/{id}", &id[id.len() - 2..]);
        std::fs::create_dir_all(path.parent().unwrap_or(&self.folder))?;
        std::fs::write(&path, bytes)?;
        let artifact = Artifact {
            id,
            project_id: owner.project_id.clone(),
            run_id: owner.run_id.clone(),
            task_id: owner.task_id.clone(),
            name: name.chars().take(300).collect(),
            mime: mime.to_string(),
            size: bytes.len() as i64,
            hash: hash(bytes),
            created_at: self.clock.now(),
        };
        self.db.write(|tx| {
            tx.prepare_cached("INSERT INTO artifacts(id, project_id, run_id, task_id, name, file_path, content_hash, mime_type, file_size, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")?
                .execute(params![artifact.id, artifact.project_id, artifact.run_id, artifact.task_id, artifact.name, place, artifact.hash, artifact.mime, artifact.size, artifact.created_at])?;
            Ok(())
        })?;
        Ok(artifact)
    }

    pub fn get(&self, id: &str) -> Result<Artifact> {
        let sql = format!("SELECT {COLUMNS} FROM artifacts WHERE id = ?1");
        let found = self.db.read(|c| store::optional(c.prepare_cached(&sql)?.query_row([id], read)))?;
        found.ok_or_else(|| Error::other("This file is no longer kept."))
    }

    pub fn bytes(&self, id: &str) -> Result<Vec<u8>> {
        self.get(id)?;
        std::fs::read(self.place(id)?).map_err(|_| Error::other("This file is no longer kept."))
    }

    /// Where the file lies, for a program that reads it itself. Nobody may change it there.
    pub fn path(&self, id: &str) -> Result<PathBuf> {
        self.get(id)?;
        Some(self.place(id)?).filter(|p| p.is_file()).ok_or_else(|| Error::other("This file is no longer kept."))
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        if let Ok(place) = self.place(id) {
            let _ = std::fs::remove_file(place);
        }
        self.db.write(|tx| {
            tx.execute("DELETE FROM artifacts WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn of_run(&self, run_id: &str) -> Result<Vec<Artifact>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(&format!("SELECT {COLUMNS} FROM artifacts WHERE run_id = ?1 ORDER BY id"))?;
            Ok(s.query_map([run_id], read)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Pictures that tools brought back in a conversation.
    pub fn pictures(&self, conversation_id: &str) -> Result<Vec<Artifact>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM artifacts WHERE mime_type LIKE 'image/%' AND run_id IN (SELECT id FROM runs WHERE conversation_id = ?1) ORDER BY id"
        );
        self.db.read(|c| {
            let mut s = c.prepare_cached(&sql)?;
            Ok(s.query_map([conversation_id], read)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Removes the files of runs and projects that are gone, and the copies of such projects. Returns how many files.
    pub fn sweep(&self) -> Result<usize> {
        let gone: Vec<String> = self.db.read(|c| {
            let mut s = c.prepare(
                "SELECT id FROM artifacts a WHERE (run_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM runs WHERE id = a.run_id))
                   OR (project_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM projects WHERE id = a.project_id))",
            )?;
            Ok(s.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })?;
        for place in gone.iter().filter_map(|id| self.place(id).ok()) {
            let _ = std::fs::remove_file(place);
        }
        self.db.write(|tx| {
            let mut s = tx.prepare("DELETE FROM artifacts WHERE id = ?1")?;
            for id in &gone {
                s.execute([id])?;
            }
            Ok(())
        })?;
        for copy in std::fs::read_dir(self.beside(MIRROR)).into_iter().flatten().flatten() {
            let project = copy.file_name().to_string_lossy().into_owned();
            let sql = "SELECT EXISTS (SELECT 1 FROM projects WHERE id = ?1)";
            if !self.db.read(|c| Ok(c.query_row(sql, [&project], |r| r.get::<_, bool>(0))?))? {
                let _ = std::fs::remove_dir_all(copy.path());
            }
        }
        Ok(gone.len())
    }

    pub fn for_owner(&self, owner: Owner) -> Arc<dyn Keep> {
        Arc::new(Owned { shelf: self.clone(), owner })
    }
}

struct Owned {
    shelf: Shelf,
    owner: Owner,
}

impl Keep for Owned {
    fn keep(&self, name: &str, mime: &str, bytes: &[u8]) -> std::result::Result<String, String> {
        self.shelf.add(&self.owner, name, mime, bytes).map(|a| a.id).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::ManualClock;

    #[test]
    fn files_are_kept_and_swept_with_their_run() {
        let folder = std::env::temp_dir().join(new_id("savshelf"));
        let db = Arc::new(Db::memory().unwrap());
        let shelf = Shelf::new(db.clone(), ManualClock::at(1), &folder);
        let owner = Owner { run_id: Some("gone".into()), ..Default::default() };
        let a = shelf.add(&owner, "a.txt", "text/plain", b"hello").unwrap();
        let b = shelf.for_owner(Owner::default()).keep("b", "text/plain", b"free").unwrap();
        assert_eq!((shelf.bytes(&a.id).unwrap(), a.size), (b"hello".to_vec(), 5));
        assert_eq!(shelf.of_run("gone").unwrap()[0], a);
        let copy = shelf.beside(MIRROR).join("proj_gone");
        std::fs::create_dir_all(&copy).unwrap();
        assert_eq!(shelf.sweep().unwrap(), 1);
        assert!(shelf.bytes(&a.id).is_err() && shelf.get(&a.id).is_err() && !copy.exists());
        assert_eq!(shelf.bytes(&b).unwrap(), b"free");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_the_table_says_about_the_place_leads_nowhere() {
        let folder = std::env::temp_dir().join(new_id("savshelf"));
        let db = Arc::new(Db::memory().unwrap());
        let shelf = Shelf::new(db.clone(), ManualClock::at(1), &folder.join("data"));
        std::fs::create_dir_all(folder.join("data/artifacts/xx")).unwrap();
        let mine = folder.join("mine.txt");
        std::fs::write(&mine, "the user's own").unwrap();
        let put = |id: &str| {
            db.write(|tx| {
                tx.execute(
                    "INSERT INTO artifacts(id, run_id, name, file_path, content_hash, mime_type, file_size, created_at)
                     VALUES (?1, 'gone', 'a', '../../mine.txt', '', 'text/plain', 1, 0)",
                    [id],
                )?;
                Ok(())
            })
            .unwrap()
        };
        for id in ["art_abc", "../../mine.txt", "xx/../../../mine.txt"] {
            put(id);
            assert!(shelf.bytes(id).is_err(), "{id}");
            shelf.remove(id).unwrap();
            put(id);
        }
        assert_eq!(shelf.sweep().unwrap(), 3);
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "the user's own");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
