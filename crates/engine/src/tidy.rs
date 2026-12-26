//! Forgetting. What the user deletes is gone everywhere: the words, the files, and what tools were asked to do with them.

use crate::chats::KEPT;
use crate::desk::Desk;
use crate::modes::remove_copy;
use domain::clock::DAY;
use std::collections::BTreeSet;
use store::{Connection, Result, Transaction, params};

/// Ids of the files that messages carry.
fn files_in(text: &str, out: &mut BTreeSet<String>) {
    for piece in text.split(KEPT).skip(1) {
        let id: String = piece.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if !id.is_empty() {
            out.insert(id);
        }
    }
}

fn files_of(c: &Connection, conversation: Option<&str>) -> Result<BTreeSet<String>> {
    // Two questions, because in one with "or" SQLite would read every message for each conversation.
    let of_one = if conversation.is_some() { "conversation_id = ?1 AND" } else { "" };
    let mut s =
        c.prepare_cached(&format!("SELECT content_json FROM messages WHERE {of_one} content_json LIKE '%artifact:%'"))?;
    let mut rows = s.query(store::rusqlite::params_from_iter(conversation))?;
    let mut out = BTreeSet::new();
    while let Some(r) = rows.next()? {
        files_in(&r.get::<_, String>(0)?, &mut out);
    }
    Ok(out)
}

/// The questions, arguments and results of tools hold the user's words too.
fn forget_actions(tx: &Transaction, runs: &[String]) -> Result<()> {
    for run in runs {
        tx.prepare_cached("DELETE FROM tool_executions WHERE run_id = ?1")?.execute([run])?;
        tx.prepare_cached("DELETE FROM approvals WHERE run_id = ?1")?.execute([run])?;
    }
    Ok(())
}

impl Desk {
    /// Deletes a conversation with its files, its runs and what they did. Counts for the Usage page stay, they hold no words.
    pub fn forget_conversation(&self, id: &str) -> Result<()> {
        self.forget_conversations(&[id.to_string()])
    }

    fn forget_conversations(&self, ids: &[String]) -> Result<()> {
        let mut files = BTreeSet::new();
        ids.iter().for_each(|id| self.admin.end(id, "the conversation was deleted"));
        // A few at a time, so that others get to the database in between.
        for some in ids.chunks(100) {
            let runs = self.db.write(|tx| {
                let mut runs: Vec<String> = Vec::new();
                for id in some {
                    files.append(&mut files_of(tx, Some(id))?);
                    let mut s = tx.prepare_cached("SELECT id FROM runs WHERE conversation_id = ?1")?;
                    for run in s.query_map([id], |r| r.get(0))? {
                        runs.push(run?);
                    }
                    tx.prepare_cached("DELETE FROM tool_executions WHERE conversation_id = ?1")?.execute([id])?;
                    tx.prepare_cached("DELETE FROM permissions WHERE session_id = ?1")?.execute([id])?;
                }
                forget_actions(tx, &runs)?;
                for id in some {
                    tx.prepare_cached("DELETE FROM conversations WHERE id = ?1")?.execute([id])?;
                }
                Ok(runs)
            })?;
            for run in &runs {
                remove_copy(&self.data, run);
            }
        }
        if !files.is_empty() {
            // A branch of the conversation may still show the same picture.
            let still = self.db.read(|c| files_of(c, None))?;
            for file in files.difference(&still) {
                self.shelf.remove(file)?;
            }
        }
        self.shelf.sweep()?;
        Ok(())
    }

    /// Deletes a project with its conversations and what is known about it. The folder itself is not touched.
    pub fn forget_project(&self, id: &str) -> Result<()> {
        let conversations: Vec<String> = self.db.read(|c| {
            let mut s = c.prepare("SELECT id FROM conversations WHERE project_id = ?1")?;
            Ok(s.query_map([id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })?;
        self.forget_conversations(&conversations)?;
        self.library.clear(id)?;
        self.projects.remove(id)?;
        self.shelf.sweep()?;
        Ok(())
    }

    /// Conversations nobody used for a long time. Never pinned ones, and none in which something is not finished yet.
    pub fn old_conversations(&self, days: u32) -> Result<Vec<String>> {
        if days == 0 {
            return Ok(vec![]);
        }
        let before = self.clock.now() - days as i64 * DAY;
        self.db.read(|c| {
            let mut s = c.prepare(
                "SELECT id FROM conversations c WHERE updated_at < ?1 AND pinned = 0 AND NOT EXISTS (SELECT 1 FROM runs
                   WHERE conversation_id = c.id AND status NOT IN ('COMPLETED', 'PARTIALLY_COMPLETED', 'FAILED', 'CANCELLED'))",
            )?;
            Ok(s.query_map([before], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn forget_old_conversations(&self, days: u32) -> Result<usize> {
        let old = self.old_conversations(days)?;
        if !old.is_empty() {
            self.forget_conversations(&old)?;
        }
        Ok(old.len())
    }

    /// Details of runs that ended long ago. The conversation and its answers stay.
    pub fn forget_old_runs(&self, days: u32) -> Result<usize> {
        if days == 0 {
            return Ok(0);
        }
        let before = self.clock.now() - days as i64 * DAY;
        let old: Vec<String> = self.db.read(|c| {
            let mut s = c.prepare("SELECT id FROM runs WHERE completed_at < ?1 AND status IN ('COMPLETED', 'PARTIALLY_COMPLETED', 'FAILED', 'CANCELLED') LIMIT 500")?;
            Ok(s.query_map([before], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })?;
        self.db.write(|tx| {
            forget_actions(tx, &old)?;
            for id in &old {
                tx.execute("DELETE FROM runs WHERE id = ?1", [id])?;
            }
            Ok(())
        })?;
        for id in &old {
            remove_copy(&self.data, id);
        }
        self.shelf.sweep()?;
        Ok(old.len())
    }

    /// Does any message carry this file?
    pub fn is_file_in_use(&self, id: &str) -> Result<bool> {
        self.db.read(|c| Ok(files_of(c, None)?.contains(id)))
    }

    /// Files that were chosen for a question which was never sent.
    pub fn forget_unsent_files(&self) -> Result<usize> {
        let before = self.clock.now() - 2 * DAY;
        let (mut loose, used): (BTreeSet<String>, BTreeSet<String>) = self.db.read(|c| {
            let mut s = c.prepare(
                "SELECT id FROM artifacts a WHERE run_id IS NULL AND project_id IS NULL AND created_at < ?1
                   AND NOT EXISTS (SELECT 1 FROM media WHERE a.id IN (artifact_id, first_id))",
            )?;
            let loose = s.query_map([before], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
            Ok((loose, files_of(c, None)?))
        })?;
        loose.retain(|id| !used.contains(id));
        for id in &loose {
            self.shelf.remove(id)?;
        }
        Ok(loose.len())
    }

    /// Deletes every conversation, run and note, and what is kept for other programs. Accounts, settings and projects stay.
    pub fn forget_all_conversations(&self) -> Result<usize> {
        let all: Vec<String> = self.db.read(|c| {
            let mut s = c.prepare("SELECT id FROM conversations")?;
            Ok(s.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
        })?;
        self.forget_conversations(&all)?;
        self.db.write(|tx| {
            for table in ["runs", "tool_executions", "approvals", "memories", "answers"] {
                tx.execute(&format!("DELETE FROM {table}"), params![])?;
            }
            Ok(())
        })?;
        self.shelf.sweep()?;
        self.forget_unsent_files()?;
        // Deleted words must not be left lying in the free pages of the file.
        self.db.read(|c| Ok(c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?))?;
        Ok(all.len())
    }
}

#[cfg(test)]
mod tests {
    use crate::chats::ConversationInput;
    use crate::runs::Ask;
    use crate::shelf::Owner;
    use crate::testkit::{Lab, ended};
    use domain::clock::{DAY, ManualClock};
    use mock::Reply;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_deleted_conversation_leaves_nothing_behind() {
        let lab = Lab::with(&[("groq", "gpt-oss-120b")]).await;
        let desk = lab.desk.clone();
        let file = desk.shelf.add(&Owner::default(), "secret.txt", "text/plain", b"the secret plan").unwrap();
        lab.mock("groq").will("gpt-oss-120b", [Reply::Text("Read it.".into())]);
        let runs = lab.runs();
        let run = runs
            .ask(&Ask { text: "What is in it?".into(), files: vec![file.id.clone()], ..Default::default() })
            .unwrap();
        ended(&runs, &run.id).await;
        let id = run.conversation_id.clone().unwrap();
        // A branch still needs the file.
        let last = desk.chats.messages(&id, None, 50).unwrap().last().unwrap().n;
        let branch = desk.chats.branch(&id, last).unwrap();
        desk.forget_conversation(&id).unwrap();
        assert!(desk.shelf.bytes(&file.id).is_ok(), "the branch still shows it");
        desk.forget_conversation(&branch.id).unwrap();
        assert!(desk.shelf.bytes(&file.id).is_err());
        assert!(runs.get(&run.id).is_err());
        assert!(desk.chats.search("secret", 5).unwrap().is_empty());
    }

    #[test]
    fn old_conversations_go_and_pinned_ones_stay() {
        let clock = ManualClock::at_time("2026-06-01T10:00:00Z");
        let lab = Lab::at(clock.clone());
        let add = |title: &str, pinned: bool| {
            let input = ConversationInput { title: Some(title.into()), ..Default::default() };
            let id = lab.desk.chats.create(&input).unwrap().id;
            lab.desk.chats.change(&id, &ConversationInput { pinned: Some(pinned), ..Default::default() }).unwrap();
            id
        };
        let (_, _, open) = (add("old", false), add("pinned", true), add("not finished", false));
        lab.db
            .write(|tx| Ok(tx.execute("INSERT INTO runs(id, conversation_id, mode, objective, status, created_at, updated_at) VALUES ('r', ?1, 'smart', '', 'PAUSED', 0, 0)", [&open])?))
            .unwrap();
        clock.advance(30 * DAY);
        add("new", false);
        let titles = || {
            let mut all: Vec<_> =
                lab.desk.chats.list(None, false, None, 9).unwrap().into_iter().map(|c| c.title).collect();
            all.sort();
            all
        };
        assert_eq!(lab.desk.forget_old_conversations(0).unwrap(), 0, "0 is never");
        assert_eq!(lab.desk.forget_old_conversations(31).unwrap(), 0);
        assert_eq!(
            (lab.desk.forget_old_conversations(29).unwrap(), titles()),
            (1, vec!["new".into(), "not finished".into(), "pinned".into()])
        );
    }

    #[tokio::test]
    async fn everything_can_be_deleted_at_once() {
        let lab = Lab::empty();
        for title in ["a", "b"] {
            lab.desk.chats.create(&ConversationInput { title: Some(title.into()), ..Default::default() }).unwrap();
        }
        // What a program can go on from is a conversation too, also when it stands in none of them.
        let rows = "INSERT INTO api_keys(id, name, key_hash, hint, created_at) VALUES ('k', 'Editor', 'h', 'sk', 0);
            INSERT INTO answers(id, key_id, status, asked_json, about_json, size, created_at, used_at) VALUES ('a', 'k', 'COMPLETED', '[]', '{}', 4, 0, 0);";
        lab.db.write(|tx| Ok(tx.execute_batch(rows)?)).unwrap();
        assert_eq!(lab.desk.forget_all_conversations().unwrap(), 2);
        assert!(lab.desk.chats.list(None, false, None, 10).unwrap().is_empty());
        let count = |table: &str| -> i64 {
            lab.db.read(|c| Ok(c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)).unwrap()
        };
        assert_eq!((count("answers"), count("api_keys")), (0, 1));
    }
}
