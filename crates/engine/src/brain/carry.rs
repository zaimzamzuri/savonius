//! The Brain in one file, for another computer. There it is merged with what is known already: nothing comes twice, and of
//! two versions of a note the newer one stays. A file of somebody else gives no note any weight before the user says yes.

use super::{Brain, LONGEST, Note, State, YOU, a_kind, insert, plain};
use domain::brand::brand;
use domain::clock::format_time;
use domain::ids::{is_plain, new_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use store::{Connection, Error, Result, params};

const KIND: &str = "brain";
const VERSION: u32 = 1;
/// It came with a file that the user did not make themselves.
pub const FILE: &str = "file";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Carry {
    /// Which program made it, for whoever finds the file later.
    pub app: String,
    pub kind: String,
    pub version: u32,
    pub made_at: String,
    pub projects: Vec<Place>,
    pub notes: Vec<Carried>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub id: String,
    pub name: String,
}

/// A note without what only makes sense on the computer it comes from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Carried {
    pub id: String,
    /// The id of its project. None: it holds everywhere.
    pub project: Option<String>,
    pub kind: String,
    pub text: String,
    pub source: String,
    pub pinned: bool,
    pub private: bool,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instead_of: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What the user says about a file before it comes in.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// The user made it themselves, on another computer. Otherwise every note waits for a yes.
    pub mine: bool,
    /// Where the notes of a project in the file go: a project here, or "" for everywhere. One that is not named goes to
    /// the project that is the same here, and nowhere if there is none.
    pub places: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Sum {
    pub added: usize,
    /// Newer versions of notes that were here.
    pub renewed: usize,
    /// They are here already.
    pub same: usize,
    /// Of projects that nobody named, or empty, or too long.
    pub left_out: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Preview {
    pub made_at: String,
    pub notes: usize,
    pub private: usize,
    pub waiting: usize,
    pub projects: Vec<Found>,
    /// What would become of them if they came in like this.
    pub sum: Sum,
}

/// A project in the file, and the one that is the same here.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    #[serde(flatten)]
    pub place: Place,
    pub notes: usize,
    pub here: Option<Place>,
}

enum Step {
    Add(Note),
    /// Takes the place of the note with the same id.
    Renew(Note),
}

/// Fails with what to do when this is no such file.
pub fn read(text: &[u8]) -> Result<Carry> {
    of(serde_json::from_slice(text).unwrap_or_default())
}

pub fn of(value: Value) -> Result<Carry> {
    let file: Carry = serde_json::from_value(value).unwrap_or_default();
    if file.kind != KIND {
        return Err(Error::other("This is not a file of the Brain. Choose the one you exported."));
    }
    if file.version > VERSION {
        return Err(Error::other(format!(
            "A newer version of {} made this file. Update the app here first.",
            brand().name
        )));
    }
    Ok(file)
}

fn places(c: &Connection) -> Result<Vec<Place>> {
    let mut s = c.prepare_cached("SELECT id, name FROM projects ORDER BY name")?;
    let rows = s.query_map([], |r| Ok(Place { id: r.get(0)?, name: r.get(1)? }))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// The same project here: by its id if the data came from there once, otherwise by its name.
fn same_place<'a>(theirs: &Place, ours: &'a [Place]) -> Option<&'a Place> {
    let name = theirs.name.trim().to_lowercase();
    ours.iter().find(|p| p.id == theirs.id).or_else(|| ours.iter().find(|p| p.name.trim().to_lowercase() == name))
}

impl Brain {
    /// `project`: None is everything, Some("") only what holds everywhere. Keys never stand in a note, so none is in here.
    pub fn export(&self, project: Option<&str>, private: bool) -> Result<Carry> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT * FROM memories WHERE (?1 IS NULL OR coalesce(project_id, '') = ?1) AND (private = 0 OR ?2) ORDER BY n",
            )?;
            let rows = s.query_map(params![project, private], super::note)?;
            let notes: Vec<Note> = rows.collect::<std::result::Result<_, _>>()?;
            let mut projects = places(c)?;
            projects.retain(|p| notes.iter().any(|n| n.project_id.as_ref() == Some(&p.id)));
            let carried = notes.into_iter().map(|n| Carried {
                id: n.id,
                project: n.project_id,
                kind: n.kind,
                text: self.redactor.clean(&n.text),
                source: n.source,
                pinned: n.pinned,
                private: n.private,
                state: n.state.as_str().into(),
                why: n.why,
                instead_of: n.instead_of,
                created_at: n.created_at,
                updated_at: n.updated_at,
            });
            Ok(Carry {
                app: brand().name.clone(),
                kind: KIND.into(),
                version: VERSION,
                made_at: format_time(self.clock.now()),
                projects,
                notes: carried.collect(),
            })
        })
    }

    pub fn preview(&self, file: &Carry) -> Result<Preview> {
        self.db.read(|c| {
            let ours = places(c)?;
            let of = |id: &str| file.notes.iter().filter(|n| n.project.as_deref() == Some(id)).count();
            let found = file.projects.iter().map(|p| Found {
                place: p.clone(),
                notes: of(&p.id),
                here: same_place(p, &ours).cloned(),
            });
            let (_, sum) = self.steps(c, file, &Choice { mine: true, ..Default::default() })?;
            Ok(Preview {
                made_at: file.made_at.clone(),
                notes: file.notes.len(),
                private: file.notes.iter().filter(|n| n.private).count(),
                waiting: file.notes.iter().filter(|n| n.state == State::Waiting.as_str()).count(),
                projects: found.collect(),
                sum,
            })
        })
    }

    pub fn import(&self, file: &Carry, choice: &Choice) -> Result<Sum> {
        self.db.write(|tx| {
            let (steps, sum) = self.steps(tx, file, choice)?;
            for step in steps {
                match step {
                    Step::Add(n) => insert(tx, &n)?,
                    Step::Renew(n) => {
                        tx.prepare_cached(
                            "UPDATE memories SET project_id = ?2, kind = ?3, text = ?4, source = ?5, pinned = ?6, private = ?7,
                               state = ?8, why = ?9, updated_at = ?10 WHERE id = ?1",
                        )?
                        .execute(params![
                            n.id,
                            n.project_id,
                            n.kind,
                            n.text,
                            n.source,
                            n.pinned,
                            n.private,
                            n.state.as_str(),
                            n.why,
                            n.updated_at
                        ])?;
                    }
                }
            }
            Ok(sum)
        })
    }

    fn steps(&self, c: &Connection, file: &Carry, choice: &Choice) -> Result<(Vec<Step>, Sum)> {
        let ours = places(c)?;
        let place = |theirs: &str| -> Option<Option<String>> {
            let named = match choice.places.get(theirs) {
                Some(id) if id.is_empty() => return Some(None),
                Some(id) => ours.iter().find(|p| p.id == *id),
                None => file.projects.iter().find(|p| p.id == theirs).and_then(|p| same_place(p, &ours)),
            };
            named.map(|p| Some(p.id.clone()))
        };
        // What is here: by its id, and by its place and words.
        let mut when: HashMap<String, i64> = HashMap::new();
        let mut words: HashMap<(Option<String>, String), String> = HashMap::new();
        let mut s = c.prepare_cached("SELECT id, project_id, text, updated_at FROM memories")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            let (id, text): (String, String) = (r.get(0)?, r.get(2)?);
            when.insert(id.clone(), r.get(3)?);
            words.insert((r.get(1)?, plain(&text)), id);
        }
        let now = self.clock.now();
        let (mut steps, mut sum) = (Vec::new(), Sum::default());
        for n in &file.notes {
            let text = self.redactor.clean(n.text.trim());
            let project = match n.project.as_deref().filter(|p| !p.is_empty()) {
                Some(theirs) => place(theirs),
                None => Some(None),
            };
            let Some(project_id) = project.filter(|_| !text.is_empty() && text.chars().count() <= LONGEST) else {
                sum.left_out += 1;
                continue;
            };
            // A time that is still to come would win against every change made here.
            let updated_at = n.updated_at.min(now);
            let old = when.get(&n.id).copied();
            let key = (project_id.clone(), plain(&text));
            if words.contains_key(&key) || old.is_some_and(|at| at >= updated_at) {
                sum.same += 1;
                continue;
            }
            // What the user wrote stays theirs. From somebody else everything is only a proposal, also a newer version.
            let id = if is_plain(&n.id) && (choice.mine || old.is_none()) { n.id.clone() } else { new_id("note") };
            let theirs = "It comes from a file that somebody else made.";
            let state = if choice.mine { State::of(&n.state) } else { State::Waiting };
            let instead_of = if choice.mine { n.instead_of.clone() } else { old.map(|_| n.id.clone()) };
            let note = Note {
                project_id,
                kind: a_kind(Some(&n.kind)).unwrap_or("note").into(),
                text,
                source: match n.source.as_str() {
                    _ if !choice.mine => FILE.into(),
                    source @ (super::AGENT | super::LEARNED | FILE) => source.into(),
                    _ => YOU.into(),
                },
                pinned: n.pinned && choice.mine,
                private: n.private,
                state,
                why: if choice.mine { n.why.as_deref().map(|w| self.redactor.clean(w)) } else { Some(theirs.into()) },
                instead_of: instead_of.filter(|id| when.contains_key(id)),
                created_at: n.created_at.min(now),
                updated_at,
                id: id.clone(),
                ..Default::default()
            };
            words.insert(key, id.clone());
            when.insert(id, updated_at);
            if choice.mine && old.is_some() {
                sum.renewed += 1;
                steps.push(Step::Renew(note));
            } else {
                sum.added += 1;
                steps.push(Step::Add(note));
            }
        }
        Ok((steps, sum))
    }
}
