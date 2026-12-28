//! New versions of the app: finds out about them, says what changed, brings one here when the user wants it, and gives it
//! to the installer as soon as nothing is at work. A version counts only if its note is signed with the key this app knows.

use crate::app::{App, held};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use domain::brand::{VERSION, brand};
use domain::clock::{DAY, HOUR, MINUTE};
use local::fetch::{Fetch, Piece, Word, sum_of};
use minisign_verify::{PublicKey, Signature};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::Db;
use tokio_util::sync::CancellationToken;
use tools::FailureKind;

const NOTE: &str = "update.json";
const LONGEST_NOTE: usize = 1 << 20;
const DAMAGED: &str = "The new version arrived damaged, so nothing of it was used. Try it again.";

/// Where new versions are announced, whose signature counts, and for which app. Without an address or a key nothing is
/// ever asked.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub address: String,
    pub key: String,
    pub app: String,
}

impl Source {
    /// The one from config/brand.json. Another address can be named in the environment, for trying an installer before it is
    /// published. The key cannot.
    pub fn usual() -> Self {
        let b = brand();
        let other = std::env::var(format!("{}_UPDATES", b.slug.to_uppercase().replace('-', "_"))).ok();
        let address = other.unwrap_or_else(|| b.updates.clone());
        Self { address, key: b.update_key.clone(), app: b.identifier.clone() }
    }
    fn is_there(&self) -> bool {
        !self.address.is_empty() && !self.key.is_empty()
    }
}

/// What the makers of the app say about its newest version. It lies beside the installer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    app: String,
    version: String,
    /// The newest first, with some of those before it, for whoever has not looked for a while.
    changes: Vec<Change>,
    files: Vec<Setup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Change {
    version: String,
    date: String,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Setup {
    /// Such as "windows-x86_64".
    system: String,
    /// Seen from the note.
    path: String,
    size: u64,
    sha256: String,
}

/// Tauri's signer wraps keys and signatures in base64 once more.
fn unwrapped(text: &str) -> String {
    let inner = BASE64.decode(text.trim()).ok().and_then(|b| String::from_utf8(b).ok());
    inner.filter(|t| t.starts_with("untrusted comment")).unwrap_or_else(|| text.to_string())
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let out = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(out)
}

/// False too when one of them is no version.
fn is_newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

impl Note {
    fn read(text: &[u8], signature: &str, source: &Source) -> Result<Self, String> {
        let foreign = "What was found about new versions is not signed by the makers of this app, so it was not used.";
        let key = unwrapped(&source.key);
        let key = PublicKey::decode(&key).or_else(|_| PublicKey::from_base64(key.trim()));
        let key = key.map_err(|_| "This copy of the app has no key to check new versions with.")?;
        let signature = Signature::decode(&unwrapped(signature)).map_err(|_| foreign)?;
        key.verify(text, &signature, false).map_err(|_| foreign)?;
        let note: Self = serde_json::from_slice(text)
            .map_err(|e| format!("The note about the newest version cannot be read: {e}"))?;
        if note.app != source.app || numbers(&note.version).is_none() {
            return Err(foreign.into());
        }
        Ok(note)
    }

    fn setup(&self) -> Option<&Setup> {
        let here = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        self.files.iter().find(|f| f.system == here)
    }

    fn changes(&self, after: &str, up_to: &str) -> Vec<&Change> {
        self.changes.iter().filter(|c| is_newer(&c.version, after) && !is_newer(&c.version, up_to)).collect()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    #[default]
    None,
    Looking,
    Loading,
    /// It is here, but something is still at work.
    Waiting,
    /// The app is about to end.
    Installing,
}

/// What outlives the end of the app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    looked_at: i64,
    /// The version that was here at the last start.
    version: String,
    /// The version before it, until the user has seen what changed.
    from: String,
    /// The installer of this version was started.
    trying: String,
    /// The user does not want to be reminded of this version.
    hidden: String,
}

#[derive(Default)]
struct Now {
    note: Option<Note>,
    kept: Kept,
    step: Step,
    done: u64,
    /// Why nothing of it comes at the moment.
    waits: Option<String>,
    /// Why the new version is not there although the user wanted it.
    problem: Option<String>,
    /// The last look, whether it found anything out or not. If not, that is why.
    tried_at: i64,
    in_vain: Option<String>,
    cancel: CancellationToken,
}

pub struct Updates {
    source: Source,
    fetch: Fetch,
    folder: PathBuf,
    db: Arc<Db>,
    now: Mutex<Now>,
}

impl Updates {
    pub fn new(source: Source, data: &Path, db: Arc<Db>, user_agent: &str) -> Result<Self, String> {
        let folder = data.join("updates");
        let mut now = Now { kept: db.setting("update").ok().flatten().unwrap_or_default(), ..Default::default() };
        let before = std::mem::replace(&mut now.kept.version, VERSION.into());
        if is_newer(VERSION, &before) {
            now.kept.from = before;
        }
        let tried = std::mem::take(&mut now.kept.trying);
        if is_newer(&tried, VERSION) {
            now.problem = Some(format!(
                "Version {tried} could not be installed. Everything is as it was before. Try it again, or run the line from the website."
            ));
        }
        let read = |name: &str| std::fs::read(folder.join(name)).ok();
        if let (Some(text), Some(signature)) = (read(NOTE), read(&format!("{NOTE}.sig"))) {
            now.note = Note::read(&text, &String::from_utf8_lossy(&signature), &source).ok();
        }
        let me = Self { source, fetch: Fetch::new(user_agent)?, folder, db, now: Mutex::new(now) };
        me.keep();
        me.sweep();
        Ok(me)
    }

    fn keep(&self) {
        let kept = held(&self.now).kept.clone();
        if let Err(e) = self.db.set_setting("update", &kept) {
            tracing::warn!("what is known about new versions could not be kept: {e}");
        }
    }

    /// Installers that have done their work. The one of a version that is still to come may stay.
    fn sweep(&self) {
        let coming = held(&self.now).note.as_ref().filter(|n| is_newer(&n.version, VERSION)).map(|n| self.place(n));
        for file in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let stays =
                coming.as_deref().and_then(Path::file_name).is_some_and(|c| name.starts_with(&*c.to_string_lossy()));
            if name.starts_with("setup-") && !stays {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }

    /// Where the installer of this version goes.
    fn place(&self, note: &Note) -> PathBuf {
        self.folder.join(format!("setup-{}{}", note.version, std::env::consts::EXE_SUFFIX))
    }

    /// Everything the window shows. `cannot`: why this program cannot install a version itself.
    pub fn view(&self, cannot: Option<&str>, waits_for: &[&str]) -> Value {
        let now = held(&self.now);
        let news = now.note.as_ref().filter(|n| is_newer(&n.version, VERSION));
        let since = Some(&now.kept.from).filter(|from| !from.is_empty());
        json!({
            "version": VERSION, "possible": self.source.is_there(), "cannot": cannot,
            "looked_at": now.kept.looked_at, "in_vain": now.in_vain,
            "step": now.step, "done": now.done, "waits": now.waits, "problem": now.problem,
            "waits_for": if now.step == Step::Waiting { waits_for } else { &[] },
            "news": news.map(|n| json!({
                "version": n.version, "size": n.setup().map(|s| s.size), "changes": n.changes(VERSION, &n.version),
                "hidden": now.kept.hidden == n.version,
            })),
            // The app was brought up to date since the user last looked.
            "updated": since.map(|from| json!({
                "from": from, "changes": now.note.as_ref().map(|n| n.changes(from, VERSION)).unwrap_or_default(),
            })),
        })
    }

    /// The user has seen what there is to say and does not want to be told again.
    pub fn seen(&self) {
        {
            let mut now = held(&self.now);
            now.kept.from.clear();
            now.problem = None;
            if let Some(version) = now.note.as_ref().map(|n| n.version.clone()) {
                now.kept.hidden = version;
            }
        }
        self.keep();
    }

    fn step(&self, app: &App, step: Step) {
        held(&self.now).step = step;
        app.desk.hub.changed("update");
    }

    // Looking ------------------------------------------------------------------------------------

    async fn read(&self, address: &str, cancel: &CancellationToken) -> Result<Vec<u8>, String> {
        self.fetch.bytes(address, LONGEST_NOTE, cancel).await.map_err(|e| match e.kind {
            FailureKind::NotFound => "There is nothing about new versions on the web at the moment.".to_string(),
            _ => e.message,
        })
    }

    async fn newest(&self, cancel: &CancellationToken) -> Result<Note, String> {
        let mut again = true;
        loop {
            let text = self.read(&self.source.address, cancel).await?;
            let signature = self.read(&format!("{}.sig", self.source.address), cancel).await?;
            match Note::read(&text, &String::from_utf8_lossy(&signature), &self.source) {
                Ok(note) => {
                    let kept = std::fs::create_dir_all(&self.folder)
                        .and_then(|()| std::fs::write(self.folder.join(NOTE), &text))
                        .and_then(|()| std::fs::write(self.folder.join(format!("{NOTE}.sig")), &signature));
                    if let Err(e) = kept {
                        tracing::warn!("the note about the newest version could not be kept: {e}");
                    }
                    return Ok(note);
                }
                // Perhaps a version was published right between the two.
                Err(_) if again => again = false,
                Err(e) => return Err(e),
            }
        }
    }

    /// Asks for the newest version. What comes out of it is in the view.
    pub async fn look(&self, app: &App) -> Result<(), String> {
        if !self.source.is_there() {
            return Err("This copy of the app does not know where to look for new versions.".into());
        }
        {
            let mut now = held(&self.now);
            if now.step != Step::None {
                return Ok(());
            }
            now.step = Step::Looking;
        }
        app.desk.hub.changed("update");
        let found = self.newest(&app.stop).await;
        let at = app.desk.clock.now();
        let result = {
            let mut now = held(&self.now);
            now.step = Step::None;
            now.tried_at = at;
            now.in_vain = found.as_ref().err().cloned();
            found.map(|note| {
                now.kept.looked_at = at;
                now.note = Some(note);
            })
        };
        self.keep();
        app.desk.hub.changed("update");
        result
    }

    /// Once a day, unless the user does not want that.
    pub fn look_if_due(app: &Arc<App>) {
        let (me, at) = (&app.updates, app.desk.clock.now());
        if !me.source.is_there() || !app.desk.settings.get().desktop.look_for_updates {
            return;
        }
        let is_due = {
            let now = held(&me.now);
            // A clock that was set back must not put it off for years.
            let since = |then: i64| (at - then).abs();
            now.step == Step::None && since(now.kept.looked_at) >= DAY && since(now.tried_at) >= HOUR
        };
        // Not right after the start, when the user waits for the window.
        if is_due && at - app.started_at > MINUTE {
            let app = app.clone();
            tokio::spawn(async move {
                if let Err(e) = app.updates.look(&app).await {
                    tracing::info!("looking for a new version: {e}");
                }
            });
        }
    }

    // Installing ---------------------------------------------------------------------------------

    /// Begins to bring the new version here. How far it is, and what goes wrong, is in the view.
    pub fn install(app: &Arc<App>) -> Result<(), String> {
        let me = &app.updates;
        if let Some(why) = app.shell.cannot_update() {
            return Err(why.into());
        }
        let (note, cancel) = {
            let mut now = held(&me.now);
            let news = now.note.clone().filter(|n| is_newer(&n.version, VERSION));
            let note = news.ok_or("This is the newest version already.")?;
            match now.step {
                Step::None => {}
                Step::Looking => {
                    return Err("The app is just looking for new versions. Try it again in a moment.".into());
                }
                _ => return Ok(()),
            }
            (now.step, now.done, now.problem) = (Step::Loading, 0, None);
            now.cancel = app.stop.child_token();
            (note, now.cancel.clone())
        };
        app.desk.hub.changed("update");
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(e) = app.updates.bring(&app, &note, &cancel).await {
                {
                    let mut now = held(&app.updates.now);
                    now.step = Step::None;
                    if !cancel.is_cancelled() {
                        tracing::warn!("version {} was not installed: {e}", note.version);
                        now.problem = Some(e);
                    }
                }
                app.desk.hub.changed("update");
            }
        });
        Ok(())
    }

    /// Until the installer has it, it can still be called off.
    pub fn stop(&self) {
        held(&self.now).cancel.cancel();
    }

    async fn is_whole(&self, file: &Path, setup: &Setup) -> bool {
        let (path, right) = (file.to_path_buf(), setup.sha256.clone());
        let sum = tokio::task::spawn_blocking(move || sum_of(&path)).await;
        let whole = matches!(sum, Ok(Ok(sum)) if sum.eq_ignore_ascii_case(&right));
        if !whole {
            let _ = std::fs::remove_file(file);
        }
        whole
    }

    async fn bring(&self, app: &App, note: &Note, cancel: &CancellationToken) -> Result<(), String> {
        let setup = note.setup().ok_or("The new version is not there for this kind of computer.")?;
        let address = Url::parse(&self.source.address).and_then(|u| u.join(&setup.path)).map_err(|e| e.to_string())?;
        let piece =
            Piece { address: address.into(), size: setup.size, sha256: setup.sha256.clone(), ..Default::default() };
        let (file, told_at) = (self.place(note), Mutex::new(Instant::now()));
        let told = |word: Word| {
            let waits = match &word {
                Word::There(done) => {
                    held(&self.now).done = *done;
                    None
                }
                Word::Waits(why) => Some(why.message.clone()),
            };
            let news = std::mem::replace(&mut held(&self.now).waits, waits.clone()) != waits;
            let mut last = held(&told_at);
            if news || last.elapsed() > Duration::from_millis(250) {
                *last = Instant::now();
                app.desk.hub.changed("update");
            }
        };
        // One that has lain here since an earlier try is only taken if it is still what it was.
        if local::fetch::is_there(&file, setup.size) {
            self.is_whole(&file, setup).await;
        }
        let end = self.fetch.file(&piece, &file, cancel, &told).await;
        held(&self.now).waits = None;
        end.map_err(|e| e.message)?;
        self.step(app, Step::Waiting);
        // Between two steps of a job there can be a moment in which nothing is at work.
        let mut quiet = 0;
        while quiet < 3 {
            tokio::select! {
                _ = cancel.cancelled() => return Err("Stopped.".into()),
                _ = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
            quiet = if app.at_work().is_empty() { quiet + 1 } else { 0 };
        }
        // That may have taken hours.
        if !self.is_whole(&file, setup).await {
            return Err(DAMAGED.into());
        }
        let trying = |version: &str| {
            held(&self.now).kept.trying = version.into();
            self.keep();
        };
        trying(&note.version);
        self.step(app, Step::Installing);
        tracing::info!("version {} is installed now", note.version);
        app.shell.install(file).inspect_err(|_| trying(""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &[u8] = include_bytes!("../tests/update/update.json");
    const SIGNED: &str = include_str!("../tests/update/update.json.sig");

    fn source() -> Source {
        let key = include_str!("../tests/update/key.txt").to_string();
        Source { address: "http://127.0.0.1:9/latest/update.json".into(), key, app: "an.app.for.tests".into() }
    }

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(domain::ids::new_id("update"));
        std::fs::create_dir_all(folder.join("updates")).unwrap();
        folder
    }

    fn updates(folder: &Path, db: &Arc<Db>) -> Updates {
        Updates::new(source(), folder, db.clone(), "test").unwrap()
    }

    #[test]
    fn versions_are_compared_by_their_numbers() {
        assert!(is_newer("0.10.0", "0.9.9") && is_newer("1.0.0", "0.99.0") && is_newer("0.2.1", "0.2.0"));
        for (a, b) in [
            ("0.2.0", "0.2.0"),
            ("0.1.9", "0.2.0"),
            ("0.3", "0.2.0"),
            ("0.3.0-beta", "0.2.0"),
            ("1.0.0.0", "0.2.0"),
            ("", "0.2.0"),
        ] {
            assert!(!is_newer(a, b), "{a} {b}");
        }
        assert!(numbers(VERSION).is_some(), "otherwise this app never finds a newer one");
    }

    #[test]
    fn only_what_is_signed_for_this_app_counts() {
        let good = source();
        let note = Note::read(TEXT, SIGNED, &good).unwrap();
        assert_eq!(note.version, "9.9.9");
        assert_eq!(note.changes("0.0.1", "9.9.9").len(), 1);
        assert_eq!(note.changes("0.0.0", "0.0.1")[0].text, "- Something old.");
        // As minisign itself writes a signature, without Tauri's wrapping.
        assert!(Note::read(TEXT, &unwrapped(SIGNED), &good).is_ok());

        let changed = String::from_utf8_lossy(TEXT).replace("9.9.9", "9.9.8");
        let refused = |text: &[u8], signature: &str, source: &Source| Note::read(text, signature, source).unwrap_err();
        assert!(refused(changed.as_bytes(), SIGNED, &good).contains("not signed"));
        assert!(refused(TEXT, "nonsense", &good).contains("not signed"));
        assert!(refused(TEXT, SIGNED, &Source { app: "another.app".into(), ..good.clone() }).contains("not signed"));
        // The key of the example of minisign.
        let other = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        assert!(refused(TEXT, SIGNED, &Source { key: other.into(), ..good.clone() }).contains("not signed"));
        assert!(refused(TEXT, SIGNED, &Source { key: String::new(), ..good }).contains("no key"));
    }

    #[test]
    fn the_start_after_an_update_knows_how_it_went() {
        let (folder, db) = (folder(), Arc::new(Db::memory().unwrap()));
        std::fs::write(folder.join("updates").join(NOTE), TEXT).unwrap();
        std::fs::write(folder.join("updates").join(format!("{NOTE}.sig")), SIGNED).unwrap();
        for name in ["setup-0.0.9", "setup-9.9.9", "setup-9.9.9.part"] {
            std::fs::write(
                folder.join("updates").join(name.replace("9.9.9", &format!("9.9.9{}", std::env::consts::EXE_SUFFIX))),
                "x",
            )
            .unwrap();
        }
        // The very first start has nothing to tell, but what was found earlier is still known.
        let view = updates(&folder, &db).view(None, &[]);
        assert_eq!((&view["updated"], &view["problem"]), (&Value::Null, &Value::Null));
        assert_eq!(
            (view["news"]["version"].as_str(), view["news"]["changes"].as_array().map(Vec::len)),
            (Some("9.9.9"), Some(1))
        );
        let left = std::fs::read_dir(folder.join("updates")).unwrap().count();
        assert_eq!(left, 4, "only the old installer is swept away");

        // The installer ran, and this is still the old version.
        let kept = |change: &dyn Fn(&mut Kept)| {
            let mut kept: Kept = db.setting("update").unwrap().unwrap();
            change(&mut kept);
            db.set_setting("update", &kept).unwrap();
        };
        kept(&|k| k.trying = "9.9.9".into());
        let view = updates(&folder, &db).view(None, &[]);
        assert!(view["problem"].as_str().unwrap().contains("9.9.9 could not be installed"));
        assert_eq!(updates(&folder, &db).view(None, &[])["problem"], Value::Null, "it is said once");

        // This is the new version.
        kept(&|k| (k.version, k.trying) = ("0.0.1".into(), VERSION.into()));
        let me = updates(&folder, &db);
        let view = me.view(None, &[]);
        assert_eq!((view["updated"]["from"].as_str(), &view["problem"]), (Some("0.0.1"), &Value::Null));
        assert_eq!(updates(&folder, &db).view(None, &[])["updated"]["from"], "0.0.1", "until the user has seen it");
        me.seen();
        let view = updates(&folder, &db).view(None, &[]);
        assert_eq!((&view["updated"], view["news"]["hidden"].as_bool()), (&Value::Null, Some(true)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
