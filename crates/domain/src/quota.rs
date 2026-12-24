//! Allowances: what is counted, over which time, for whom, and when it starts again.

use crate::chat::Usage;
use crate::clock::{DAY, SECOND};
use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Requests,
    /// Requests that count for more than one, depending on the model.
    RequestUnits,
    TokensTotal,
    TokensInput,
    TokensOutput,
    TokensUncached,
    MoneyUsd,
    Images,
    AudioSeconds,
    Concurrent,
}

impl Metric {
    pub fn label(self) -> &'static str {
        match self {
            Self::Requests => "requests",
            Self::RequestUnits => "request units",
            Self::TokensTotal => "tokens",
            Self::TokensInput => "input tokens",
            Self::TokensOutput => "output tokens",
            Self::TokensUncached => "uncached tokens",
            Self::MoneyUsd => "US dollars of free credit",
            Self::Images => "images",
            Self::AudioSeconds => "seconds of audio",
            Self::Concurrent => "requests at the same time",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Requests => "requests",
            Self::RequestUnits => "request_units",
            Self::TokensTotal => "tokens_total",
            Self::TokensInput => "tokens_input",
            Self::TokensOutput => "tokens_output",
            Self::TokensUncached => "tokens_uncached",
            Self::MoneyUsd => "money_usd",
            Self::Images => "images",
            Self::AudioSeconds => "audio_seconds",
            Self::Concurrent => "concurrent",
        }
    }
    pub fn is_tokens(self) -> bool {
        matches!(self, Self::TokensTotal | Self::TokensInput | Self::TokensOutput | Self::TokensUncached)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Window {
    Seconds(u32),
    Day,
    Week,
    Month,
    /// Once and never again, like a trial.
    Total,
    /// Requests running at this moment.
    InFlight,
}

impl fmt::Display for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Seconds(1) => f.write_str("second"),
            Self::Seconds(60) => f.write_str("minute"),
            Self::Seconds(3600) => f.write_str("hour"),
            Self::Seconds(s) if s % 86_400 == 0 => write!(f, "{}d", s / 86_400),
            Self::Seconds(s) if s % 3600 == 0 => write!(f, "{}h", s / 3600),
            Self::Seconds(s) if s % 60 == 0 => write!(f, "{}m", s / 60),
            Self::Seconds(s) => write!(f, "{s}s"),
            Self::Day => f.write_str("day"),
            Self::Week => f.write_str("week"),
            Self::Month => f.write_str("month"),
            Self::Total => f.write_str("total"),
            Self::InFlight => f.write_str("in_flight"),
        }
    }
}

impl FromStr for Window {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        Ok(match text {
            "second" => Self::Seconds(1),
            "minute" => Self::Seconds(60),
            "hour" => Self::Seconds(3600),
            "day" => Self::Day,
            "week" => Self::Week,
            "month" => Self::Month,
            "total" => Self::Total,
            "in_flight" => Self::InFlight,
            other => {
                let split = other.len().saturating_sub(1);
                let (number, unit) = (other.get(..split).unwrap_or(""), other.get(split..).unwrap_or(""));
                let unit = match unit {
                    "s" => 1,
                    "m" => 60,
                    "h" => 3600,
                    "d" => 86_400,
                    _ => return Err(format!("unknown time window \"{other}\"")),
                };
                match number.parse::<u32>().ok().and_then(|n| n.checked_mul(unit)) {
                    Some(n) if n > 0 => Self::Seconds(n),
                    _ => return Err(format!("unknown time window \"{other}\"")),
                }
            }
        })
    }
}

impl TryFrom<String> for Window {
    type Error = String;
    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Window> for String {
    fn from(window: Window) -> String {
        window.to_string()
    }
}

impl Window {
    /// The length used when a window rolls. A month counts as 31 days, so that rolling is never too generous.
    pub fn length(self) -> Option<i64> {
        match self {
            Self::Seconds(s) => Some(s as i64 * SECOND),
            Self::Day => Some(DAY),
            Self::Week => Some(7 * DAY),
            Self::Month => Some(31 * DAY),
            Self::Total | Self::InFlight => None,
        }
    }
    /// Short enough that waiting for it is normal.
    pub fn is_short(self) -> bool {
        matches!(self, Self::Seconds(s) if s <= 3600) || self == Self::InFlight
    }
}

/// When a window starts again. Where a provider does not say, "rolling" is the careful choice:
/// staying inside a rolling window also stays inside any fixed one of the same length.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reset {
    #[default]
    Rolling,
    Calendar {
        #[serde(default = "utc")]
        tz: String,
        #[serde(default = "midnight")]
        at: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weekday: Option<String>,
    },
}

fn utc() -> String {
    "UTC".into()
}
fn midnight() -> String {
    "00:00".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub start: i64,
    /// None when it depends on what was used (rolling) or never ends (total).
    pub end: Option<i64>,
}

impl Reset {
    pub fn check(&self) -> Result<(), String> {
        if let Self::Calendar { tz, at, weekday } = self {
            zone(tz)?;
            clock_time(at)?;
            if let Some(day) = weekday {
                week_day(day)?;
            }
        }
        Ok(())
    }

    pub fn bounds(&self, window: Window, now: i64) -> Bounds {
        let rolling = || Bounds { start: window.length().map_or(i64::MIN, |l| now - l), end: None };
        match (self, window) {
            (_, Window::Total | Window::InFlight) => Bounds { start: i64::MIN, end: None },
            (Self::Rolling, _) => rolling(),
            (Self::Calendar { .. }, Window::Seconds(s)) => {
                let length = s as i64 * SECOND;
                let start = now.div_euclid(length) * length;
                Bounds { start, end: Some(start + length) }
            }
            // A profile with a bad time zone never gets this far (see `check`), and if it did, rolling is the careful answer.
            (Self::Calendar { tz, at, weekday }, _) => {
                calendar(window, tz, at, weekday.as_deref(), now).unwrap_or_else(rolling)
            }
        }
    }
}

fn zone(name: &str) -> Result<TimeZone, String> {
    TimeZone::get(name).map_err(|_| format!("unknown time zone \"{name}\""))
}

fn clock_time(text: &str) -> Result<Time, String> {
    let bad = || format!("\"{text}\" is not a time like 00:00");
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    Time::new(h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?, 0, 0).map_err(|_| bad())
}

fn week_day(text: &str) -> Result<Weekday, String> {
    Ok(match text.to_ascii_lowercase().as_str() {
        "monday" => Weekday::Monday,
        "tuesday" => Weekday::Tuesday,
        "wednesday" => Weekday::Wednesday,
        "thursday" => Weekday::Thursday,
        "friday" => Weekday::Friday,
        "saturday" => Weekday::Saturday,
        "sunday" => Weekday::Sunday,
        _ => return Err(format!("unknown weekday \"{text}\"")),
    })
}

/// Calendar windows are worked out on the provider's own calendar, so a day with a clock change has 23 or 25 hours.
fn calendar(window: Window, tz: &str, at: &str, weekday: Option<&str>, now: i64) -> Option<Bounds> {
    let zone = zone(tz).ok()?;
    let time = clock_time(at).ok()?;
    let today = jiff::Timestamp::from_millisecond(now).ok()?.to_zoned_datetime(zone.clone()).date();
    let moment = |date: Date| {
        date.to_datetime(time).to_zoned_datetime(zone.clone()).ok().map(|z| z.timestamp().as_millisecond())
    };
    let first_of_month = |date: Date| Date::new(date.year(), date.month(), 1).ok();
    let wanted = weekday.map(week_day).transpose().ok()?.unwrap_or(Weekday::Monday);
    // Candidates for the start, newest first. The first one that is not in the future is the current window.
    let mut starts: Vec<Date> = Vec::new();
    match window {
        Window::Day => starts.extend([Some(today), today.yesterday().ok()].into_iter().flatten()),
        Window::Week => {
            let mut day = today;
            for _ in 0..8 {
                if day.weekday() == wanted {
                    starts.push(day);
                }
                day = day.yesterday().ok()?;
            }
        }
        Window::Month => {
            let first = first_of_month(today)?;
            starts.extend([Some(first), first.yesterday().ok().and_then(first_of_month)].into_iter().flatten());
        }
        _ => return None,
    }
    let date = starts.into_iter().find(|d| moment(*d).is_some_and(|m| m <= now))?;
    let next = match window {
        Window::Day => date.tomorrow().ok()?,
        Window::Week => date.checked_add(jiff::Span::new().days(7)).ok()?,
        _ => first_of_month(date.checked_add(jiff::Span::new().days(32)).ok()?)?,
    };
    Some(Bounds { start: moment(date)?, end: moment(next) })
}

/// Whose counter it is. A second API key is not a second allowance unless the provider says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Provider,
    #[serde(alias = "organization")]
    Account,
    Project,
    ApiKey,
    #[serde(alias = "model_family")]
    Family,
    #[serde(alias = "organization_model", alias = "account_model")]
    Model,
    /// One allowance shared by a group of models.
    Pool,
    Endpoint,
    Region,
    Ip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitSource {
    PublishedProviderDefault,
    AccountApi,
    ResponseHeader,
    User,
    /// Nobody published it; a careful guess until the provider reports the real number.
    Assumed,
}

/// Some allowances count a cached token or an output token for less or more than one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weights {
    pub input: f64,
    pub cached: f64,
    pub output: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self { input: 1.0, cached: 1.0, output: 1.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    pub metric: Metric,
    pub window: Window,
    /// None: the provider has a limit but does not publish it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<String>,
    #[serde(default)]
    pub reset: Reset,
    pub source: LimitSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<Weights>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Constraint {
    pub fn check(&self) -> Result<(), String> {
        self.reset.check()?;
        if self.limit.is_some_and(|l| !l.is_finite() || l < 0.0) {
            return Err("a limit must be zero or more".into());
        }
        if (self.metric == Metric::Concurrent) != (self.window == Window::InFlight) {
            return Err("\"concurrent\" goes together with the window \"in_flight\"".into());
        }
        if self.scope == Scope::Pool && self.pool.as_deref().unwrap_or("").is_empty() {
            return Err("a shared allowance needs the name of its pool".into());
        }
        Ok(())
    }

    /// Two routes with the same key draw from the same allowance.
    pub fn bucket_key(&self, provider: &str, account: &str, family: &str, model: &str) -> String {
        let owner = match self.scope {
            Scope::Provider => provider.to_string(),
            Scope::Family => format!("{account}|family|{family}"),
            Scope::Model => format!("{account}|model|{model}"),
            Scope::Pool => format!("{account}|pool|{}", self.pool.as_deref().unwrap_or("")),
            Scope::Account => format!("{account}|account"),
            Scope::Project => format!("{account}|project"),
            Scope::ApiKey => format!("{account}|key"),
            Scope::Endpoint => format!("{account}|endpoint"),
            Scope::Region => format!("{account}|region"),
            Scope::Ip => format!("{account}|ip"),
        };
        format!("{owner}|{}|{}", self.metric.as_str(), self.window)
    }

    /// How much of this allowance a request will take, at most.
    pub fn planned(&self, need: &Need) -> f64 {
        let w = self.weights.unwrap_or_default();
        match self.metric {
            Metric::Requests | Metric::Concurrent => 1.0,
            Metric::RequestUnits => need.units,
            Metric::TokensTotal => need.input * w.input.max(w.cached) + need.output * w.output,
            Metric::TokensInput | Metric::TokensUncached => need.input * w.input,
            Metric::TokensOutput => need.output * w.output,
            Metric::MoneyUsd => need.money_usd,
            Metric::Images => need.images,
            Metric::AudioSeconds => need.audio_seconds,
        }
    }

    /// How much it really took. None: the provider did not say, so the plan has to stand.
    pub fn taken(&self, usage: &Usage, need: &Need) -> Option<f64> {
        let w = self.weights.unwrap_or_default();
        let input = usage.input_tokens.map(|n| n as f64);
        let output = usage.output_tokens.map(|n| n as f64);
        let cached = usage.cached_tokens.unwrap_or(0) as f64;
        match self.metric {
            Metric::Requests | Metric::Concurrent => Some(1.0),
            Metric::RequestUnits => Some(usage.request_units.unwrap_or(need.units)),
            Metric::TokensTotal => Some((input? - cached).max(0.0) * w.input + cached * w.cached + output? * w.output),
            Metric::TokensInput => Some(input? * w.input),
            Metric::TokensUncached => Some((input? - cached).max(0.0) * w.input),
            Metric::TokensOutput => Some(output? * w.output),
            Metric::MoneyUsd => usage.cost_usd,
            Metric::Images => Some(need.images),
            Metric::AudioSeconds => Some(need.audio_seconds),
        }
    }
}

/// The most one request can take, worked out before it is sent.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub input: f64,
    pub output: f64,
    pub units: f64,
    pub images: f64,
    pub audio_seconds: f64,
    pub money_usd: f64,
}

impl Need {
    pub fn tokens(input: u32, output: u32) -> Self {
        Self { input: input as f64, output: output as f64, units: 1.0, images: 0.0, audio_seconds: 0.0, money_usd: 0.0 }
    }
}

/// What a provider said about an allowance, in a header or on its account page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportItem {
    pub metric: Metric,
    pub window: Option<Window>,
    pub limit: Option<f64>,
    pub remaining: Option<f64>,
    pub reset_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QuotaReport {
    pub items: Vec<ReportItem>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{HOUR, format_time, parse_time};

    fn at(text: &str) -> i64 {
        parse_time(text).unwrap()
    }
    fn pacific() -> Reset {
        Reset::Calendar { tz: "America/Los_Angeles".into(), at: "00:00".into(), weekday: None }
    }

    #[test]
    fn windows_read_and_write_the_same() {
        for text in ["second", "minute", "hour", "day", "week", "month", "total", "in_flight", "5h", "90s", "7d", "15m"]
        {
            assert_eq!(text.parse::<Window>().unwrap().to_string(), text);
        }
        for bad in ["", "h", "0h", "-1h", "fortnight", "5x", "9999999d", "é"] {
            assert!(bad.parse::<Window>().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_pacific_day_starts_at_pacific_midnight() {
        let b = pacific().bounds(Window::Day, at("2026-12-23T05:00:00Z"));
        assert_eq!(format_time(b.start), "2026-12-22T08:00:00Z");
        assert_eq!(format_time(b.end.unwrap()), "2026-12-23T08:00:00Z");
    }

    #[test]
    fn days_with_a_clock_change_are_23_or_25_hours_long() {
        let spring = pacific().bounds(Window::Day, at("2027-03-14T20:00:00Z"));
        assert_eq!(spring.end.unwrap() - spring.start, 23 * HOUR);
        let autumn = pacific().bounds(Window::Day, at("2026-11-01T20:00:00Z"));
        assert_eq!(autumn.end.unwrap() - autumn.start, 25 * HOUR);
    }

    #[test]
    fn a_reset_hour_that_a_clock_change_skips_still_works() {
        let reset = Reset::Calendar { tz: "America/Los_Angeles".into(), at: "02:30".into(), weekday: None };
        let b = reset.bounds(Window::Day, at("2027-03-14T18:00:00Z"));
        assert!(b.start <= at("2027-03-14T18:00:00Z") && b.end.unwrap() > at("2027-03-14T18:00:00Z"));
    }

    #[test]
    fn a_week_starts_on_the_providers_day() {
        let monday = Reset::Calendar { tz: "UTC".into(), at: "00:00".into(), weekday: Some("monday".into()) };
        let b = monday.bounds(Window::Week, at("2026-12-23T10:00:00Z"));
        assert_eq!(format_time(b.start), "2026-12-21T00:00:00Z");
        assert_eq!(format_time(b.end.unwrap()), "2026-12-28T00:00:00Z");
        let exactly = monday.bounds(Window::Week, at("2026-12-28T00:00:00Z"));
        assert_eq!(format_time(exactly.start), "2026-12-28T00:00:00Z");
    }

    #[test]
    fn a_month_ends_on_the_first() {
        let b = Reset::Calendar { tz: "UTC".into(), at: "00:00".into(), weekday: None }
            .bounds(Window::Month, at("2026-12-31T23:59:59Z"));
        assert_eq!(
            (format_time(b.start), format_time(b.end.unwrap())),
            ("2026-12-01T00:00:00Z".into(), "2027-01-01T00:00:00Z".into())
        );
    }

    #[test]
    fn rolling_windows_look_back() {
        let now = at("2026-12-23T10:00:00Z");
        assert_eq!(Reset::Rolling.bounds("5h".parse().unwrap(), now), Bounds { start: now - 5 * HOUR, end: None });
    }

    #[test]
    fn profiles_with_wrong_times_are_refused() {
        let bad = Reset::Calendar { tz: "Mars/Base".into(), at: "00:00".into(), weekday: None };
        assert!(bad.check().unwrap_err().contains("time zone"));
        assert!(Reset::Calendar { tz: "UTC".into(), at: "25:00".into(), weekday: None }.check().is_err());
        assert!(
            Reset::Calendar { tz: "UTC".into(), at: "00:00".into(), weekday: Some("someday".into()) }.check().is_err()
        );
    }

    fn constraint(metric: Metric, scope: Scope) -> Constraint {
        Constraint {
            metric,
            window: Window::Day,
            limit: Some(100.0),
            scope,
            pool: Some("free".into()),
            reset: Reset::Rolling,
            source: LimitSource::PublishedProviderDefault,
            weights: None,
            note: None,
        }
    }

    #[test]
    fn a_shared_pool_has_one_key_for_all_its_models() {
        let pool = constraint(Metric::Requests, Scope::Pool);
        assert_eq!(pool.bucket_key("p", "a", "f1", "m1"), pool.bucket_key("p", "a", "f2", "m2"));
        let own = constraint(Metric::Requests, Scope::Model);
        assert_ne!(own.bucket_key("p", "a", "f", "m1"), own.bucket_key("p", "a", "f", "m2"));
        assert_ne!(own.bucket_key("p", "a1", "f", "m"), own.bucket_key("p", "a2", "f", "m"));
    }

    #[test]
    fn weights_make_cached_tokens_cheaper() {
        let mut c = constraint(Metric::TokensTotal, Scope::Account);
        c.weights = Some(Weights { input: 1.0, cached: 0.1, output: 4.0 });
        let need = Need::tokens(1000, 100);
        assert_eq!(c.planned(&need), 1400.0);
        let usage =
            Usage { input_tokens: Some(1000), cached_tokens: Some(900), output_tokens: Some(50), ..Default::default() };
        assert_eq!(c.taken(&usage, &need), Some(100.0 + 90.0 + 200.0));
        assert_eq!(c.taken(&Usage::default(), &need), None, "unknown usage is not zero");
    }

    #[test]
    fn a_profile_can_be_written_the_short_way() {
        let json = r#"{"metric":"tokens_total","window":"minute","limit":8000,"scope":"organization_model","source":"published_provider_default"}"#;
        let c: Constraint = serde_json::from_str(json).unwrap();
        assert_eq!(
            (c.metric, c.window, c.scope, c.limit),
            (Metric::TokensTotal, Window::Seconds(60), Scope::Model, Some(8000.0))
        );
        c.check().unwrap();
    }
}
