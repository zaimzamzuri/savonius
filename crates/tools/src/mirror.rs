//! Remembers the files of a project as they were, to see what a program has done to them and to take it back. Tools know
//! what was in a file before they changed it. A program does not say.

use crate::path::{A_MOMENT, may_hold_secrets, move_to};
use crate::search::{Found, walk};
use crate::{Change, Failure, Keep, Result, Workspace, hash, hash_file, size};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

const MOST_FILES: usize = 20_000;
const MOST_BYTES: u64 = 300_000_000;
/// What is larger was made by a program and not written by a person.
const LARGEST: u64 = 20_000_000;
/// Whoever changes more than this at once has changed to another branch or unpacked something.
const MOST_CHANGES: usize = 2_000;
const MOST_KEPT: u64 = 100_000_000;
/// Clocks of file systems are not as exact as they look.
const TICK: u64 = 2_000_000_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Known {
    size: u64,
    /// When it was last written, in nanoseconds.
    at: u64,
    hash: String,
}

/// One file with its content then and now. None: it was not there.
struct Different {
    path: String,
    before: Option<String>,
    after: Option<String>,
}

/// A copy of the files of one project, each under the name of its content.
pub struct Mirror {
    folder: PathBuf,
    files: BTreeMap<String, Known>,
    /// When it was last looked at.
    at: u64,
}

fn nanoseconds(at: Option<SystemTime>) -> u64 {
    at.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

fn broken(e: impl std::fmt::Display) -> Failure {
    Failure::failed(format!("The files of the project could not be looked at: {e}"))
}

impl Mirror {
    /// Begins with what is there from the last time. What cannot be read is made anew.
    pub fn open(folder: &Path) -> Self {
        let kept = fs::read(folder.join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let mut files: BTreeMap<String, Known> = kept.unwrap_or_default();
        let parts = fs::read_dir(folder).into_iter().flatten().flatten();
        let copies = parts.flat_map(|part| fs::read_dir(part.path()).into_iter().flatten().flatten());
        let copies: HashMap<String, PathBuf> =
            copies.map(|f| (f.file_name().to_string_lossy().into_owned(), f.path())).collect();
        files.retain(|_, k| copies.contains_key(&k.hash));
        // After a crash there may be some that nobody knows any more.
        let known: HashSet<&String> = files.values().map(|k| &k.hash).collect();
        for (_, path) in copies.iter().filter(|(name, _)| !known.contains(name)) {
            let _ = fs::remove_file(path);
        }
        Self { folder: folder.to_path_buf(), files, at: 0 }
    }

    fn place(&self, hash: &str) -> PathBuf {
        self.folder.join(&hash[..2]).join(hash)
    }

    fn put(&self, hash: &str, bytes: &[u8]) -> Result<()> {
        let place = self.place(hash);
        if place.exists() {
            return Ok(());
        }
        fs::create_dir_all(place.parent().unwrap_or(&self.folder)).map_err(broken)?;
        // Under another name first: a half copy must never pass for a whole one.
        let half = place.with_extension("half");
        fs::write(&half, bytes).and_then(|()| move_to(&half, &place, A_MOMENT)).map_err(broken)
    }

    /// Looks at every file. With `keep`, whatever has changed since the last look is kept as it was and told. None: it was
    /// too much for that. An error: this project cannot be watched.
    pub fn look(
        &mut self,
        w: &Workspace,
        keep: Option<&dyn Keep>,
        cancel: &CancellationToken,
    ) -> Result<Option<Vec<Change>>> {
        let now = nanoseconds(Some(SystemTime::now()));
        let watched = |f: &Found| !f.is_dir && !f.is_link && f.size <= LARGEST && !may_hold_secrets(&f.path);
        let all: Vec<Found> = walk(w.root(), None, cancel).filter(watched).take(MOST_FILES + 1).collect();
        if cancel.is_cancelled() {
            return Err(broken("stopped"));
        }
        if all.len() > MOST_FILES || all.iter().map(|f| f.size).sum::<u64>() > MOST_BYTES {
            let most = size(MOST_BYTES);
            return Err(Failure::refused(format!("The project has more than {MOST_FILES} files or {most}.")));
        }
        let mut found: BTreeMap<String, Known> = BTreeMap::new();
        let (mut different, mut newcomers): (Vec<Different>, Vec<(String, String)>) = Default::default();
        for f in all {
            let (path, at) = (w.show(&f.path), nanoseconds(f.written));
            let old = self.files.get(&path);
            if let Some(old) = old.filter(|k| k.size == f.size && k.at == at) {
                found.insert(path, old.clone());
                continue;
            }
            let Ok(content) = fs::read(&f.path) else {
                // Another program holds it just now. The next look will tell.
                if let Some(old) = old {
                    found.insert(path, old.clone());
                }
                continue;
            };
            let hash = hash(&content);
            self.put(&hash, &content)?;
            let (before, after) = (old.map(|k| k.hash.clone()), Some(hash.clone()));
            if before.is_none() && nanoseconds(f.created) + TICK < self.at {
                // It has been there all the time, hidden by a .gitignore that has changed. Or it has a new name.
                newcomers.push((path.clone(), hash.clone()));
            } else if before != after {
                different.push(Different { path: path.clone(), before, after });
            }
            found.insert(path, Known { size: content.len() as u64, at, hash });
        }
        let mut gone: HashSet<&str> = HashSet::new();
        for (path, old) in self.files.iter().filter(|(path, _)| !found.contains_key(*path)) {
            let real = w.root().join(path);
            // It may only be hidden now, or have become too large.
            let after = if real.is_file() { hash_file(&real).ok() } else { None };
            if after.is_none() {
                gone.insert(&old.hash);
            }
            if after.as_ref() != Some(&old.hash) {
                different.push(Different { path: path.clone(), before: Some(old.hash.clone()), after });
            }
        }
        // A file under a new name is as old as it was, and nothing is left under the old one.
        let renamed = newcomers.into_iter().filter(|(_, hash)| gone.contains(hash.as_str()));
        different.extend(renamed.map(|(path, hash)| Different { path, before: None, after: Some(hash) }));
        let told = match keep {
            Some(keep) => self.kept(different, keep)?,
            None => Some(vec![]),
        };
        self.at = now;
        self.settle(found)?;
        Ok(told)
    }

    /// These files were changed by somebody who said so. They are not told a second time.
    pub fn note<'a>(&mut self, w: &Workspace, paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
        let mut files = self.files.clone();
        for path in paths {
            let real = w.root().join(path);
            let about = real.metadata().ok().filter(|m| m.is_file() && m.len() <= LARGEST && !may_hold_secrets(&real));
            let content = about.and_then(|m| Some((nanoseconds(m.modified().ok()), fs::read(&real).ok()?)));
            match content {
                Some((at, content)) => {
                    let hash = hash(&content);
                    self.put(&hash, &content)?;
                    files.insert(path.to_string(), Known { size: content.len() as u64, at, hash });
                }
                None => drop(files.remove(path)),
            }
        }
        self.settle(files)
    }

    fn kept(&self, mut different: Vec<Different>, keep: &dyn Keep) -> Result<Option<Vec<Change>>> {
        let sizes: HashMap<&str, u64> = self.files.values().map(|k| (k.hash.as_str(), k.size)).collect();
        let before = different.iter().filter_map(|d| sizes.get(d.before.as_deref()?));
        if different.len() > MOST_CHANGES || before.sum::<u64>() > MOST_KEPT {
            return Ok(None);
        }
        different.sort_by(|a, b| a.path.cmp(&b.path));
        let mut out = Vec::with_capacity(different.len());
        for Different { path, before, after } in different {
            let before = match before {
                Some(hash) => {
                    let bytes = fs::read(self.place(&hash)).map_err(broken)?;
                    Some(keep.keep(&path, "application/octet-stream", &bytes).map_err(broken)?)
                }
                None => None,
            };
            out.push(Change { path, before, after_hash: after });
        }
        Ok(Some(out))
    }

    /// Writes down the new state and lets go of what is no longer a part of it.
    fn settle(&mut self, new: BTreeMap<String, Known>) -> Result<()> {
        if new == self.files {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.files, new);
        let text = serde_json::to_vec(&self.files).map_err(broken)?;
        let half = self.folder.join("index.half");
        fs::create_dir_all(&self.folder).map_err(broken)?;
        let index = self.folder.join("index.json");
        fs::write(&half, text).and_then(|()| move_to(&half, &index, A_MOMENT)).map_err(broken)?;
        let still: HashSet<&str> = self.files.values().map(|k| k.hash.as_str()).collect();
        for gone in old.values().filter(|k| !still.contains(k.hash.as_str())) {
            let _ = fs::remove_file(self.place(&gone.hash));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;

    /// (path, content before, whether it is there now)
    fn look(f: &Folder, m: &mut Mirror) -> Vec<(String, Option<String>, bool)> {
        let changes = m.look(&f.workspace, Some(&*f.ctx().keep), &CancellationToken::new()).unwrap().unwrap();
        let text = |id: String| String::from_utf8(f.kept(&id)).unwrap();
        for c in &changes {
            let now = fs::read(f.workspace.root().join(&c.path)).ok().map(|b| hash(&b));
            assert_eq!(c.after_hash, now, "{}", c.path);
        }
        changes.into_iter().map(|c| (c.path, c.before.map(text), c.after_hash.is_some())).collect()
    }
    fn some(text: &str) -> Option<String> {
        Some(text.into())
    }
    fn copies(folder: &Path) -> usize {
        fs::read_dir(folder).unwrap().flatten().filter_map(|d| fs::read_dir(d.path()).ok()).flatten().count()
    }

    #[test]
    fn whatever_a_program_does_to_the_files_is_seen() {
        let f = Folder::new(&[
            ("a.txt", "one"),
            ("b.txt", "two"),
            ("sub/c.txt", "three"),
            ("same.txt", "same"),
            ("made/old.txt", "made by a program"),
            (".gitignore", "made/\n"),
            (".env", "PASSWORD=x"),
        ]);
        let (at, root) = (f.beside("mirror"), f.workspace.root().to_path_buf());
        let mut m = Mirror::open(&at);
        // The first look only gets to know them.
        assert_eq!(m.look(&f.workspace, None, &CancellationToken::new()).unwrap(), Some(vec![]));
        assert_eq!(look(&f, &mut m), []);
        assert_eq!(copies(&at), 5, "nothing with passwords is copied, and nothing that .gitignore leaves out");

        fs::write(root.join("a.txt"), "ONE").unwrap();
        fs::remove_file(root.join("b.txt")).unwrap();
        fs::rename(root.join("sub/c.txt"), root.join("sub/d.txt")).unwrap();
        fs::write(root.join("same.txt"), "same").unwrap();
        fs::write(root.join("new.txt"), "new").unwrap();
        fs::write(root.join(".env"), "PASSWORD=y").unwrap();
        fs::write(root.join("made/new.txt"), "made").unwrap();
        assert_eq!(
            look(&f, &mut m),
            [
                ("a.txt".into(), some("one"), true),
                ("b.txt".into(), some("two"), false),
                ("new.txt".into(), None, true),
                ("sub/c.txt".into(), some("three"), false),
                ("sub/d.txt".into(), None, true),
            ]
        );
        assert_eq!(look(&f, &mut m), [], "each change is told once");
        assert_eq!(copies(&at), 5, "only what the files hold now");
    }

    #[test]
    fn what_a_tool_says_itself_is_not_told_again() {
        let f = Folder::new(&[("a.txt", "one"), ("b.txt", "two"), ("c.txt", "three")]);
        let mut m = Mirror::open(&f.beside("mirror"));
        m.look(&f.workspace, None, &CancellationToken::new()).unwrap();
        let root = f.workspace.root();
        fs::write(root.join("a.txt"), "ONE").unwrap();
        fs::remove_file(root.join("b.txt")).unwrap();
        fs::write(root.join("d.txt"), "four").unwrap();
        fs::write(root.join("c.txt"), "THREE").unwrap();
        m.note(&f.workspace, ["a.txt", "b.txt", "d.txt"]).unwrap();
        assert_eq!(look(&f, &mut m), [("c.txt".to_string(), some("three"), true)]);
    }

    #[test]
    fn a_file_that_was_only_hidden_is_not_new() {
        let old =
            [("a.txt", "one"), ("b.txt", "two"), ("notes/mine.txt", "written last week"), (".gitignore", "notes/\n")];
        let f = Folder::new(&old);
        let (mut m, root) = (Mirror::open(&f.beside("mirror")), f.workspace.root());
        m.look(&f.workspace, None, &CancellationToken::new()).unwrap();
        m.at += 60_000_000_000;
        // Taking such a change back must never delete what has been there before.
        fs::write(root.join(".gitignore"), "a.txt\n").unwrap();
        assert_eq!(look(&f, &mut m), [(".gitignore".to_string(), some("notes/\n"), true)]);
        // An old file under a new name is told, or taking it back would leave two of them.
        m.at += 60_000_000_000;
        fs::rename(root.join("b.txt"), root.join("c.txt")).unwrap();
        assert_eq!(look(&f, &mut m), [("b.txt".to_string(), some("two"), false), ("c.txt".to_string(), None, true)]);
    }

    #[test]
    fn it_goes_on_where_it_was_and_mends_itself() {
        let f = Folder::new(&[("a.txt", "one"), ("b.txt", "two")]);
        let (at, root) = (f.beside("mirror"), f.workspace.root().to_path_buf());
        let mut m = Mirror::open(&at);
        m.look(&f.workspace, None, &CancellationToken::new()).unwrap();
        let place = m.place(&hash(b"two"));
        // The app ends in the middle of something, and somebody clears up.
        fs::remove_file(place).unwrap();
        fs::write(at.join("ab").with_extension("half"), "x").unwrap();
        fs::create_dir_all(at.join("cd")).unwrap();
        fs::write(at.join("cd").join("cdef"), "nobody knows this").unwrap();
        let mut m = Mirror::open(&at);
        assert_eq!((m.files.len(), copies(&at)), (1, 1));
        m.look(&f.workspace, None, &CancellationToken::new()).unwrap();
        fs::write(root.join("b.txt"), "2").unwrap();
        assert_eq!(look(&f, &mut m), [("b.txt".to_string(), some("two"), true)]);
        fs::write(at.join("index.json"), "{ half").unwrap();
        let mut m = Mirror::open(&at);
        m.look(&f.workspace, None, &CancellationToken::new()).unwrap();
        assert_eq!((m.files.len(), look(&f, &mut m).len()), (2, 0));
    }

    #[test]
    fn too_much_is_said_and_not_done_by_halves() {
        let f = Folder::new(&[("a.txt", "one")]);
        let mut m = Mirror::open(&f.beside("mirror"));
        m.look(&f.workspace, None, &CancellationToken::new()).unwrap();
        for i in 0..=MOST_CHANGES {
            fs::write(f.workspace.root().join(format!("{i}.txt")), i.to_string()).unwrap();
        }
        let keep = f.ctx().keep;
        assert_eq!(m.look(&f.workspace, Some(&*keep), &CancellationToken::new()).unwrap(), None);
        // From here on it knows the new state.
        fs::write(f.workspace.root().join("a.txt"), "two").unwrap();
        assert_eq!(look(&f, &mut m), [("a.txt".to_string(), some("one"), true)]);
        let stop = CancellationToken::new();
        stop.cancel();
        assert!(m.look(&f.workspace, None, &stop).is_err());
    }
}
