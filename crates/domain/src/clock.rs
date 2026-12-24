//! Time as a dependency, so that resets and cooldowns can be tested without waiting. All times are UTC milliseconds.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> i64;
}

pub type SharedClock = Arc<dyn Clock>;

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    }
}

/// A clock for tests: it only moves when told to.
pub struct ManualClock(AtomicI64);

impl ManualClock {
    pub fn at(ms: i64) -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(ms)))
    }
    /// Reads "2026-12-23T10:00:00Z".
    pub fn at_time(text: &str) -> Arc<Self> {
        Self::at(parse_time(text).expect("a valid test time"))
    }
    pub fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
    pub fn set(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

pub fn parse_time(text: &str) -> Option<i64> {
    text.parse::<jiff::Timestamp>().ok().map(|t| t.as_millisecond())
}

/// For people: "14:05" today, "24 Dec 08:00" on another day, in the computer's own time zone.
pub fn local_time(ms: i64, now: i64) -> String {
    let zone = jiff::tz::TimeZone::system();
    let at = |ms: i64| jiff::Timestamp::from_millisecond(ms).ok().map(|t| t.to_zoned_datetime(zone.clone()));
    match (at(ms), at(now)) {
        (Some(t), Some(today)) if t.date() == today.date() => t.strftime("%H:%M").to_string(),
        (Some(t), _) => t.strftime("%-d %b %H:%M").to_string(),
        _ => String::new(),
    }
}

/// The same for a sentence in which the day matters: "today, 14:05".
pub fn local_moment(ms: i64, now: i64) -> String {
    let text = local_time(ms, now);
    if text.contains(' ') { text } else { format!("today, {text}") }
}

/// Year, month, day, hour, minute and second on this computer's own clock, for the names of files.
pub fn local_fields(ms: i64) -> [i32; 6] {
    let at = jiff::Timestamp::from_millisecond(ms).unwrap_or_default().to_zoned_datetime(jiff::tz::TimeZone::system());
    let [month, day, hour, minute, second] = [at.month(), at.day(), at.hour(), at.minute(), at.second()].map(i32::from);
    [at.year().into(), month, day, hour, minute, second]
}

pub fn format_time(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map(|t| t.to_string()).unwrap_or_else(|_| ms.to_string())
}

pub const SECOND: i64 = 1_000;
pub const MINUTE: i64 = 60 * SECOND;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;
