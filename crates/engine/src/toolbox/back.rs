//! Takes back what was done to files: a single step, or everything from one step of a conversation on. What is there now is
//! kept, so that this can be undone as well.

use super::Toolbox;
use crate::chats::Stored;
use crate::merge;
use crate::shelf::Owner;
use domain::ids::new_id;
use domain::task::ExecutionStatus;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use store::{Error, Result, Transaction, params};
use tools::copy::Kind;
use tools::{Change, Failure, Workspace, hash};

/// How going back stands in the ledger. It is no tool that a model could use.
pub const NAME: &str = "go_back";
pub const TITLE: &str = "Go back to a step";

/// One file that is put back.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PutBack {
    pub path: String,
    /// What happens to it: "gone" if it was made by one of the steps, "new" if one of them had deleted it.
    pub kind: Kind,
    /// Somebody else has changed it in between or since then. It is only touched if the user wants that, too.
    pub others: bool,
    /// Nobody has kept what was in it before.
    pub lost: bool,
    #[serde(skip)]
    before: Option<String>,
}

/// Something that was done and stays done.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stays {
    pub what: String,
    /// It may also have changed files of the project, and nobody knows which.
    pub unseen: bool,
}

/// What going back to the time before a message would do.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Back {
    /// Messages from there on.
    pub messages: usize,
    pub files: Vec<PutBack>,
    pub stays: Vec<Stays>,
    /// The steps that would be taken back, with the files each of them changed.
    #[serde(skip)]
    steps: Vec<(String, Vec<String>)>,
}

/// One line of the ledger.
struct Entry {
    row: i64,
    id: String,
    run_id: Option<String>,
    task_id: Option<String>,
    call_id: String,
    tool: String,
    side_effect: String,
    status: String,
    what: String,
    changes: Vec<Change>,
    watched: bool,
    undone: bool,
}

/// The way of one file through all steps.
struct Way {
    before: Option<String>,
    after: Option<String>,
    /// Between two steps somebody else has changed it.
    broken: bool,
}

fn failed(e: Failure) -> Error {
    Error::other(e.message)
}

fn mark(tx: &Transaction, id: &str, undone: bool) -> Result<()> {
    tx.prepare_cached(
        "UPDATE tool_executions SET result_json = json_set(result_json, '$.undone', json(?2)) WHERE id = ?1",
    )?
    .execute(params![id, if undone { "true" } else { "false" }])?;
    Ok(())
}

impl Toolbox {
    /// Puts files back as they were before a call. Files that were changed again since then stay as they are, and then
    /// nothing is done at all.
    pub fn undo(&self, execution_id: &str, workspace: &Workspace) -> Result<Vec<String>> {
        self.turn(execution_id, workspace, true)
    }

    /// Brings back what was taken back.
    pub fn redo(&self, execution_id: &str, workspace: &Workspace) -> Result<Vec<String>> {
        self.turn(execution_id, workspace, false)
    }

    fn turn(&self, id: &str, w: &Workspace, back: bool) -> Result<Vec<String>> {
        let found: Option<(Owner, Option<String>)> = self.db.read(|c| {
            store::optional(c.query_row(
                "SELECT project_id, run_id, task_id, result_json FROM tool_executions WHERE id = ?1",
                [id],
                |r| Ok((Owner { project_id: r.get(0)?, run_id: r.get(1)?, task_id: r.get(2)? }, r.get(3)?)),
            ))
        })?;
        let (owner, text) = found.unwrap_or_default();
        let mut result: Value = serde_json::from_str(&text.unwrap_or_default()).unwrap_or(Value::Null);
        let list = if back { &result["changes"] } else { &result["redo"] };
        let changes: Vec<Change> = serde_json::from_value(list.clone()).unwrap_or_default();
        if changes.is_empty() || (result["undone"] == true) == back {
            return Err(Error::other("There is nothing to undo here."));
        }
        // First look at all of them, so that nothing is done by halves.
        for change in &changes {
            let path = w.target(&change.path).map_err(|e| Error::other(e.to_string()))?;
            if std::fs::read(&path).ok().map(|b| hash(&b)) != change.after_hash {
                let why = format!("\"{}\" was changed again since then, so it was left as it is.", change.path);
                return Err(Error::other(why));
            }
        }
        let done = self.put_back(&owner, w, changes.iter().map(|c| (c.path.clone(), c.before.clone())))?;
        let paths = done.iter().map(|c| c.path.clone()).collect();
        result["undone"] = back.into();
        result["redo"] = if back { json!(done) } else { Value::Null };
        // Steps that were taken back by this one count again, and the other way round.
        let steps: Vec<String> = serde_json::from_value(result["steps"].clone()).unwrap_or_default();
        self.db.write(|tx| {
            tx.execute("UPDATE tool_executions SET result_json = ?2 WHERE id = ?1", params![id, result.to_string()])?;
            steps.iter().try_for_each(|step| mark(tx, step, !back))
        })?;
        self.told_by_hand(&owner, w, &done);
        Ok(paths)
    }

    /// `before`: under which name the old content is kept. None: the file was not there.
    fn put_back(
        &self,
        owner: &Owner,
        w: &Workspace,
        files: impl Iterator<Item = (String, Option<String>)>,
    ) -> Result<Vec<Change>> {
        let files = files.map(|(path, before)| {
            let bytes = before.map(|id| self.shelf.bytes(&id)).transpose();
            bytes.map(|b| (path, b)).map_err(|e| Failure::failed(e.to_string()))
        });
        merge::put(&self.shelf, owner, w, files).map_err(failed)
    }

    fn told_by_hand(&self, owner: &Owner, w: &Workspace, changes: &[Change]) {
        let Some(project) = owner.project_id.as_deref() else { return };
        self.not_by_a_program(project, w, changes);
        self.changed(project);
        self.hub.changed("state");
    }

    /// What was done in a conversation, in the order in which it ended.
    fn ledger(&self, conversation_id: &str) -> Result<Vec<Entry>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT rowid, id, run_id, task_id, call_id, tool, side_effect, status,
                   coalesce(json_extract(result_json, '$.what'), json_extract(result_json, '$.summary'), tool),
                   json_extract(result_json, '$.changes'), coalesce(json_extract(result_json, '$.watched'), 0),
                   coalesce(json_extract(result_json, '$.undone'), 0)
                 FROM tool_executions WHERE conversation_id = ?1 OR run_id IN (SELECT id FROM runs WHERE conversation_id = ?1)
                   OR run_id IN (SELECT run_id FROM messages WHERE conversation_id = ?1)
                 ORDER BY coalesce(completed_at, created_at), rowid",
            )?;
            let rows = s.query_map([conversation_id], |r| {
                let changes: Option<String> = r.get(9)?;
                Ok(Entry {
                    row: r.get(0)?,
                    id: r.get(1)?,
                    run_id: r.get(2)?,
                    task_id: r.get(3)?,
                    call_id: r.get(4)?,
                    tool: r.get(5)?,
                    side_effect: r.get(6)?,
                    status: r.get(7)?,
                    what: r.get(8)?,
                    changes: changes.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(),
                    watched: r.get(10)?,
                    undone: r.get(11)?,
                })
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Looks at what would be done, and changes nothing. `messages`: the whole conversation. `n`: the first message that is
    /// to be gone.
    pub fn way_back(
        &self,
        conversation_id: &str,
        messages: &[Stored],
        n: i64,
        workspace: Option<&Workspace>,
    ) -> Result<Back> {
        let (stay, go): (Vec<&Stored>, Vec<&Stored>) = messages.iter().partition(|m| m.n < n);
        if go.is_empty() {
            return Err(Error::other("This step is no longer there."));
        }
        // Calls of a run that goes on after `n`, and those of them that were made before.
        let runs: HashSet<&str> = go.iter().filter_map(|m| m.run_id.as_deref()).collect();
        let begun: HashSet<&str> = stay.iter().filter_map(|m| m.run_id.as_deref()).collect();
        let made: HashSet<(&str, &str)> = stay
            .iter()
            .filter_map(|m| Some((m.run_id.as_deref()?, &m.message)))
            .flat_map(|(run, m)| m.tool_calls.iter().map(move |c| (run, c.id.as_str())))
            .collect();
        let ledger = self.ledger(conversation_id)?;
        let goes = |e: &&Entry| {
            e.run_id.as_deref().is_some_and(|run| {
                let before = made.contains(&(run, e.call_id.as_str())) || e.task_id.is_some();
                runs.contains(run) && !(begun.contains(run) && before)
            })
        };
        let mut back = Back { messages: go.len(), ..Default::default() };
        // Everything after the first of them came later, whoever did it.
        let Some(first) = ledger.iter().filter(goes).map(|e| e.row).min() else { return Ok(back) };
        let ended = [ExecutionStatus::Succeeded, ExecutionStatus::Failed, ExecutionStatus::OutcomeUnknown];
        let ended = ended.map(|s| s.as_str());
        let later = |e: &&Entry| e.row >= first && !e.undone && e.tool != NAME && ended.contains(&e.status.as_str());
        let later: Vec<&Entry> = ledger.iter().filter(later).collect();
        let kept = self.hashes(later.iter().flat_map(|e| &e.changes).filter_map(|c| c.before.as_deref()))?;
        let mut ways: BTreeMap<&str, Way> = BTreeMap::new();
        for (step, change) in later.iter().flat_map(|e| e.changes.iter().map(move |c| (e, c))) {
            let was = change.before.as_ref().and_then(|id| kept.get(id));
            match ways.get_mut(change.path.as_str()) {
                Some(way) => {
                    way.broken |= way.after.as_ref() != was;
                    way.after.clone_from(&change.after_hash);
                }
                None => {
                    let (before, after) = (change.before.clone(), change.after_hash.clone());
                    ways.insert(&change.path, Way { before, after, broken: false });
                }
            }
            match back.steps.iter_mut().find(|(id, _)| *id == step.id) {
                Some((_, paths)) => paths.push(change.path.clone()),
                None => back.steps.push((step.id.clone(), vec![change.path.clone()])),
            }
        }
        for (path, way) in ways {
            let real = workspace.and_then(|w| w.target(path).ok());
            let now = real.as_ref().and_then(|p| std::fs::read(p).ok()).map(|b| hash(&b));
            let was = way.before.as_ref().map(|id| kept.get(id));
            if real.is_some() && now.as_ref() == was.flatten() && was != Some(None) {
                continue;
            }
            let kind = match (&now, &way.before) {
                (_, None) => Kind::Gone,
                (None, _) => Kind::New,
                _ => Kind::Changed,
            };
            back.files.push(PutBack {
                path: path.to_string(),
                kind,
                others: way.broken || now != way.after,
                lost: real.is_none() || was == Some(None),
                before: way.before,
            });
        }
        for e in later.iter().filter(|e| !matches!(e.side_effect.as_str(), "none" | "read_only" | "uses_network")) {
            // A tool that names its changes has done nothing else.
            if !e.changes.is_empty() && !e.watched {
                continue;
            }
            back.stays.push(Stays { what: e.what.clone(), unseen: !e.watched });
        }
        Ok(back)
    }

    /// The content of files that are kept, as a hash.
    fn hashes<'a>(&self, ids: impl Iterator<Item = &'a str>) -> Result<HashMap<String, String>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT content_hash FROM artifacts WHERE id = ?1")?;
            let mut out = HashMap::new();
            for id in ids {
                if let Some(hash) = store::optional(s.query_row([id], |r| r.get(0)))? {
                    out.insert(id.to_string(), hash);
                }
            }
            Ok(out)
        })
    }

    /// Puts the files back that `back` names. `others`: also those that somebody else has changed. Returns the line in the
    /// ledger, with which this can be undone. None: there was nothing to do.
    pub fn go_back(
        &self,
        conversation_id: &str,
        back: &Back,
        others: bool,
        project_id: &str,
        workspace: &Workspace,
    ) -> Result<Option<String>> {
        let files: Vec<&PutBack> = back.files.iter().filter(|f| !f.lost && (others || !f.others)).collect();
        if files.is_empty() {
            return Ok(None);
        }
        let (id, now) = (new_id("exec"), self.clock.now());
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        let what = match paths.len() {
            1 => format!("Put back {}", paths[0]),
            n => format!("Put back {n} files"),
        };
        // Like every step it is written down before it begins.
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO tool_executions(id, conversation_id, project_id, call_id, tool, side_effect, arguments_json, arguments_hash, status, created_at, started_at)
                 VALUES (?1, ?2, ?3, ?1, ?4, 'changes_files', ?5, '', 'RUNNING', ?6, ?6)",
                params![id, conversation_id, project_id, NAME, json!({ "files": paths }).to_string(), now],
            )?;
            Ok(())
        })?;
        let owner = Owner { project_id: Some(project_id.into()), ..Default::default() };
        let done = self.put_back(&owner, workspace, files.iter().map(|f| (f.path.clone(), f.before.clone())));
        // A step is taken back when all that it did to files is.
        let stays: HashSet<&str> = back.files.iter().map(|f| f.path.as_str()).filter(|p| !paths.contains(p)).collect();
        let whole = |s: &&(String, Vec<String>)| !s.1.iter().any(|p| stays.contains(p.as_str()));
        let steps: Vec<&str> = back.steps.iter().filter(whole).map(|s| s.0.as_str()).collect();
        let (status, result, error) = match &done {
            Ok(changes) => {
                let result = json!({ "what": what, "summary": what, "changes": changes, "steps": steps });
                (ExecutionStatus::Succeeded, result, None)
            }
            Err(e) => (ExecutionStatus::Failed, json!({ "what": what, "summary": what }), Some(e.to_string())),
        };
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute(
                "UPDATE tool_executions SET status = ?2, result_json = ?3, error = ?4, completed_at = ?5 WHERE id = ?1",
                params![id, status.as_str(), result.to_string(), error, now],
            )?;
            if done.is_ok() {
                steps.iter().try_for_each(|step| mark(tx, step, true))?;
            }
            Ok(())
        })?;
        self.told_by_hand(&owner, workspace, &done?);
        Ok(Some(id))
    }

    /// Calls of a conversation that were taken back since: (run, call).
    pub fn undone(&self, conversation_id: &str) -> Result<HashSet<(String, String)>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT run_id, call_id FROM tool_executions WHERE result_json LIKE '%\"undone\":true%' AND json_extract(result_json, '$.undone') = 1
                   AND run_id IN (SELECT run_id FROM messages WHERE conversation_id = ?1)",
            )?;
            let rows = s.query_map([conversation_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }
}

#[cfg(test)]
#[path = "back_tests.rs"]
mod tests;
