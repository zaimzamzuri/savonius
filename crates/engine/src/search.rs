//! Web search with what the user set up: an account at Tavily, a SearXNG server of their own, or both. Tavily's free
//! credits are treated like every other allowance: held before, settled after, and nothing goes out that its own numbers
//! do not show to be free.

use crate::hub::Hub;
use crate::settings::Shared;
use domain::clock::{DAY, HOUR, MINUTE, SharedClock};
use domain::ids::new_id;
use domain::redact::Redactor;
use domain::route::Sensitivity;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use store::{Connection, Db, Result, SecretStore, optional, params};
use tools::Failure;
use tools::tavily::{Account, COST, Tavily, Trouble};
use tools::web::{Finding, Found, Searcher, Web};

/// The key's entry in the credential manager.
const SLOT: &str = "search:tavily";
/// The entry in the settings with what the service said last.
const KNOWN: &str = "search_tavily";
/// Its numbers count for this long. After that it is asked again before the next search.
const FRESH: i64 = HOUR;
/// It answers ten such questions in ten minutes, so it is never asked more often than this.
const PAUSE: i64 = 2 * MINUTE;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    plan: String,
    used: f64,
    limit: Option<f64>,
    key_left: Option<f64>,
    charges: bool,
    checked_at: i64,
    /// The last letters of the key, so that the user knows which one it is.
    hint: String,
    problem: Option<String>,
}

impl Known {
    fn of(a: Account, now: i64, hint: String) -> Self {
        Self {
            plan: a.plan,
            used: a.used,
            limit: a.limit,
            key_left: a.key_left,
            charges: a.charges,
            checked_at: now,
            hint,
            problem: None,
        }
    }
    /// Credits that are proven to be left, after what was taken since its last word.
    fn left(&self, since: f64) -> f64 {
        let plan = self.limit.map_or(0.0, |limit| limit - self.used);
        (plan.min(self.key_left.unwrap_or(f64::INFINITY)) - since).max(0.0)
    }
    fn gone(&self) -> String {
        match self.limit {
            Some(most) => {
                format!("The free searches at Tavily are used up ({most} a month). They come back by themselves.")
            }
            None => "Tavily does not say how many searches your plan has, so none was made.".into(),
        }
    }
}

pub struct Searches {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    secrets: Arc<dyn SecretStore>,
    redactor: Arc<Redactor>,
    hub: Arc<Hub>,
    pub web: Arc<Web>,
    tavily: Tavily,
    /// There is a key. Asked with every list of tools, so it is not read from the credential manager each time.
    has_key: AtomicBool,
    /// Two searches at the same moment ask for the numbers once.
    asking: tokio::sync::Mutex<()>,
}

/// A credit that is taken until the search is over. Whatever ends without a word counts as used.
struct Held<'a> {
    all: &'a Searches,
    id: String,
    took: Option<f64>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let took = self.took.unwrap_or(COST);
        let state = if took > 0.0 { "settled" } else { "released" };
        let done = self.all.db.write(|tx| {
            Ok(tx.execute(
                "UPDATE search_credits SET state = ?2, settled = ?3, settled_at = ?4 WHERE id = ?1",
                params![self.id, state, took, self.all.clock.now()],
            )?)
        });
        if let Err(e) = done {
            tracing::error!("bookkeeping of searches: {e}");
        }
        self.all.hub.changed("search");
    }
}

fn known(c: &Connection) -> Result<Option<Known>> {
    let text: Option<String> =
        optional(c.query_row("SELECT value_json FROM settings WHERE key = ?1", [KNOWN], |r| r.get(0)))?;
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
}

/// What searches took since the service told its numbers. One that was under way at that moment counts too.
fn taken(c: &Connection, since: i64) -> Result<f64> {
    Ok(c.query_row(
        "SELECT coalesce(sum(coalesce(settled, reserved)), 0.0) FROM search_credits
         WHERE state = 'held' OR (state = 'settled' AND (created_at >= ?1 OR settled_at >= ?1))",
        [since],
        |r| r.get(0),
    )?)
}

fn failed(e: store::Error) -> Failure {
    Failure::failed(e.to_string())
}

/// The last letters of a key.
fn hint(key: &str) -> String {
    key.chars().skip(key.chars().count().saturating_sub(4)).collect()
}

impl Searches {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        settings: Shared,
        secrets: Arc<dyn SecretStore>,
        redactor: Arc<Redactor>,
        hub: Arc<Hub>,
        web: Arc<Web>,
        tavily: Tavily,
    ) -> Result<Self> {
        // Searches of a start that did not end well may have been answered.
        db.write(|tx| {
            Ok(tx.execute(
                "UPDATE search_credits SET state = 'settled', settled = reserved, settled_at = ?1 WHERE state = 'held'",
                [clock.now()],
            )?)
        })?;
        // A credential manager that does not answer must not keep the app from starting.
        let key = secrets.get(SLOT).unwrap_or_else(|e| {
            tracing::warn!("the key for web search could not be read: {e}");
            None
        });
        key.iter().for_each(|k| redactor.learn(k));
        let has_key = AtomicBool::new(key.is_some());
        Ok(Self { db, clock, settings, secrets, redactor, hub, web, tavily, has_key, asking: Default::default() })
    }

    fn own(&self) -> Option<String> {
        Some(self.settings.get().tools.search_url.trim().to_string()).filter(|u| !u.is_empty())
    }

    /// Whether there is anything to search with.
    pub fn ready(&self) -> bool {
        self.has_key.load(Ordering::Relaxed) || self.own().is_some()
    }

    /// What may be asked for text of this kind. The words of a search can give away what a project is about, and Tavily
    /// keeps them and may use them to get better, says its privacy policy (read on 2026-12-25). So a project whose text is
    /// not for that only gets the user's own server. None: there is nothing to search with.
    pub fn reach(self: &Arc<Self>, sensitivity: Sensitivity) -> Option<Reach> {
        let tavily = sensitivity == Sensitivity::Normal && self.has_key.load(Ordering::Relaxed);
        (tavily || self.own().is_some()).then(|| Reach { all: self.clone(), tavily })
    }

    /// For the window.
    pub fn state(&self) -> Result<Value> {
        let tavily = if self.has_key.load(Ordering::Relaxed) {
            self.db.read(|c| {
                let known = known(c)?.unwrap_or_default();
                let since = taken(c, known.checked_at)?;
                Ok(json!({
                    "plan": known.plan, "used": known.used + since, "limit": known.limit, "left": known.left(since),
                    "charges": known.charges, "checked_at": known.checked_at, "hint": known.hint, "problem": known.problem,
                }))
            })?
        } else {
            Value::Null
        };
        Ok(json!({ "tavily": tavily, "own": self.own() }))
    }

    /// Takes a key over after the service has accepted it. Any other key stays where it is.
    pub async fn connect(&self, key: &str) -> std::result::Result<(), String> {
        let key = key.trim();
        if key.is_empty() {
            return Err("Paste the key from app.tavily.com.".into());
        }
        self.redactor.learn(key);
        let account = self.tavily.account(key).await.map_err(|t| self.say(&t))?;
        let known = Known::of(account, self.clock.now(), hint(key));
        let save = || -> Result<()> {
            self.secrets.set(SLOT, key)?;
            self.db.set_setting(KNOWN, &known)?;
            self.db.audit(self.clock.now(), "search_key_added", &json!({ "service": "tavily" }))
        };
        save().map_err(|e| e.to_string())?;
        self.has_key.store(true, Ordering::Relaxed);
        self.hub.changed("search");
        Ok(())
    }

    pub fn disconnect(&self) -> Result<()> {
        self.secrets.delete(SLOT)?;
        self.has_key.store(false, Ordering::Relaxed);
        self.db.write(|tx| Ok(tx.execute("DELETE FROM settings WHERE key = ?1", [KNOWN])?))?;
        self.db.audit(self.clock.now(), "search_key_removed", &json!({ "service": "tavily" }))?;
        self.hub.changed("search");
        Ok(())
    }

    /// What went wrong at the service, for people and for models.
    fn say(&self, trouble: &Trouble) -> String {
        self.redactor.clean(&match trouble {
            Trouble::Key => {
                "Tavily does not know this key. Copy it again from app.tavily.com and enter it under Settings > Tools."
                    .into()
            }
            Trouble::UsedUp => "The free searches at Tavily are used up. They come back by themselves.".into(),
            Trouble::TooFast(seconds) => format!("Tavily wants a pause of {seconds} seconds before the next search."),
            Trouble::Refused(why) | Trouble::Unclear(why) => format!("The search at Tavily failed: {why}."),
        })
    }

    /// Asks for the numbers again, if they are too old to build on. `now`: even if they are not.
    pub async fn check(&self, now: bool) -> std::result::Result<(), String> {
        let _one = self.asking.lock().await;
        let (known, since) = self
            .db
            .read(|c| {
                let known = known(c)?.unwrap_or_default();
                Ok((known.clone(), taken(c, known.checked_at)?))
            })
            .map_err(|e| e.to_string())?;
        let age = self.clock.now() - known.checked_at;
        if !now && (age < PAUSE || (age < FRESH && known.left(since) >= COST)) {
            return Ok(());
        }
        let key = self.secrets.get(SLOT).map_err(|e| e.to_string())?.ok_or("There is no key for Tavily.")?;
        let asked_at = self.clock.now();
        let result = self.tavily.account(&key).await;
        let next = match &result {
            Ok(account) => Known::of(account.clone(), asked_at, hint(&key)),
            Err(t) => Known { problem: Some(self.say(t)), ..known },
        };
        self.db.set_setting(KNOWN, &next).map_err(|e| e.to_string())?;
        self.hub.changed("search");
        result.map(|_| ()).map_err(|t| self.say(&t))
    }

    /// Takes one credit, if one is proven to be left.
    fn hold(&self) -> tools::Result<Held<'_>> {
        let (id, now) = (new_id("search"), self.clock.now());
        let refused = self.db.write(|tx| {
            let known = known(tx)?.unwrap_or_default();
            if now - known.checked_at >= FRESH {
                return Ok(Some("Tavily did not say how many free searches are left, so none was made.".to_string()));
            }
            if known.left(taken(tx, known.checked_at)?) < COST {
                return Ok(Some(known.gone()));
            }
            tx.execute(
                "INSERT INTO search_credits(id, service, reserved, state, created_at) VALUES (?1, 'tavily', ?2, 'held', ?3)",
                params![id, COST, now],
            )?;
            Ok(None)
        });
        match refused.map_err(failed)? {
            Some(why) => Err(Failure::failed(why)),
            None => Ok(Held { all: self, id, took: None }),
        }
    }

    async fn with_tavily(&self, query: &str, most: usize) -> tools::Result<Found> {
        self.check(false).await.map_err(Failure::failed)?;
        let key = self.secrets.get(SLOT).map_err(failed)?.ok_or_else(|| Failure::failed("There is no key."))?;
        let mut held = self.hold()?;
        match self.tavily.search(&key, query, most).await {
            Ok((text, took)) => {
                held.took = Some(took);
                Ok(Found { text, with: "Tavily".into() })
            }
            Err(trouble) => {
                if !matches!(trouble, Trouble::Unclear(_)) {
                    held.took = Some(0.0);
                }
                let now = self.clock.now();
                let noted = self.db.read(known).map_err(failed)?.unwrap_or_default();
                let noted = match &trouble {
                    // It knows better than we do.
                    Trouble::UsedUp => {
                        Some(Known { used: noted.limit.unwrap_or(noted.used), checked_at: now, ..noted })
                    }
                    Trouble::Key => Some(Known { problem: Some(self.say(&trouble)), ..noted }),
                    _ => None,
                };
                if let Some(noted) = noted {
                    self.db.set_setting(KNOWN, &noted).map_err(failed)?;
                }
                Err(Failure::failed(self.say(&trouble)))
            }
        }
    }

    async fn with_own(&self, address: &str, query: &str, most: usize) -> tools::Result<Found> {
        let text = self.web.searx(address, query, most).await?;
        Ok(Found { text, with: host(address) })
    }

    /// Old rows that no month can still look at.
    pub fn prune(&self) -> Result<usize> {
        let before = self.clock.now() - 40 * DAY;
        self.db.write(|tx| Ok(tx.execute("DELETE FROM search_credits WHERE created_at < ?1", [before])?))
    }
}

fn host(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.split(['/', '?']).next().unwrap_or_default().to_string()
}

/// The search services that a conversation may use.
pub struct Reach {
    all: Arc<Searches>,
    tavily: bool,
}

impl Reach {
    fn own_first(&self) -> bool {
        self.all.settings.get().tools.search_first == "own"
    }
}

impl Searcher for Reach {
    fn place(&self) -> String {
        let tavily = self.tavily.then(|| "Tavily".to_string());
        let own = self.all.own().map(|u| host(&u));
        let (first, second) = if self.own_first() { (own, tavily) } else { (tavily, own) };
        first.or(second).unwrap_or_default()
    }

    /// The one that comes first is asked. If it cannot answer, the other one is.
    fn search<'a>(&'a self, query: &'a str, most: usize) -> Finding<'a> {
        Box::pin(async move {
            let own = self.all.own();
            let own_first = self.own_first();
            let mut said: Option<Failure> = None;
            for with_own in [own_first, !own_first] {
                let result = match &own {
                    Some(address) if with_own => self.all.with_own(address, query, most).await,
                    None if with_own => continue,
                    _ if !self.tavily => continue,
                    _ => self.all.with_tavily(query, most).await,
                };
                let failure = match result {
                    Ok(found) => return Ok(found),
                    Err(e) => e,
                };
                said = Some(match said.take() {
                    Some(mut first) => {
                        first.message = format!("{} {}", first.message, failure.message);
                        first
                    }
                    None => failure,
                });
            }
            Err(said.unwrap_or_else(|| Failure::refused("No search service is set up (Settings > Tools).")))
        })
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
