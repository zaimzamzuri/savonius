//! Carries what happens to whoever is watching. The single words of an answer only pass by, everything else is written down.

use domain::clock::SharedClock;
use domain::event::{Envelope, RunEvent};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use store::{Db, Result, params};
use tokio::sync::broadcast;

/// So many events are kept for a window that lost its connection for a moment.
const KEPT: usize = 20_000;

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub id: u64,
    #[serde(flatten)]
    pub envelope: Envelope,
}

struct State {
    last: u64,
    recent: VecDeque<Arc<Item>>,
    /// The number of the last event of each run that is at work.
    seqs: HashMap<String, i64>,
}

pub struct Hub {
    db: Arc<Db>,
    clock: SharedClock,
    state: Mutex<State>,
    out: broadcast::Sender<Arc<Item>>,
}

/// What a watcher gets: the events it missed, and the ones to come.
pub struct Watch {
    pub missed: Vec<Arc<Item>>,
    pub next: broadcast::Receiver<Arc<Item>>,
    /// Too much was missed. The watcher has to load everything again.
    pub reset: bool,
    pub last: u64,
}

impl Hub {
    pub fn new(db: Arc<Db>, clock: SharedClock) -> Self {
        // Numbers from an earlier start of the app must never look like new ones.
        let last = clock.now().max(0) as u64 * 1_000;
        let state = State { last, recent: VecDeque::new(), seqs: HashMap::new() };
        Self { db, clock, state: Mutex::new(state), out: broadcast::channel(4_096).0 }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Never call this inside a database transaction: it writes to the database itself.
    pub fn publish(&self, run_id: &str, task_id: Option<&str>, event: RunEvent) {
        let mut state = self.state();
        let seq = if run_id.is_empty() {
            0
        } else {
            let known = state.seqs.get(run_id).copied().unwrap_or_else(|| self.last_seq(run_id));
            state.seqs.insert(run_id.to_string(), known + 1);
            known + 1
        };
        let envelope = Envelope {
            seq,
            run_id: run_id.to_string(),
            task_id: task_id.map(str::to_string),
            at: self.clock.now(),
            event,
        };
        if !envelope.event.passes_by()
            && !run_id.is_empty()
            && let Err(e) = self.write(&envelope)
        {
            tracing::error!("an event could not be written down: {e}");
        }
        state.last += 1;
        let item = Arc::new(Item { id: state.last, envelope });
        state.recent.push_back(item.clone());
        if state.recent.len() > KEPT {
            state.recent.pop_front();
        }
        // Nobody may be watching, and that is fine.
        let _ = self.out.send(item);
    }

    /// Tells every window that a list is out of date.
    pub fn changed(&self, what: &str) {
        self.publish("", None, RunEvent::Changed { what: what.into() });
    }

    fn last_seq(&self, run_id: &str) -> i64 {
        self.db
            .read(|c| {
                Ok(c.query_row("SELECT coalesce(max(seq), 0) FROM run_events WHERE run_id = ?1", [run_id], |r| {
                    r.get(0)
                })?)
            })
            .unwrap_or(0)
    }

    fn write(&self, e: &Envelope) -> Result<()> {
        let event = serde_json::to_string(&e.event)?;
        self.db.write(|tx| {
            // An answer for another program may belong to no stored run.
            tx.prepare_cached(
                "INSERT INTO run_events(run_id, seq, task_id, at, event_json) SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM runs WHERE id = ?1)",
            )?
            .execute(params![e.run_id, e.seq, e.task_id, e.at, event])?;
            Ok(())
        })
    }

    /// `after`: the number of the last event the watcher saw. None: only what comes from now on.
    pub fn watch(&self, after: Option<u64>) -> Watch {
        let state = self.state();
        let oldest = state.recent.front().map_or(state.last + 1, |i| i.id);
        let reset = after.is_some_and(|a| a + 1 < oldest || a > state.last);
        let missed = match after {
            Some(a) if !reset => state.recent.iter().filter(|i| i.id > a).cloned().collect(),
            _ => vec![],
        };
        Watch { missed, next: self.out.subscribe(), reset, last: state.last }
    }

    /// The number just before the first event that is still known of these runs. A window that opens in the middle of an
    /// answer starts from there and has the whole text.
    pub fn before_runs(&self, runs: &[String]) -> Option<u64> {
        let state = self.state();
        state.recent.iter().find(|i| runs.contains(&i.envelope.run_id)).map(|i| i.id - 1)
    }

    /// What was written down about a run.
    pub fn history(&self, run_id: &str, after: i64) -> Result<Vec<Envelope>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT seq, task_id, at, event_json FROM run_events WHERE run_id = ?1 AND seq > ?2 ORDER BY seq",
            )?;
            let mut rows = s.query(params![run_id, after])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                // An event this version no longer knows is left out.
                if let Ok(event) = serde_json::from_str(&r.get::<_, String>(3)?) {
                    out.push(Envelope {
                        seq: r.get(0)?,
                        run_id: run_id.to_string(),
                        task_id: r.get(1)?,
                        at: r.get(2)?,
                        event,
                    });
                }
            }
            Ok(out)
        })
    }

    /// The run is over, so its counter can go.
    pub fn forget(&self, run_id: &str) {
        self.state().seqs.remove(run_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::ManualClock;

    fn hub() -> Hub {
        let db = Arc::new(Db::memory().unwrap());
        db.write(|tx| {
            tx.execute("INSERT INTO runs(id, mode, status, objective, created_at, updated_at) VALUES ('r', 'smart', 'RUNNING', '-', 0, 0)", [])?;
            Ok(())
        })
        .unwrap();
        Hub::new(db, ManualClock::at(1_000))
    }
    fn word(text: &str) -> RunEvent {
        RunEvent::TextDelta { text: text.into() }
    }

    #[test]
    fn words_pass_by_and_the_rest_is_kept() {
        let hub = hub();
        let mut watch = hub.watch(None);
        hub.publish("r", None, RunEvent::MessageStarted { message_id: "m".into() });
        hub.publish("r", Some("t"), word("Hi"));
        hub.publish("r", None, RunEvent::RunCompleted { status: "COMPLETED".into() });
        let seen: Vec<i64> = (0..3).map(|_| watch.next.try_recv().unwrap().envelope.seq).collect();
        assert_eq!(seen, [1, 2, 3]);
        let kept = hub.history("r", 0).unwrap();
        assert_eq!(kept.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(hub.history("r", 1).unwrap().len(), 1);
        hub.forget("r");
        hub.publish("r", None, RunEvent::RunCancelled {});
        assert_eq!(hub.history("r", 3).unwrap()[0].seq, 4, "the count goes on where it was");
    }

    #[test]
    fn a_watcher_that_comes_back_gets_what_it_missed() {
        let hub = hub();
        hub.publish("r", None, word("a"));
        let last = hub.watch(None).last;
        hub.publish("r", None, word("b"));
        hub.changed("providers");
        let back = hub.watch(Some(last));
        assert!(!back.reset && back.missed.len() == 2);
        assert!(hub.watch(Some(last + 2)).missed.is_empty());
        assert!(hub.watch(Some(5)).reset, "numbers from an earlier start");
        assert!(hub.watch(Some(last + 99)).reset, "numbers from nowhere");
    }
}
