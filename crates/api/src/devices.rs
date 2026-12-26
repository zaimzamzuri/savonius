//! The user's other devices. Each of them signs in once, with a code that only this computer shows, and gets a key of its
//! own. Of that only a hash is kept. The browser there keeps the key where no page can read it, and shows it only to get
//! a pass, which every page asks for when it opens. A pass is worth nothing after the app has ended.

use domain::clock::{DAY, MINUTE, SharedClock};
use domain::ids::{new_id, new_secret};
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use store::{Db, Error, Result, optional, params};
use tokio_util::sync::CancellationToken;

/// How long a code holds, and how often it can be tried. It has 40 random bits.
const CODE: i64 = 10 * MINUTE;
const TRIES: u8 = 5;
/// A pass nobody used for so long is forgotten. The page then gets a new one by itself.
const PASS: i64 = 2 * DAY;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub seen_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct Code {
    pub text: String,
    pub until: i64,
    tries: u8,
}

impl Code {
    pub fn is_lost(&self) -> bool {
        self.tries >= TRIES
    }
}

/// A page that is open on one of the devices.
struct Pass {
    device: String,
    used_at: i64,
    /// Ends everything that goes on for this page.
    over: CancellationToken,
}

pub struct Devices {
    db: Arc<Db>,
    clock: SharedClock,
    code: Mutex<Option<Code>>,
    /// By the hash of what the page shows.
    passes: Mutex<HashMap<String, Pass>>,
}

fn read(r: &store::rusqlite::Row) -> store::rusqlite::Result<Device> {
    Ok(Device { id: r.get("id")?, name: r.get("name")?, created_at: r.get("created_at")?, seen_at: r.get("seen_at")? })
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Devices {
    pub fn new(db: Arc<Db>, clock: SharedClock) -> Self {
        Self { db, clock, code: Mutex::default(), passes: Mutex::default() }
    }

    pub fn list(&self) -> Result<Vec<Device>> {
        self.db.read(|c| {
            let mut s = c.prepare("SELECT * FROM devices ORDER BY created_at")?;
            Ok(s.query_map([], read)?.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Makes a code for one more device. The one before is worth nothing then.
    pub fn invite(&self) {
        let text = new_secret("")[..8].to_string();
        *lock(&self.code) = Some(Code { text, until: self.clock.now() + CODE, tries: 0 });
    }

    /// The code that is open now.
    pub fn code(&self) -> Option<Code> {
        lock(&self.code).clone().filter(|c| c.until > self.clock.now())
    }

    pub fn forget_code(&self) {
        *lock(&self.code) = None;
    }

    /// Lets a device in. Its key comes back once and is never seen again.
    pub fn enter(&self, typed: &str, name: &str) -> Result<(Device, String)> {
        let typed: String = typed.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        let now = self.clock.now();
        {
            let mut open = lock(&self.code);
            let Some(code) = open.as_mut().filter(|c| c.until > now) else {
                return Err(Error::other(
                    "There is no open code. Make one in the app on your computer, under On the go.",
                ));
            };
            if code.is_lost() {
                return Err(Error::other("This code was tried too often. Make a new one in the app on your computer."));
            }
            if typed != code.text {
                code.tries += 1;
                return Err(Error::other("This is not the code. Look at it once more in the app on your computer."));
            }
            *open = None;
        }
        let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
        let name = if name.is_empty() { "A device".to_string() } else { name };
        let device = Device { id: new_id("dev"), name, created_at: now, seen_at: Some(now) };
        let key = new_secret("");
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO devices(id, name, key_hash, created_at, seen_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                params![device.id, device.name, tools::hash(key.as_bytes()), now],
            )?;
            Ok(())
        })?;
        self.db.audit(now, "device_added", &json!({ "device": device.id, "name": device.name }))?;
        Ok((device, key))
    }

    pub fn find(&self, key: &str) -> Result<Option<Device>> {
        let sql = "SELECT * FROM devices WHERE key_hash = ?1";
        self.db.read(|c| optional(c.prepare_cached(sql)?.query_row([tools::hash(key.as_bytes())], read)))
    }

    /// Whether the user has not taken this device out again.
    pub fn is_let_in(&self, id: &str) -> bool {
        let sql = "SELECT count(*) FROM devices WHERE id = ?1";
        self.db.read(|c| Ok(c.prepare_cached(sql)?.query_row([id], |r| r.get::<_, i64>(0))?)).is_ok_and(|n| n > 0)
    }

    /// A page of this device opens. What comes back is its pass.
    pub fn admit(&self, device: &Device) -> Result<String> {
        let (pass, now) = (new_secret(""), self.clock.now());
        self.seen(&device.id, now)?;
        let mut all = lock(&self.passes);
        all.retain(|_, p| now - p.used_at < PASS);
        let page = Pass { device: device.id.clone(), used_at: now, over: CancellationToken::new() };
        all.insert(tools::hash(pass.as_bytes()), page);
        Ok(pass)
    }

    /// Whose pass this is, and what ends when that device is no longer let in.
    pub fn of(&self, pass: &str) -> Option<(String, CancellationToken)> {
        let now = self.clock.now();
        let (device, over, before) = {
            let mut all = lock(&self.passes);
            let page = all.get_mut(&tools::hash(pass.as_bytes()))?;
            (page.device.clone(), page.over.clone(), std::mem::replace(&mut page.used_at, now))
        };
        // Once a minute is enough to say when it was here.
        if now / MINUTE != before / MINUTE
            && let Err(e) = self.seen(&device, now)
        {
            tracing::warn!("when a device was here could not be written down: {e}");
        }
        Some((device, over))
    }

    fn seen(&self, id: &str, now: i64) -> Result<()> {
        self.db
            .write(|tx| Ok(tx.execute("UPDATE devices SET seen_at = ?2 WHERE id = ?1", params![id, now])?))
            .map(|_| ())
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let gone = self.db.write(|tx| Ok(tx.execute("DELETE FROM devices WHERE id = ?1", [id])?))?;
        self.shut(|p| p.device == id);
        if gone == 0 {
            return Err(Error::other("This device is not there any more."));
        }
        self.db.audit(self.clock.now(), "device_removed", &json!({ "device": id }))
    }

    /// The door is closed. What is open on the devices ends, and nobody can come in with a code from before.
    pub fn shut_all(&self) {
        self.forget_code();
        self.shut(|_| true);
    }

    fn shut(&self, which: impl Fn(&Pass) -> bool) {
        lock(&self.passes).extract_if(|_, p| which(p)).for_each(|(_, p)| p.over.cancel());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::ManualClock;

    #[test]
    fn a_device_needs_a_code_once_and_a_code_lets_one_in() {
        let db = Arc::new(Db::memory().unwrap());
        let devices = Devices::new(db.clone(), ManualClock::at(1_000_000));
        let why = |r: Result<(Device, String)>| r.unwrap_err().to_string();
        assert!(why(devices.enter("", "Phone")).contains("no open code"));
        devices.invite();
        let code = devices.code().unwrap().text;
        assert!(why(devices.enter("aaaaaaaa", "Phone")).contains("not the code"));
        // As it is shown and as people type it.
        let typed = format!(" {}-{} ", code[..4].to_uppercase(), &code[4..]);
        let (phone, key) = devices.enter(&typed, " My \n phone ").unwrap();
        assert_eq!((phone.name.as_str(), devices.code().is_none()), ("My phone", true));
        assert!(why(devices.enter(&code, "Another")).contains("no open code"), "it lets in only one");
        let kept: String = db.read(|c| Ok(c.query_row("SELECT key_hash FROM devices", [], |r| r.get(0))?)).unwrap();
        assert!(kept != key && !kept.contains(&key));
        assert_eq!(devices.find(&key).unwrap().unwrap().id, phone.id);
        assert!(devices.find(&code).unwrap().is_none() && devices.find("").unwrap().is_none());
    }

    #[test]
    fn a_code_cannot_be_guessed_and_does_not_hold_for_ever() {
        let clock = ManualClock::at(1_000_000);
        let devices = Devices::new(Arc::new(Db::memory().unwrap()), clock.clone());
        devices.invite();
        let code = devices.code().unwrap().text;
        for _ in 0..5 {
            assert!(devices.enter("aaaaaaaa", "x").is_err());
        }
        assert!(devices.enter(&code, "x").unwrap_err().to_string().contains("too often"), "also the right one");
        assert!(devices.code().unwrap().is_lost());
        devices.invite();
        let code = devices.code().unwrap().text;
        clock.advance(CODE);
        assert!(devices.enter(&code, "x").is_err() && devices.code().is_none());
        assert!(devices.list().unwrap().is_empty());
    }

    #[test]
    fn a_removed_device_is_out_at_once_and_the_others_stay() {
        let clock = ManualClock::at(MINUTE);
        let devices = Devices::new(Arc::new(Db::memory().unwrap()), clock.clone());
        let enter = |name: &str| {
            devices.invite();
            devices.enter(&devices.code().unwrap().text, name).unwrap()
        };
        let ((phone, key), (tablet, _)) = (enter("Phone"), enter("Tablet"));
        let (pass, other) = (devices.admit(&phone).unwrap(), devices.admit(&tablet).unwrap());
        assert!(devices.of(&key).is_none(), "the key itself opens nothing but the door for a pass");
        clock.advance(5 * MINUTE);
        let ((who, over), (_, stays)) = (devices.of(&pass).unwrap(), devices.of(&other).unwrap());
        assert_eq!((who, devices.list().unwrap()[0].seen_at), (phone.id.clone(), Some(6 * MINUTE)));

        devices.remove(&phone.id).unwrap();
        assert!(over.is_cancelled() && !stays.is_cancelled());
        assert!(devices.of(&pass).is_none() && devices.find(&key).unwrap().is_none());
        assert!(devices.remove(&phone.id).is_err());
        devices.shut_all();
        assert!(stays.is_cancelled() && devices.of(&other).is_none());
        assert_eq!(devices.list().unwrap().len(), 1, "it can come in again when the door is open again");
    }
}
