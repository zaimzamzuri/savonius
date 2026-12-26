//! macOS lets a program read what it has put into the keychain itself, and asks the user about everything else. Without a paid
//! signature by Apple every version of this app is another program to it. So all keys are in one entry, which carries the
//! number of the version. A new version takes over the entry of the old one: macOS asks for that once, and not for every key.

use super::{Error, Result, SecretStore};
use core_foundation::data::CFData;
use security_framework::base::Error as Said;
use security_framework::item::{
    ItemAddOptions, ItemAddValue, ItemClass, ItemSearchOptions, Limit, Location, Reference, SearchResult,
};
use security_framework::os::macos::keychain::SecKeychain;
use security_framework::os::macos::keychain_item::SecKeychainItem;
use security_framework::os::macos::passwords::find_generic_password;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

type Keys = BTreeMap<String, String>;
type Answer<T> = std::result::Result<T, Said>;

/// What macOS says when there is no such entry.
const NOT_FOUND: i32 = -25_300;
/// And when the user has said no, or could not be asked, because nobody is signed in at the screen of this Mac.
const REFUSED: [i32; 3] = [-25_293, -25_308, -128];

pub struct Keychain {
    /// What the entries of all versions have in common.
    service: String,
    version: String,
    /// None: where macOS keeps the user's passwords.
    place: Option<SecKeychain>,
    state: Mutex<State>,
}

enum State {
    /// Nobody has asked for a key yet.
    New,
    Open(Keys),
    /// macOS did not let us in, for this reason. It is not asked again before the next start, because each time it would ask
    /// the user. And nothing is written: macOS would allow that, and whatever is in there would be lost.
    Closed(String),
}

fn explain(e: Said) -> String {
    if REFUSED.contains(&e.code()) {
        return "macOS did not let the app read your keys. Start the app again at the screen of this Mac, and choose \"Allow\" \
                when macOS asks."
            .into();
    }
    format!("macOS says: {} ({}).", e.message().unwrap_or_default().trim_end_matches('.'), e.code())
}

/// "0.10.2" comes after "0.9.0".
fn number(version: &str) -> Vec<u64> {
    version.split(['.', '-']).map(|part| part.parse().unwrap_or(0)).collect()
}

impl Keychain {
    pub fn new(service: &str, version: &str) -> Self {
        Self { service: service.into(), version: version.into(), place: None, state: Mutex::new(State::New) }
    }

    fn search(&self) -> ItemSearchOptions {
        let mut all = ItemSearchOptions::new();
        all.class(ItemClass::generic_password()).service(&self.service);
        if let Some(place) = &self.place {
            all.keychains(std::slice::from_ref(place));
        }
        all
    }

    /// The other versions that have an entry, the newest first. Nobody is asked for this.
    fn others(&self) -> Answer<Vec<String>> {
        let found = match self.search().limit(Limit::All).load_attributes(true).search() {
            Err(e) if e.code() == NOT_FOUND => return Ok(vec![]),
            found => found?,
        };
        let version = |entry: SearchResult| entry.simplify_dict()?.remove("acct");
        let mut out: Vec<String> = found.into_iter().filter_map(version).filter(|v| *v != self.version).collect();
        out.sort_by_key(|v| std::cmp::Reverse(number(v)));
        Ok(out)
    }

    /// None: there is no such entry. If another version has made it, macOS asks the user first.
    fn read(&self, version: &str) -> std::result::Result<Option<Keys>, String> {
        let place = self.place.as_ref().map(std::slice::from_ref);
        match find_generic_password(place, &self.service, version) {
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(explain(e)),
            Ok((text, _)) => serde_json::from_slice(&text).map(Some).map_err(|_| {
                "the app's entry in the keychain is damaged. Delete it in the app \"Keychain Access\", start again and \
                 paste your keys once more."
                    .into()
            }),
        }
    }

    fn entry(&self, version: &str) -> Answer<Option<SecKeychainItem>> {
        match self.search().account(version).load_refs(true).search() {
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            found => Ok(found?.into_iter().find_map(|one| match one {
                SearchResult::Ref(Reference::KeychainItem(item)) => Some(item),
                _ => None,
            })),
        }
    }

    fn write(&self, keys: &Keys) -> Result<()> {
        let text = serde_json::to_vec(keys)?;
        let written = self.entry(&self.version).and_then(|there| match there {
            Some(entry) if keys.is_empty() => {
                entry.delete();
                Ok(())
            }
            None if keys.is_empty() => Ok(()),
            Some(mut entry) => entry.set_password(&text),
            None => {
                let data = CFData::from_buffer(&text);
                let value = ItemAddValue::Data { class: ItemClass::generic_password(), data };
                let mut entry = ItemAddOptions::new(value);
                // The user reads the label in macOS' question.
                entry
                    .set_label(&domain::brand::brand().name)
                    .set_service(&self.service)
                    .set_account_name(&self.version);
                if let Some(place) = &self.place {
                    entry.set_location(Location::FileKeychain(place.clone()));
                }
                entry.add()
            }
        });
        written.map_err(|e| Error::Secret(explain(e)))
    }

    /// Whether macOS will ask the user when the first key is read.
    pub fn will_ask(&self) -> bool {
        self.entry(&self.version).is_ok_and(|own| own.is_none()) && self.others().is_ok_and(|others| !others.is_empty())
    }

    fn load(&self) -> std::result::Result<Keys, String> {
        if let Some(own) = self.read(&self.version)? {
            return Ok(own);
        }
        let others = self.others().map_err(explain)?;
        let Some(last) = others.first() else { return Ok(Keys::new()) };
        let keys = self.read(last)?.unwrap_or_default();
        self.take(&keys).map_err(|e| e.to_string())?;
        Ok(keys)
    }

    /// These are the keys from now on. Only when they are in their new place do the entries of other versions go.
    pub fn take(&self, keys: &Keys) -> Result<()> {
        self.write(keys)?;
        for old in self.others().unwrap_or_default() {
            if let Ok(Some(entry)) = self.entry(&old) {
                entry.delete();
            }
        }
        Ok(())
    }

    fn open(&self) -> Result<MutexGuard<'_, State>> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*state, State::New) {
            *state = self.load().map_or_else(State::Closed, State::Open);
        }
        match &*state {
            State::Closed(why) => Err(Error::Secret(why.clone())),
            _ => Ok(state),
        }
    }

    pub fn all(&self) -> Result<Keys> {
        match &*self.open()? {
            State::Open(keys) => Ok(keys.clone()),
            _ => Ok(Keys::new()),
        }
    }

    fn change(&self, how: impl FnOnce(&mut Keys)) -> Result<()> {
        let mut state = self.open()?;
        // Another one of this app, with a data folder of its own, may have written there since then.
        let there = self.read(&self.version).map_err(Error::Secret)?.unwrap_or_default();
        let mut new = there.clone();
        how(&mut new);
        if new != there {
            self.write(&new)?;
        }
        *state = State::Open(new);
        Ok(())
    }

    /// Takes the entries of all versions away, whoever has made them.
    pub fn forget(&self) -> Result<usize> {
        let mut versions = self.others().map_err(|e| Error::Secret(explain(e)))?;
        versions.push(self.version.clone());
        let mut gone = 0;
        for version in versions {
            if let Some(entry) = self.entry(&version).map_err(|e| Error::Secret(explain(e)))? {
                entry.delete();
                gone += 1;
            }
        }
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = State::New;
        Ok(gone)
    }
}

impl SecretStore for Keychain {
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        self.change(|keys| drop(keys.insert(name.into(), secret.into())))
    }
    fn get(&self, name: &str) -> Result<Option<String>> {
        self.all().map(|mut keys| keys.remove(name))
    }
    fn delete(&self, name: &str) -> Result<()> {
        self.change(|keys| drop(keys.remove(name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::os::macos::keychain::CreateOptions;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn chain(place: &Path, version: &str) -> Keychain {
        Keychain { place: Some(SecKeychain::open(place).unwrap()), ..Keychain::new("savonius.trial", version) }
    }

    /// A new keychain goes into the list of keychains below the home folder. So this runs in a process of its own with a home
    /// folder of its own, and never comes near the keychain of whoever runs the tests.
    #[test]
    fn keys_live_in_a_keychain() {
        let home = std::env::temp_dir().join(domain::ids::new_id("home"));
        std::fs::create_dir_all(home.join("Library/Preferences")).unwrap();
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "secrets::mac::tests::in_a_home_of_its_own", "--nocapture"])
            .env("HOME", &home)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        std::fs::remove_dir_all(&home).unwrap();
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
    }

    #[test]
    #[ignore = "started by the test above, in a home folder of its own"]
    fn in_a_home_of_its_own() {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert!(home.starts_with(std::env::temp_dir()), "never in the user's own");
        // Whatever would need a question fails instead.
        let _quiet = SecKeychain::disable_user_interaction().unwrap();
        let place = home.join("trial.keychain-db");
        CreateOptions::new().password("trial").create(&place).unwrap();

        let old = chain(&place, "0.9.0");
        super::super::tests::exercise(&old);
        assert_eq!((old.entry("0.9.0").unwrap().is_none(), old.forget().unwrap()), (true, 0), "nothing stays behind");
        old.set("account:1", "one").unwrap();
        old.set("account:2", "zwei ✓").unwrap();
        old.delete("account:3").unwrap();
        assert!(!old.will_ask());
        // The same version after a new start. Two of them do not take each other's keys away.
        let beside = chain(&place, "0.9.0");
        assert_eq!(beside.get("account:2").unwrap().as_deref(), Some("zwei ✓"));
        old.set("account:4", "four").unwrap();
        beside.delete("account:2").unwrap();
        assert_eq!((beside.all().unwrap().len(), beside.get("account:4").unwrap().as_deref()), (2, Some("four")));
        beside.delete("account:4").unwrap();
        old.set("account:2", "zwei ✓").unwrap();

        // A new version takes over what the last one had, and leaves one entry.
        let older = chain(&place, "0.8.0");
        older.write(&Keys::from([("account:1".into(), "from long ago".into())])).unwrap();
        assert!(!old.will_ask() && old.others().unwrap() == ["0.8.0"], "it only reads its own");
        let new = chain(&place, "0.10.0");
        assert!(new.will_ask() && new.others().unwrap() == ["0.9.0", "0.8.0"]);
        assert_eq!(new.get("account:1").unwrap().as_deref(), Some("one"));
        assert!(!new.will_ask() && new.others().unwrap().is_empty());
        assert!(new.entry("0.9.0").unwrap().is_none() && new.entry("0.8.0").unwrap().is_none());
        new.delete("account:1").unwrap();
        assert_eq!(new.get("account:1").unwrap(), None);

        // An update hands the keys over, so nobody is asked.
        let next = chain(&place, "0.11.0");
        next.take(&new.all().unwrap()).unwrap();
        assert!(!next.will_ask() && new.entry("0.10.0").unwrap().is_none());
        assert_eq!(next.all().unwrap(), Keys::from([("account:2".into(), "zwei ✓".into())]));

        // Nobody may read them at the moment: nothing is written, or what is there would be lost.
        let lock = |args: &[&str]| assert!(Command::new("/usr/bin/security").args(args).status().unwrap().success());
        let file = place.to_str().unwrap();
        lock(&["lock-keychain", file]);
        let closed = chain(&place, "0.12.0");
        let why = closed.get("account:2").unwrap_err().to_string();
        assert!(why.starts_with("keychain: macOS did not let the app read"), "{why}");
        assert!(closed.set("account:9", "new").is_err() && closed.delete("account:2").is_err());
        lock(&["unlock-keychain", "-p", "trial", file]);
        assert!(closed.get("account:2").is_err(), "it does not ask again before the next start");
        assert_eq!(chain(&place, "0.12.0").all().unwrap().len(), 1, "everything is still there");

        // Damaged is not empty.
        let mut entry = next.entry("0.12.0").unwrap().unwrap();
        entry.set_password(b"no keys").unwrap();
        let damaged = chain(&place, "0.12.0");
        assert!(damaged.get("account:2").unwrap_err().to_string().contains("damaged"));
        assert!(damaged.set("account:2", "x").is_err());
        assert_eq!(damaged.forget().unwrap(), 1);
        assert_eq!(chain(&place, "0.12.0").all().unwrap(), Keys::new());
    }

    #[test]
    fn versions_are_numbers() {
        let mut all = ["0.9.0", "0.10.2", "0.10.0", "1.0.0"];
        all.sort_by_key(|v| number(v));
        assert_eq!(all, ["0.9.0", "0.10.0", "0.10.2", "1.0.0"]);
    }
}
