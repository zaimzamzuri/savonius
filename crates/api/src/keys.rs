//! Keys for the user's other programs. Only a hash is stored, and a key can do no more than the user ticked.

use crate::door::bearer;
use axum::http::HeaderMap;
use domain::clock::{MINUTE, SharedClock};
use domain::ids::{new_id, new_secret};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use store::{Db, Error, Result, Row, params};

/// What a program speaks. The first two both work with every key that asks models, and what is chosen decides which address
/// and which lines the window shows to copy. A key for MCP hands in jobs and does nothing else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    OpenAi,
    Anthropic,
    Mcp,
}

/// What a program with this key gets, and what it may do besides asking models.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scopes {
    pub format: Format,
    /// The one model that answers, or one of the app's own ways to choose, by the name it has in the list for programs.
    /// None: the program says which one it wants.
    pub model: Option<String>,
    /// It may work in this project, with the project's own permissions. Nobody is there to answer questions,
    /// so whatever would have to be asked is refused.
    pub project_id: Option<String>,
    /// The same for jobs over MCP, which say themselves in which of these they work.
    pub projects: Vec<String>,
    /// It may hand in questions that the user takes to a website by hand.
    pub by_hand: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Key {
    pub id: String,
    pub name: String,
    /// The last letters, so that the user can tell keys apart.
    pub hint: String,
    pub scopes: Scopes,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct KeyInput {
    pub name: String,
    pub scopes: Scopes,
}

pub struct Keys {
    db: Arc<Db>,
    clock: SharedClock,
    /// The moments of the last requests of each key.
    lately: Mutex<HashMap<String, VecDeque<i64>>>,
}

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Key> {
    Ok(Key {
        id: r.get("id")?,
        name: r.get("name")?,
        hint: r.get("hint")?,
        scopes: r.json("scopes_json")?,
        created_at: r.get("created_at")?,
        last_used_at: r.get("last_used_at")?,
    })
}

impl Keys {
    pub fn new(db: Arc<Db>, clock: SharedClock) -> Self {
        Self { db, clock, lately: Mutex::default() }
    }

    pub fn list(&self) -> Result<Vec<Key>> {
        self.db.read(|c| {
            let mut s = c.prepare("SELECT * FROM api_keys WHERE revoked_at IS NULL ORDER BY created_at")?;
            Ok(s.query_map([], read)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// The key itself comes back once and is never seen again.
    pub fn create(&self, input: &KeyInput) -> Result<Value> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(Error::other("Give the key a name, such as the program that will use it."));
        }
        let (id, secret, now) = (new_id("key"), new_secret("sav-"), self.clock.now());
        let hint = secret[secret.len() - 4..].to_string();
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO api_keys(id, name, key_hash, hint, scopes_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, name, tools::hash(secret.as_bytes()), hint, serde_json::to_string(&input.scopes)?, now],
            )?;
            Ok(())
        })?;
        self.db.audit(now, "api_key_made", &json!({ "key": id, "name": name, "scopes": input.scopes }))?;
        Ok(json!({ "id": id, "name": name, "hint": hint, "scopes": input.scopes, "secret": secret }))
    }

    /// Gives a key another name, another model or another project. The key itself stays the same.
    pub fn change(&self, id: &str, input: &KeyInput) -> Result<()> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(Error::other("Give the key a name, such as the program that will use it."));
        }
        let rows = self.db.write(|tx| {
            Ok(tx.execute(
                "UPDATE api_keys SET name = ?2, scopes_json = ?3 WHERE id = ?1 AND revoked_at IS NULL",
                params![id, name, serde_json::to_string(&input.scopes)?],
            )?)
        })?;
        if rows == 0 {
            return Err(Error::other("This key is not there any more."));
        }
        self.db.audit(self.clock.now(), "api_key_changed", &json!({ "key": id, "name": name, "scopes": input.scopes }))
    }

    /// The row stays for the list of what happened. What the program could have gone on from does not.
    pub fn revoke(&self, id: &str) -> Result<()> {
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute("UPDATE api_keys SET revoked_at = ?2 WHERE id = ?1", params![id, now])?;
            tx.execute("DELETE FROM answers WHERE key_id = ?1", [id])?;
            tx.execute("DELETE FROM repeats WHERE key_id = ?1", [id])?;
            Ok(())
        })?;
        self.db.audit(now, "api_key_revoked", &json!({ "key": id }))
    }

    pub fn find(&self, secret: &str) -> Result<Option<Key>> {
        let hash = tools::hash(secret.as_bytes());
        let now = self.clock.now();
        self.db.write(|tx| {
            let key = store::optional(tx.query_row(
                "SELECT * FROM api_keys WHERE key_hash = ?1 AND revoked_at IS NULL",
                [&hash],
                read,
            ))?;
            if key.is_some() {
                tx.execute("UPDATE api_keys SET last_used_at = ?2 WHERE key_hash = ?1", params![hash, now])?;
            }
            Ok(key)
        })
    }

    /// The key that came with a request, in one of the two ways programs send it.
    pub fn of(&self, headers: &HeaderMap) -> Result<Option<Key>> {
        let other = headers.get("x-api-key").and_then(|v| v.to_str().ok());
        for secret in [bearer(headers), other].into_iter().flatten() {
            if let Some(key) = self.find(secret.trim())? {
                return Ok(Some(key));
            }
        }
        Ok(None)
    }

    /// Err: the moment when the next request may come.
    pub fn enter(&self, id: &str, most: u32) -> std::result::Result<(), i64> {
        let now = self.clock.now();
        let mut lately = self.lately.lock().unwrap_or_else(|e| e.into_inner());
        let mine = lately.entry(id.to_string()).or_default();
        while mine.front().is_some_and(|t| now - t >= MINUTE) {
            mine.pop_front();
        }
        if mine.len() >= most as usize {
            return Err(mine.front().map_or(now, |t| t + MINUTE));
        }
        mine.push_back(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::ManualClock;

    #[test]
    fn a_key_is_shown_once_and_can_be_taken_back() {
        let db = Arc::new(Db::memory().unwrap());
        let clock = ManualClock::at(1_000_000);
        let keys = Keys::new(db.clone(), clock.clone());
        assert!(keys.create(&KeyInput::default()).is_err(), "a key without a name");
        let made = keys.create(&KeyInput { name: "Editor".into(), ..Default::default() }).unwrap();
        let secret = made["secret"].as_str().unwrap();
        let stored: String = db
            .read(|c| Ok(c.query_row("SELECT key_hash || hint || scopes_json FROM api_keys", [], |r| r.get(0))?))
            .unwrap();
        assert!(!stored.contains(secret));
        assert_eq!(keys.find(secret).unwrap().unwrap().name, "Editor");
        assert!(keys.find("sav-wrong").unwrap().is_none());
        assert_eq!(keys.list().unwrap()[0].last_used_at, Some(1_000_000));
        let id = made["id"].as_str().unwrap();
        let scopes =
            Scopes { format: Format::Anthropic, model: Some("orchestrator/coding".into()), ..Default::default() };
        keys.change(id, &KeyInput { name: "Terminal".into(), scopes: scopes.clone() }).unwrap();
        let now = keys.find(secret).unwrap().unwrap();
        assert_eq!((now.name.as_str(), now.scopes), ("Terminal", scopes), "the same key with another model");
        assert!(keys.change("key_other", &KeyInput { name: "x".into(), ..Default::default() }).is_err());
        keys.revoke(made["id"].as_str().unwrap()).unwrap();
        assert!(keys.find(secret).unwrap().is_none() && keys.list().unwrap().is_empty());
    }

    #[test]
    fn a_key_has_a_speed_limit_of_its_own() {
        let clock = ManualClock::at(1_000_000);
        let keys = Keys::new(Arc::new(Db::memory().unwrap()), clock.clone());
        assert!(keys.enter("a", 2).is_ok() && keys.enter("a", 2).is_ok());
        assert_eq!(keys.enter("a", 2), Err(1_000_000 + MINUTE));
        assert!(keys.enter("b", 2).is_ok());
        clock.advance(MINUTE);
        assert!(keys.enter("a", 2).is_ok());
    }
}
