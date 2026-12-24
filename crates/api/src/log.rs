//! A small log: one file a day, one line for each thing that happened, and never a key in it.

use domain::clock::{DAY, format_time, local_time};
use domain::redact::{Redactor, mask};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tracing::field::{Field, Visit};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber, span};

const OWN: [&str; 9] = ["api", "engine", "providers", "tools", "store", "domain", "mock", "cli", "desktop"];

pub struct Log {
    folder: PathBuf,
    file: Mutex<(String, Option<File>)>,
    keys: OnceLock<Arc<Redactor>>,
    /// Also on the screen, for the command line.
    aloud: bool,
}

/// The one log of this program. A second call gives the same one.
static LOG: OnceLock<Arc<Log>> = OnceLock::new();
/// The user can change it while the app runs. The number is the place in `LEVELS`.
static LEAST: AtomicUsize = AtomicUsize::new(2);
const LEVELS: [(&str, Level); 4] =
    [("error", Level::ERROR), ("warn", Level::WARN), ("info", Level::INFO), ("debug", Level::DEBUG)];

/// The least important thing that is still written down.
pub fn set_level(name: &str) {
    if let Some(n) = LEVELS.iter().position(|(l, _)| *l == name) {
        LEAST.store(n, Ordering::Relaxed);
    }
}

/// Libraries talk a lot. Of them only warnings are kept.
fn is_kept(level: Level, own: bool, least: Level) -> bool {
    level <= if own { least } else { least.min(Level::WARN) }
}

pub fn start(folder: &Path, aloud: bool) -> Arc<Log> {
    LOG.get_or_init(|| {
        let _ = std::fs::create_dir_all(folder);
        let log = Arc::new(Log { folder: folder.into(), file: Mutex::default(), keys: OnceLock::new(), aloud });
        let _ = tracing::subscriber::set_global_default(Ear(log.clone()));
        log
    })
    .clone()
}

fn now() -> i64 {
    domain::clock::Clock::now(&domain::clock::SystemClock)
}

impl Log {
    /// From now on the keys in use are known and hidden, whatever they look like.
    pub fn knows(&self, keys: Arc<Redactor>) {
        let _ = self.keys.set(keys);
    }

    fn write(&self, level: &Level, target: &str, text: &str) {
        let text = match self.keys.get() {
            Some(keys) => keys.clean(text),
            None => mask(text),
        };
        let time = format_time(now());
        let line = format!("{time} {level:<5} {target}: {}\n", text.replace(['\n', '\r'], " "));
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let day = time[..10].to_string();
        if file.0 != day {
            let path = self.folder.join(format!("{day}.log"));
            *file = (day, OpenOptions::new().create(true).append(true).open(path).ok());
        }
        if let Some(out) = &mut file.1 {
            let _ = out.write_all(line.as_bytes());
        }
        if self.aloud && *level <= Level::WARN {
            eprintln!("{} {level}: {text}", local_time(now(), now()));
        }
    }
}

struct Ear(Arc<Log>);

#[derive(Default)]
struct Words(String);

impl Visit for Words {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = match field.name() {
            "message" => write!(self.0, "{value:?}"),
            name => write!(self.0, " {name}={value:?}"),
        };
    }
}

impl Subscriber for Ear {
    fn enabled(&self, m: &Metadata<'_>) -> bool {
        let own = m.target().split("::").next().is_some_and(|c| OWN.contains(&c));
        m.is_event() && is_kept(*m.level(), own, LEVELS[LEAST.load(Ordering::Relaxed)].1)
    }
    /// Asked for every line and not only once, because the level can change.
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        Interest::sometimes()
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut words = Words::default();
        event.record(&mut words);
        self.0.write(event.metadata().level(), event.metadata().target(), &words.0);
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

/// The last lines, newest last.
pub fn tail(folder: &Path, lines: usize) -> Vec<String> {
    let mut days: Vec<PathBuf> = files(folder);
    let mut out: Vec<String> = Vec::new();
    while let Some(day) = days.pop() {
        let text = std::fs::read_to_string(day).unwrap_or_default();
        let mut more: Vec<String> = text.lines().rev().take(lines - out.len()).map(str::to_string).collect();
        more.reverse();
        more.append(&mut out);
        out = more;
        if out.len() >= lines {
            break;
        }
    }
    out
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "log"))
        .collect();
    out.sort();
    out
}

/// Old days go. 0 keeps them all.
pub fn sweep(folder: &Path, days: u32) {
    if days == 0 {
        return;
    }
    let oldest = format_time(now() - days as i64 * DAY)[..10].to_string();
    for path in files(folder) {
        if path.file_stem().is_some_and(|s| *s.to_string_lossy() < *oldest) {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_never_say_more_than_warnings() {
        for (level, own, least, kept) in [
            (Level::DEBUG, true, Level::DEBUG, true),
            (Level::DEBUG, true, Level::INFO, false),
            (Level::INFO, false, Level::DEBUG, false),
            (Level::WARN, false, Level::DEBUG, true),
            (Level::WARN, false, Level::ERROR, false),
            (Level::ERROR, true, Level::ERROR, true),
        ] {
            assert_eq!(is_kept(level, own, least), kept, "{level} {own} {least}");
        }
    }

    #[test]
    fn keys_never_reach_the_file_and_old_days_go() {
        let folder = std::env::temp_dir().join(domain::ids::new_id("savlog"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("2020-01-01.log"), "old\n").unwrap();
        let log = Log { folder: folder.clone(), file: Mutex::default(), keys: OnceLock::new(), aloud: false };
        log.write(&Level::INFO, "api", "sent gsk_abcdefghijklmnopqrstuvwx to\nthem");
        let keys = Arc::new(Redactor::default());
        keys.learn("a-very-plain-key");
        log.knows(keys);
        log.write(&Level::ERROR, "api", "the key a-very-plain-key was refused");
        let lines = tail(&folder, 10);
        assert_eq!(lines.len(), 3);
        assert!(
            lines[0] == "old"
                && lines[1].contains("sent [hidden] to them")
                && lines[2].contains("the key [hidden] was"),
            "{lines:?}"
        );
        assert_eq!(tail(&folder, 1).len(), 1);
        sweep(&folder, 0);
        assert_eq!(files(&folder).len(), 2);
        sweep(&folder, 14);
        assert_eq!(files(&folder).len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
