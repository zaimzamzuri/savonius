//! Questions only the user can answer. Whoever asks waits here until there is a yes or a no.

use crate::hub::Hub;
use domain::clock::{DAY, SharedClock};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::redact::{Redactor, leave_out};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use store::{Db, Error, Result, Row, params};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use tools::permission::{Rule, Say};

/// How long a yes lasts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Remember {
    #[default]
    Once,
    Conversation,
    Project,
    Everywhere,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Verdict {
    pub yes: bool,
    pub remember: Remember,
    /// What the user wants to tell the model along with it.
    pub note: String,
}

/// Everything the user needs to know to answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    pub tool: String,
    pub title: String,
    pub summary: String,
    pub why: String,
    pub can_remember: bool,
    /// Only the app itself takes a yes to this one. A messenger does not.
    pub in_app: bool,
    pub subject: Option<String>,
    pub details: Value,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub execution_id: Option<String>,
    pub conversation_id: Option<String>,
    pub project_id: Option<String>,
    /// Words in it that are written down nowhere, such as a password that is to be typed.
    #[serde(skip)]
    pub hide: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Approval {
    pub id: String,
    pub state: String,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
    #[serde(flatten)]
    pub question: Question,
}

/// A question that is open, with all of it.
struct Open {
    question: Question,
    send: oneshot::Sender<Verdict>,
}

pub struct Approvals {
    db: Arc<Db>,
    clock: SharedClock,
    hub: Arc<Hub>,
    redactor: Arc<Redactor>,
    waiting: Mutex<HashMap<String, Open>>,
}

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Approval> {
    Ok(Approval {
        id: r.get("id")?,
        state: r.get("state")?,
        created_at: r.get("created_at")?,
        resolved_at: r.get("resolved_at")?,
        question: r.json("details_json")?,
    })
}

impl Approvals {
    pub fn new(db: Arc<Db>, clock: SharedClock, hub: Arc<Hub>, redactor: Arc<Redactor>) -> Self {
        Self { db, clock, hub, redactor, waiting: Mutex::default() }
    }

    fn waiting(&self) -> MutexGuard<'_, HashMap<String, Open>> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What is written down. As long as a question is open the user has to see all of it, and that comes from the memory:
    /// a password never reaches the disk.
    fn kept(&self, q: &Question) -> Question {
        let clean = |v: Value| self.redactor.clean_json(&leave_out(&v, &q.hide));
        let text = |t: &str| clean(t.into()).as_str().unwrap_or_default().to_string();
        Question {
            summary: text(&q.summary),
            why: text(&q.why),
            subject: q.subject.as_deref().map(text),
            details: clean(q.details.clone()),
            hide: vec![],
            ..q.clone()
        }
    }

    fn settle(&self, id: &str, state: &str) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "UPDATE approvals SET state = ?2, resolved_at = ?3 WHERE id = ?1 AND state = 'pending'",
                params![id, state, self.clock.now()],
            )?;
            Ok(())
        })
    }

    /// Waits for the user. None: it was stopped before there was an answer.
    pub async fn ask(&self, question: &Question, cancel: &CancellationToken) -> Result<Option<Verdict>> {
        let id = new_id("ok");
        let (send, answer) = oneshot::channel();
        let kept = self.kept(question);
        self.waiting().insert(id.clone(), Open { question: question.clone(), send });
        let written = self.db.write(|tx| {
            tx.execute(
                "INSERT INTO approvals(id, run_id, task_id, execution_id, tool, summary, details_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, kept.run_id, kept.task_id, kept.execution_id, kept.tool, kept.summary, serde_json::to_string(&kept)?, self.clock.now()],
            )?;
            Ok(())
        });
        if let Err(e) = written {
            self.waiting().remove(&id);
            return Err(e);
        }
        let run = question.run_id.clone().unwrap_or_default();
        self.hub.publish(
            &run,
            question.task_id.as_deref(),
            RunEvent::ApprovalRequested {
                approval_id: id.clone(),
                execution_id: question.execution_id.clone().unwrap_or_default(),
                name: kept.tool,
                summary: kept.summary,
            },
        );
        self.hub.changed("approvals");
        let verdict = tokio::select! {
            _ = cancel.cancelled() => None,
            v = answer => v.ok(),
        };
        self.waiting().remove(&id);
        let state = match &verdict {
            None => "withdrawn",
            Some(v) if v.yes => "approved",
            Some(_) => "denied",
        };
        if verdict.is_none() {
            self.settle(&id, "withdrawn")?;
        }
        self.hub.publish(
            &run,
            question.task_id.as_deref(),
            RunEvent::ApprovalResolved { approval_id: id, state: state.into() },
        );
        self.hub.changed("approvals");
        Ok(verdict)
    }

    /// The user's answer. Only the first one counts.
    pub fn resolve(&self, id: &str, verdict: Verdict) -> Result<()> {
        let approval = self.get(id)?;
        let open = self.waiting().remove(id);
        let (Some(Open { question: q, send }), "pending") = (open, approval.state.as_str()) else {
            return Err(Error::other("This question is no longer open."));
        };
        self.settle(id, if verdict.yes { "approved" } else { "denied" })?;
        if verdict.yes && q.can_remember && verdict.remember != Remember::Once {
            self.allow(
                &q.tool,
                q.subject.as_deref(),
                verdict.remember,
                q.project_id.as_deref(),
                q.conversation_id.as_deref(),
            )?;
        }
        let _ = send.send(verdict);
        Ok(())
    }

    /// An open question as a messenger may show it: only what is also written down. False: that is not all of it.
    pub fn from_afar(&self, id: &str) -> Result<(Approval, bool)> {
        let kept = self.kept_at(id)?;
        let all =
            self.waiting().get(id).is_some_and(|o| Question { hide: vec![], ..o.question.clone() } == kept.question);
        Ok((kept, all))
    }

    /// An answer that came through a messenger. It counts once, and a no always does.
    pub fn resolve_from_afar(&self, id: &str, yes: bool) -> Result<()> {
        if yes {
            let (a, all) = self.from_afar(id)?;
            if a.state == "pending" && (a.question.in_app || !all) {
                return Err(Error::other("This one needs your yes in the app itself."));
            }
        }
        self.resolve(id, Verdict { yes, ..Default::default() })
    }

    fn allow(
        &self,
        tool: &str,
        subject: Option<&str>,
        scope: Remember,
        project: Option<&str>,
        conversation: Option<&str>,
    ) -> Result<()> {
        let (project, conversation, until) = match scope {
            Remember::Once => return Ok(()),
            // Without a conversation there is nothing it could belong to.
            Remember::Conversation if conversation.is_none() => return Ok(()),
            Remember::Conversation => (project, conversation, Some(self.clock.now() + DAY)),
            Remember::Project if project.is_none() => return Ok(()),
            Remember::Project => (project, None, None),
            Remember::Everywhere => (None, None, None),
        };
        self.add_rule(
            &Rule { tool: tool.into(), subject: subject.map(Into::into), say: Say::Allow },
            project,
            conversation,
            until,
        )?;
        self.db.audit(
            self.clock.now(),
            "permission_added",
            &serde_json::json!({ "tool": tool, "subject": subject, "scope": scope, "project_id": project, "conversation_id": conversation }),
        )
    }

    pub fn add_rule(
        &self,
        rule: &Rule,
        project: Option<&str>,
        conversation: Option<&str>,
        until: Option<i64>,
    ) -> Result<String> {
        let id = new_id("rule");
        let say = serde_json::to_value(rule.say)?;
        self.db.write(|tx| {
            tx.execute(
                "DELETE FROM permissions WHERE tool = ?1 AND subject IS ?2 AND project_id IS ?3 AND session_id IS ?4",
                params![rule.tool, rule.subject, project, conversation],
            )?;
            tx.execute(
                "INSERT INTO permissions(id, project_id, tool, decision, subject, session_id, expires_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, project, rule.tool, say.as_str(), rule.subject, conversation, until, self.clock.now()],
            )?;
            Ok(())
        })?;
        self.hub.changed("permissions");
        Ok(id)
    }

    pub fn remove_rule(&self, id: &str) -> Result<()> {
        self.db.write(|tx| Ok(tx.execute("DELETE FROM permissions WHERE id = ?1", [id])?))?;
        self.hub.changed("permissions");
        Ok(())
    }

    /// The rules that hold in this place.
    pub fn rules(&self, project: Option<&str>, conversation: Option<&str>) -> Result<Vec<Rule>> {
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT tool, subject, decision FROM permissions WHERE (project_id IS NULL OR project_id = ?1) AND (session_id IS NULL OR session_id = ?2)
                   AND (expires_at IS NULL OR expires_at > ?3)",
            )?;
            let mut rows = s.query(params![project, conversation, self.clock.now()])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                let say: String = r.get(2)?;
                // A word nobody knows is read as a no.
                let say = serde_json::from_value(say.into()).unwrap_or(Say::Deny);
                out.push(Rule { tool: r.get(0)?, subject: r.get(1)?, say });
            }
            Ok(out)
        })
    }

    /// Every remembered decision, for the page where the user can take one back.
    pub fn all_rules(&self) -> Result<Vec<Value>> {
        self.db.read(|c| {
            let mut s = c.prepare(
                "SELECT p.id, p.tool, p.subject, p.decision, p.project_id, j.name, p.session_id, v.title, p.expires_at, p.created_at
                 FROM permissions p LEFT JOIN projects j ON j.id = p.project_id LEFT JOIN conversations v ON v.id = p.session_id
                 WHERE p.expires_at IS NULL OR p.expires_at > ?1 ORDER BY p.created_at DESC",
            )?;
            let rows = s.query_map([self.clock.now()], |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, String>(0)?, "tool": r.get::<_, String>(1)?, "subject": r.get::<_, Option<String>>(2)?,
                    "say": r.get::<_, String>(3)?, "project_id": r.get::<_, Option<String>>(4)?, "project": r.get::<_, Option<String>>(5)?,
                    "conversation_id": r.get::<_, Option<String>>(6)?, "conversation": r.get::<_, Option<String>>(7)?,
                    "expires_at": r.get::<_, Option<i64>>(8)?, "created_at": r.get::<_, i64>(9)?
                }))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    fn kept_at(&self, id: &str) -> Result<Approval> {
        let found = self.db.read(|c| {
            store::optional(c.prepare_cached("SELECT * FROM approvals WHERE id = ?1")?.query_row([id], read))
        })?;
        found.ok_or_else(|| Error::other("This question is no longer there."))
    }

    pub fn get(&self, id: &str) -> Result<Approval> {
        let mut found = self.kept_at(id)?;
        self.whole(&mut found);
        Ok(found)
    }

    /// Adds what is not written down, as long as it is open.
    fn whole(&self, a: &mut Approval) {
        if let Some(open) = self.waiting().get(&a.id) {
            a.question.clone_from(&open.question);
        }
    }

    pub fn pending(&self) -> Result<Vec<Approval>> {
        let mut all: Vec<Approval> = self.db.read(|c| {
            let mut s = c.prepare_cached("SELECT * FROM approvals WHERE state = 'pending' ORDER BY created_at")?;
            Ok(s.query_map([], read)?.collect::<std::result::Result<_, _>>()?)
        })?;
        all.iter_mut().for_each(|a| self.whole(a));
        Ok(all)
    }

    /// Questions from before the app was closed: nobody waits for the answer any more.
    pub fn recover(&self) -> Result<usize> {
        self.db.write(|tx| {
            Ok(tx.execute(
                "UPDATE approvals SET state = 'withdrawn', resolved_at = ?1 WHERE state = 'pending'",
                [self.clock.now()],
            )?)
        })
    }
}
