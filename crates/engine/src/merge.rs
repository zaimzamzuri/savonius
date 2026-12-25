//! Brings the work of the agents from the copy into the user's project: all of it or nothing, after one yes.

use crate::shelf::{Owner, Shelf};
use crate::toolbox::{Helper, Offer, Scope, Work};
use serde_json::{Value, json};
use std::path::PathBuf;
use tools::copy::{Difference, Kind, Snapshot};
use tools::{
    Access, Category, Change, Failure, Output, Plan, SideEffect, Workspace, decode, hash, middle_cut, patch,
    write_whole,
};

pub const NAME: &str = "apply_changes";
pub const TITLE: &str = "Put the changes into the project";
/// Begins the reason when a file was changed between the question and the yes.
pub const MEANWHILE: &str = "Nothing was put into the project, because these files were changed there in the meantime:";
/// Longest list of changes that goes along with the question. The rest is counted.
const SHOWN: usize = 300_000;

pub struct Merge {
    shelf: Shelf,
    list: Vec<Difference>,
    snapshot: Snapshot,
}

impl Merge {
    pub fn new(shelf: Shelf, list: Vec<Difference>, snapshot: Snapshot) -> Self {
        Self { shelf, list, snapshot }
    }

    /// One changed file for the eyes of the user.
    pub fn describe(d: &Difference, original: Option<&Workspace>, most: usize) -> Value {
        let before = original.and_then(|w| w.target(&d.path).ok()).and_then(|p| std::fs::read(p).ok());
        let text = |bytes: Option<&Vec<u8>>| bytes.map_or(Some(String::new()), |b| decode(b));
        match (text(before.as_ref()), text(d.after.as_ref())) {
            (Some(a), Some(b)) => {
                let (plus, minus) = patch::counts(&a, &b);
                json!({ "path": d.path, "kind": d.kind, "plus": plus, "minus": minus, "diff": middle_cut(&patch::diff(&a, &b, &d.path), most) })
            }
            _ => json!({ "path": d.path, "kind": d.kind, "plus": 0, "minus": 0, "diff": "", "binary": true }),
        }
    }

    /// All changes as one file that Git and other programs can read.
    pub fn patch(&self, original: Option<&Workspace>) -> String {
        let mut out = String::new();
        for d in &self.list {
            let one = Self::describe(d, original, usize::MAX);
            match one["binary"].as_bool() {
                Some(true) => {
                    out.push_str(&format!("# {}: not a text file, so its content is not shown here\n", d.path))
                }
                _ => out.push_str(one["diff"].as_str().unwrap_or("")),
            }
        }
        out
    }

    /// Files the user changed since the copy was made.
    fn conflicts(&self, w: &Workspace) -> Vec<String> {
        let mut out = Vec::new();
        for d in &self.list {
            let now = w.target(&d.path).ok().and_then(|p| std::fs::read(p).ok()).map(|b| hash(&b));
            let same_already = now.is_some() && now == d.after.as_ref().map(|b| hash(b));
            if now.as_ref() != self.snapshot.files.get(&d.path)
                && !same_already
                && !(d.kind == Kind::Gone && now.is_none())
            {
                out.push(d.path.clone());
            }
        }
        out
    }
}

/// Gives each of the files a new content, or takes it away: all of them or none. What was in them before is kept.
pub fn put(
    shelf: &Shelf,
    owner: &Owner,
    w: &Workspace,
    files: impl Iterator<Item = tools::Result<(String, Option<Vec<u8>>)>>,
) -> tools::Result<Vec<Change>> {
    let mut done: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    let mut changes = Vec::new();
    for file in files {
        let step = || -> tools::Result<Change> {
            let (shown, new) = file?;
            let path = w.target(&shown)?;
            let old = match std::fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                // What cannot be read cannot be kept either.
                Err(e) => return Err(Failure::failed(format!("{shown}: {e}"))),
            };
            let kept = match &old {
                Some(bytes) => {
                    let a = shelf.add(owner, &shown, "application/octet-stream", bytes);
                    Some(a.map_err(|e| Failure::failed(e.to_string()))?.id)
                }
                None => None,
            };
            match &new {
                Some(bytes) => write_whole(&path, &shown, bytes)?,
                None if old.is_some() => {
                    std::fs::remove_file(&path).map_err(|e| Failure::failed(format!("{shown}: {e}")))?
                }
                None => {}
            }
            done.push((path, old));
            Ok(Change { path: shown, before: kept, after_hash: new.as_ref().map(|b| hash(b)) })
        };
        match step() {
            Ok(change) => changes.push(change),
            Err(e) => {
                // Half of the changes would be worse than none.
                for (path, old) in done.iter().rev() {
                    let _ = match old {
                        Some(bytes) => std::fs::write(path, bytes),
                        None => std::fs::remove_file(path),
                    };
                }
                return Err(Failure::failed(format!(
                    "Nothing was changed, because one file could not be written. {}",
                    e.message
                )));
            }
        }
    }
    Ok(changes)
}

/// The first names of a list that may be long.
fn few(names: &[&str]) -> String {
    let more = if names.len() > 10 { format!(" and {} more", names.len() - 10) } else { String::new() };
    format!("{}{more}", names.iter().take(10).copied().collect::<Vec<_>>().join(", "))
}

impl Helper for Merge {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        vec![Offer {
            name: NAME.into(),
            title: TITLE.into(),
            description: "Brings the finished work into the project folder.".into(),
            category: Category::Files,
            access: Access::Write,
            side_effect: SideEffect::ChangesFiles,
            timeout_ms: 300_000,
            idempotent: false,
            needs_project: true,
            returns: "The files that changed.".into(),
            source: "built in".into(),
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        }]
    }

    fn plan(&self, _: &str, _: &Value, scope: &Scope) -> tools::Result<Plan> {
        let w = scope.workspace.as_ref().ok_or_else(|| Failure::refused("There is no project folder."))?;
        let mut left = SHOWN;
        let mut files = Vec::new();
        for d in &self.list {
            let mut one = Self::describe(d, Some(w), 40_000);
            let size = one["diff"].as_str().map_or(0, str::len);
            if size > left {
                one["diff"] = "(too long to show here)".into();
            } else {
                left -= size;
            }
            files.push(one);
        }
        let n = self.list.len();
        let mut plan = Plan::new(
            Access::Write,
            format!("Put {n} changed {} into the project", if n == 1 { "file" } else { "files" }),
        );
        // These two are asked about every time, whatever was allowed before.
        let mut risks = Vec::new();
        let gone: Vec<&str> = self.list.iter().filter(|d| d.kind == Kind::Gone).map(|d| d.path.as_str()).collect();
        if !gone.is_empty() {
            risks.push(format!("Deletes from the project: {}.", few(&gone)));
        }
        let conflicts = self.conflicts(w);
        if !conflicts.is_empty() {
            let names: Vec<&str> = conflicts.iter().map(String::as_str).collect();
            risks.push(format!(
                "You changed these files yourself while the agents were working, and your version would be replaced: {}.",
                few(&names)
            ));
        }
        if !risks.is_empty() {
            plan.risk = Some(format!("{} You can take it back afterwards.", risks.join(" ")));
        }
        plan.details = json!({ "files": files, "conflicts": conflicts });
        Ok(plan)
    }

    fn run<'a>(&'a self, _: &'a str, _: &'a Value, plan: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            let w = scope.workspace.as_ref().ok_or_else(|| Failure::refused("There is no project folder."))?;
            // The yes was for the files as they were then. A question can stay open for hours.
            let seen: Vec<&str> =
                plan.details["conflicts"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let now = self.conflicts(w);
            let new: Vec<&str> = now.iter().map(String::as_str).filter(|c| !seen.contains(c)).collect();
            if !new.is_empty() {
                return Err(Failure::failed(format!("{MEANWHILE} {}.", few(&new))));
            }
            let files = self.list.iter().map(|d| Ok((d.path.clone(), d.after.clone())));
            let changes = put(&self.shelf, &scope.owner(), w, files)?;
            let list: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
            let text = format!("These files are in the project now: {}", list.join(", "));
            Ok(Output { changes: changes.clone(), ..Output::new(format!("Changed {} files", list.len()), text) })
        })
    }
}
