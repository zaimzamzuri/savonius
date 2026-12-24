//! The tasks of a run: what a plan may look like, how tasks are stored and change state, and how many work at once.

use crate::hub::Hub;
use crate::kits::Kits;
use domain::clock::SharedClock;
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::task::TaskStatus;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use store::{Db, Error, Result, Row, params};
use tokio::sync::Notify;

// Plans -----------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub key: String,
    pub title: String,
    pub role: String,
    pub objective: String,
    pub depends_on: Vec<String>,
    pub files: Vec<String>,
    pub done_when: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub summary: String,
    pub tasks: Vec<Step>,
}

impl Plan {
    pub fn schema(kits: &Kits) -> Value {
        let roles: Vec<&str> = kits.roles.iter().map(|r| r.id.as_str()).collect();
        let list = |what: &str| json!({ "type": "array", "items": { "type": "string" }, "description": what });
        let text = |what: &str| json!({ "type": "string", "description": what });
        json!({
            "type": "object", "additionalProperties": false, "required": ["summary", "tasks"],
            "properties": {
                "summary": text("The plan in one or two sentences, for the user."),
                "tasks": { "type": "array", "minItems": 1, "items": {
                    "type": "object", "additionalProperties": false,
                    "required": ["key", "title", "role", "objective", "depends_on", "files", "done_when"],
                    "properties": {
                        "key": text("A short name, such as \"api\"."),
                        "title": text("What it is, in a few words."),
                        "role": { "type": "string", "enum": roles, "description": "Who does it." },
                        "objective": text("The whole task, clear to somebody who reads nothing else."),
                        "depends_on": list("Keys of tasks whose result it needs."),
                        "files": list("Files it will create or change."),
                        "done_when": list("How to check that it is finished."),
                    } } }
            }
        })
    }

    /// What is wrong with it, in words for the model that made it.
    pub fn check(&self, kits: &Kits, most: u32) -> std::result::Result<(), String> {
        if self.tasks.is_empty() {
            return Err("It has no tasks.".into());
        }
        if self.tasks.len() > most as usize {
            return Err(format!("It has {} tasks, and {most} is the most.", self.tasks.len()));
        }
        let mut keys = HashSet::new();
        for t in &self.tasks {
            if t.key.trim().is_empty() || !keys.insert(t.key.as_str()) {
                return Err(format!("The key \"{}\" is empty or used twice.", t.key));
            }
            if kits.role(&t.role).is_none() {
                return Err(format!("There is no role \"{}\".", t.role));
            }
            if t.objective.trim().chars().count() < 12 {
                return Err(format!("The objective of \"{}\" is too short to work from.", t.key));
            }
        }
        for t in &self.tasks {
            if let Some(d) = t.depends_on.iter().find(|d| !keys.contains(d.as_str())) {
                return Err(format!("\"{}\" depends on \"{d}\", which is not in the plan.", t.key));
            }
        }
        // Take away whatever waits for nothing until nothing is left. What stays waits for itself.
        let mut left: BTreeMap<&str, HashSet<&str>> =
            self.tasks.iter().map(|t| (t.key.as_str(), t.depends_on.iter().map(String::as_str).collect())).collect();
        while !left.is_empty() {
            let free: Vec<&str> = left.iter().filter(|(_, d)| d.is_empty()).map(|(k, _)| *k).collect();
            if free.is_empty() {
                let names: Vec<&str> = left.keys().copied().collect();
                return Err(format!("These tasks wait for each other in a circle: {}.", names.join(", ")));
            }
            for key in free {
                left.remove(key);
                left.values_mut().for_each(|d| {
                    d.remove(key);
                });
            }
        }
        Ok(())
    }
}

// Stored tasks ------------------------------------------------------------------------------------

/// What a task needs besides its objective.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskSpec {
    pub done_when: Vec<String>,
    pub files: Vec<String>,
    pub writes: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskOutput {
    pub report: String,
    pub route: String,
    pub lineage: String,
    pub files: Vec<String>,
    pub model_calls: u32,
    pub tool_calls: u32,
    /// It had to stop before it was done, and why.
    pub limited: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Task {
    pub id: String,
    pub run_id: String,
    pub parent_task_id: Option<String>,
    pub key: String,
    pub role: String,
    pub title: String,
    pub objective: String,
    pub priority: i64,
    pub depth: u32,
    pub status: TaskStatus,
    pub spec: TaskSpec,
    pub output: Option<TaskOutput>,
    pub error: Option<String>,
    pub attempts: u32,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    /// Ids of the tasks it waits for, and whether it also goes on when they failed.
    pub depends_on: Vec<(String, bool)>,
}

#[derive(Debug, Clone, Default)]
pub struct NewTask {
    pub key: String,
    pub role: String,
    pub title: String,
    pub objective: String,
    pub priority: i64,
    pub depth: u32,
    pub parent: Option<String>,
    pub spec: TaskSpec,
    /// Keys of tasks in the same list, or ids of tasks that exist already.
    pub depends_on: Vec<String>,
    pub anyway: bool,
}

pub struct Tasks {
    db: Arc<Db>,
    clock: SharedClock,
    hub: Arc<Hub>,
}

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Task> {
    Ok(Task {
        id: r.get("id")?,
        run_id: r.get("run_id")?,
        parent_task_id: r.get("parent_task_id")?,
        key: r.get("key")?,
        role: r.get("role")?,
        title: r.get("title")?,
        objective: r.get("objective")?,
        priority: r.get("priority")?,
        depth: r.get("depth")?,
        status: r.get::<_, String>("status")?.parse().unwrap_or(TaskStatus::Failed),
        spec: r.json("spec_json")?,
        output: r.get::<_, Option<String>>("output_json")?.and_then(|t| serde_json::from_str(&t).ok()),
        error: r.get("error")?,
        attempts: r.get("attempts")?,
        created_at: r.get("created_at")?,
        started_at: r.get("started_at")?,
        completed_at: r.get("completed_at")?,
        depends_on: vec![],
    })
}

impl Tasks {
    pub fn new(db: Arc<Db>, clock: SharedClock, hub: Arc<Hub>) -> Self {
        Self { db, clock, hub }
    }

    /// Writes a whole list down at once, ready to start.
    pub fn add(&self, run_id: &str, list: &[NewTask]) -> Result<Vec<Task>> {
        let ids: HashMap<&str, String> = list.iter().map(|t| (t.key.as_str(), new_id("task"))).collect();
        let now = self.clock.now();
        self.db.write(|tx| {
            for t in list {
                tx.execute(
                    "INSERT INTO tasks(id, run_id, parent_task_id, key, role, title, objective, priority, depth, status, spec_json, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'QUEUED', ?10, ?11, ?11)",
                    params![ids[t.key.as_str()], run_id, t.parent, t.key, t.role, t.title, t.objective, t.priority, t.depth, serde_json::to_string(&t.spec)?, now],
                )?;
            }
            for t in list {
                for d in &t.depends_on {
                    let on = ids.get(d.as_str()).unwrap_or(d);
                    tx.execute(
                        "INSERT OR IGNORE INTO task_dependencies(task_id, depends_on_task_id, even_if_failed) VALUES (?1, ?2, ?3)",
                        params![ids[t.key.as_str()], on, t.anyway],
                    )?;
                }
            }
            Ok(())
        })?;
        let all = self.of_run(run_id)?;
        let new: Vec<Task> = all.into_iter().filter(|t| ids.values().any(|id| *id == t.id)).collect();
        for t in &new {
            self.tell(t);
        }
        Ok(new)
    }

    pub fn of_run(&self, run_id: &str) -> Result<Vec<Task>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT * FROM tasks WHERE run_id = ?1 ORDER BY created_at, rowid")?;
            let mut tasks: Vec<Task> = s.query_map([run_id], read)?.collect::<std::result::Result<_, _>>()?;
            let mut s = c.prepare_cached(
                "SELECT d.task_id, d.depends_on_task_id, d.even_if_failed FROM task_dependencies d JOIN tasks t ON t.id = d.task_id WHERE t.run_id = ?1",
            )?;
            let mut rows = s.query([run_id])?;
            while let Some(r) = rows.next()? {
                let id: String = r.get(0)?;
                if let Some(t) = tasks.iter_mut().find(|t| t.id == id) {
                    t.depends_on.push((r.get(1)?, r.get(2)?));
                }
            }
            Ok(tasks)
        })
    }

    pub fn get(&self, id: &str) -> Result<Task> {
        let found = self.db.read(|c| store::optional(c.query_row("SELECT * FROM tasks WHERE id = ?1", [id], read)))?;
        found.ok_or_else(|| Error::other("This task is no longer there."))
    }

    /// The only way a task changes its state. False: it cannot go from where it is to there.
    pub fn set(&self, id: &str, status: TaskStatus, error: Option<&str>) -> Result<bool> {
        let now = self.clock.now();
        let changed = self.db.write(|tx| {
            let old: String = tx.query_row("SELECT status FROM tasks WHERE id = ?1", [id], |r| r.get(0))?;
            if !old.parse::<TaskStatus>().is_ok_and(|old| old.may_become(status)) {
                return Ok(false);
            }
            let starts = status == TaskStatus::Running && old == "QUEUED";
            tx.execute(
                "UPDATE tasks SET status = ?2, error = ?3, attempts = attempts + ?4, started_at = CASE WHEN ?4 THEN coalesce(started_at, ?5) ELSE started_at END,
                   completed_at = CASE WHEN ?6 THEN ?5 ELSE NULL END, updated_at = ?5 WHERE id = ?1",
                params![id, status.as_str(), error, starts, now, status.is_final()],
            )?;
            Ok(true)
        })?;
        if changed {
            self.tell(&self.get(id)?);
        }
        Ok(changed)
    }

    pub fn keep_output(&self, id: &str, output: &TaskOutput) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "UPDATE tasks SET output_json = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, serde_json::to_string(output)?, self.clock.now()],
            )?;
            Ok(())
        })
    }

    fn tell(&self, t: &Task) {
        let event = RunEvent::TaskChanged { status: t.status.as_str().into(), title: t.title.clone() };
        self.hub.publish(&t.run_id, Some(&t.id), event);
    }

    /// The last steps of a task, to go on from after a crash. Older ones make room.
    pub fn checkpoint(&self, run_id: &str, task_id: &str, state: &Value) -> Result<()> {
        self.db.write(|tx| {
            tx.prepare_cached("INSERT INTO checkpoints(run_id, task_id, state_json, created_at) VALUES (?1, ?2, ?3, ?4)")?
                .execute(params![run_id, task_id, state.to_string(), self.clock.now()])?;
            tx.prepare_cached(
                "DELETE FROM checkpoints WHERE run_id = ?1 AND task_id = ?2 AND n NOT IN (SELECT n FROM checkpoints WHERE run_id = ?1 AND task_id = ?2 ORDER BY n DESC LIMIT 2)",
            )?
            .execute(params![run_id, task_id])?;
            Ok(())
        })
    }

    pub fn last_checkpoint(&self, run_id: &str, task_id: &str) -> Result<Option<Value>> {
        let all: Vec<String> = self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT state_json FROM checkpoints WHERE run_id = ?1 AND task_id = ?2 ORDER BY n DESC",
            )?;
            Ok(s.query_map([run_id, task_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })?;
        // A broken one, from a crash while it was written, is passed over.
        Ok(all.iter().find_map(|t| serde_json::from_str(t).ok()))
    }

    /// Puts everything that can still be done back in the queue: after a crash, a pause, or for another try.
    pub fn requeue(&self, run_id: &str) -> Result<usize> {
        let mut n = 0;
        for t in self.of_run(run_id)? {
            if t.status != TaskStatus::Queued && t.status != TaskStatus::Completed && t.parent_task_id.is_none() {
                n += self.set(&t.id, TaskStatus::Queued, None)? as usize;
            }
        }
        Ok(n)
    }
}

// How many at once --------------------------------------------------------------------------------

#[derive(Default)]
struct Queue {
    next: u64,
    /// Ticket, project, how deep below the run.
    waiting: Vec<(u64, String, u32)>,
    running: Vec<(String, u32)>,
}

/// Lets only so many agents work at the same time. Projects take turns.
#[derive(Default)]
pub struct Permits {
    queue: Mutex<Queue>,
    changed: Notify,
}

pub struct Permit {
    from: Arc<Permits>,
    project: String,
    depth: u32,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut q = self.from.queue.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = q.running.iter().position(|(p, d)| *p == self.project && *d == self.depth) {
            q.running.swap_remove(i);
        }
        drop(q);
        self.from.changed.notify_waiters();
    }
}

/// Leaves the queue when whoever waited is gone.
struct Ticket<'a>(&'a Permits, u64);

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        self.0.queue.lock().unwrap_or_else(|e| e.into_inner()).waiting.retain(|w| w.0 != self.1);
    }
}

impl Permits {
    /// Every depth has places of its own: an agent that waits for the ones it started must not take their place.
    pub async fn enter(self: &Arc<Self>, project: &str, depth: u32, most: u32, per_project: u32) -> Permit {
        let number = {
            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            q.next += 1;
            let n = q.next;
            q.waiting.push((n, project.to_string(), depth));
            n
        };
        let _ticket = Ticket(self, number);
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            {
                let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                let busy = |p: &str| q.running.iter().filter(|(x, d)| x == p && *d == depth).count();
                let all = q.running.iter().filter(|(_, d)| *d == depth).count();
                let first = q
                    .waiting
                    .iter()
                    .filter(|(_, p, d)| *d == depth && busy(p) < per_project as usize)
                    .min_by_key(|(n, p, _)| (busy(p), *n))
                    .map(|w| w.0);
                if all < most as usize && first == Some(number) {
                    q.waiting.retain(|w| w.0 != number);
                    q.running.push((project.to_string(), depth));
                    drop(q);
                    // The next one in the queue may fit as well.
                    self.changed.notify_waiters();
                    return Permit { from: self.clone(), project: project.to_string(), depth };
                }
            }
            changed.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::ManualClock;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    fn step(key: &str, on: &[&str]) -> Step {
        Step {
            key: key.into(),
            title: key.into(),
            role: "coder".into(),
            objective: "Write the whole thing.".into(),
            depends_on: on.iter().map(|d| d.to_string()).collect(),
            ..Default::default()
        }
    }
    fn plan(tasks: Vec<Step>) -> Plan {
        Plan { summary: "-".into(), tasks }
    }

    #[test]
    fn a_plan_that_cannot_work_is_refused_with_a_reason() {
        let kits = Kits::default();
        let why = |p: Plan| p.check(&kits, 4).unwrap_err();
        assert!(plan(vec![step("a", &[]), step("b", &["a"]), step("c", &["a", "b"])]).check(&kits, 4).is_ok());
        assert!(why(plan(vec![])).contains("no tasks"));
        assert!(why(plan(vec![step("a", &["c"]), step("b", &["a"]), step("c", &["b"])])).contains("circle: a, b, c"));
        assert!(why(plan(vec![step("a", &["a"])])).contains("circle"));
        assert!(why(plan(vec![step("a", &["x"])])).contains("not in the plan"));
        assert!(why(plan(vec![step("a", &[]), step("a", &[])])).contains("used twice"));
        assert!(why(plan((0..5).map(|i| step(&i.to_string(), &[])).collect())).contains("4 is the most"));
        assert!(why(plan(vec![Step { role: "king".into(), ..step("a", &[]) }])).contains("no role"));
        assert!(why(plan(vec![Step { objective: "Do it".into(), ..step("a", &[]) }])).contains("too short"));
        let example = json!({ "summary": "s", "tasks": [plan(vec![step("a", &[])]).tasks[0]] });
        assert!(tools::parse(&Plan::schema(&kits), &example.to_string()).is_ok());
    }

    #[test]
    fn tasks_are_stored_and_change_state_only_in_order() {
        let db = Arc::new(Db::memory().unwrap());
        db.write(|tx| Ok(tx.execute("INSERT INTO runs(id, mode, status, objective, created_at, updated_at) VALUES ('r', 'deep-work', 'RUNNING', '-', 0, 0)", [])?)).unwrap();
        let clock = ManualClock::at(1_000);
        let hub = Arc::new(Hub::new(db.clone(), clock.clone()));
        let tasks = Tasks::new(db, clock, hub.clone());
        let new = |key: &str, on: &[&str]| NewTask {
            key: key.into(),
            role: "coder".into(),
            title: key.to_uppercase(),
            objective: "-".into(),
            depends_on: on.iter().map(|d| d.to_string()).collect(),
            ..Default::default()
        };
        let two = tasks.add("r", &[new("a", &[]), new("b", &["a"])]).unwrap();
        let (a, b) = (&two[0].id, &two[1].id);
        assert_eq!(two[1].depends_on, [(a.clone(), false)]);
        assert!(!tasks.set(a, TaskStatus::Completed, None).unwrap(), "it has not even started");
        assert!(tasks.set(a, TaskStatus::Running, None).unwrap() && tasks.set(a, TaskStatus::Completed, None).unwrap());
        assert!(!tasks.set(a, TaskStatus::Queued, None).unwrap());
        assert!(tasks.set(b, TaskStatus::Running, None).unwrap());
        for n in 0..4 {
            tasks.checkpoint("r", b, &json!({ "n": n })).unwrap();
        }
        assert_eq!(tasks.last_checkpoint("r", b).unwrap(), Some(json!({ "n": 3 })));
        assert_eq!(tasks.requeue("r").unwrap(), 1);
        let b = tasks.get(b).unwrap();
        assert_eq!((b.status, b.attempts), (TaskStatus::Queued, 1));
        assert_eq!(hub.history("r", 0).unwrap().len(), 6);
    }

    #[tokio::test]
    async fn only_so_many_work_at_once_and_projects_take_turns() {
        let permits: Arc<Permits> = Arc::default();
        let (now, most) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let order: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut all = tokio::task::JoinSet::new();
        for i in 0..12 {
            let project = if i < 9 { "big" } else { "small" };
            let (p, now, most, order) = (permits.clone(), now.clone(), most.clone(), order.clone());
            all.spawn(async move {
                let _permit = p.enter(project, 1, 3, 2).await;
                order.lock().unwrap().push(project.to_string());
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(15)).await;
                now.fetch_sub(1, Ordering::SeqCst);
            });
            tokio::task::yield_now().await;
        }
        // An agent further down has places of its own.
        drop(tokio::time::timeout(Duration::from_millis(5), permits.enter("big", 2, 1, 1)).await.unwrap());
        // Somebody who gives up waiting blocks nobody.
        assert!(tokio::time::timeout(Duration::from_millis(1), permits.enter("small", 1, 3, 2)).await.is_err());
        while all.join_next().await.is_some() {}
        assert_eq!(most.load(Ordering::SeqCst), 3);
        let order = order.lock().unwrap();
        let last_small = order.iter().rposition(|p| p == "small").unwrap();
        assert!(last_small < 9, "the small project does not wait for all of the big one: {order:?}");
    }
}
