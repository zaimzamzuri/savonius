//! When something starts by itself: at a time on the wall clock, again and again after so long, when files have changed, or
//! when a free allowance is back.
//!
//! Times are kept as the user says them, and turned into a moment only when somebody asks for the next one. So 08:00 stays
//! 08:00 when summer time begins, and when the user takes the computer to another country.

use crate::clock::{DAY, MINUTE};
use jiff::civil::{Date, DateTime, Time};
use jiff::{Span, Timestamp};
use serde::{Deserialize, Serialize};

pub use jiff::tz::TimeZone;

/// The longest interval, in minutes: a year.
const LONGEST: u32 = 366 * 24 * 60;
/// So many times on one day are enough for a list. More than that is an interval.
const TIMES: usize = 24;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum When {
    /// At this moment of the wall clock, such as "2027-01-05T08:00".
    Once { at: String },
    /// On these days of the week, from 1 for Monday to 7. None: every day.
    Week {
        #[serde(default)]
        days: Vec<u8>,
        times: Vec<String>,
    },
    /// On this day of every month. A month that is shorter has its last day instead.
    Month { day: u8, times: Vec<String> },
    /// Again after so long.
    Every { minutes: u32 },
    /// When files of the project have changed and nothing more has changed for so many seconds. The pattern is the same as
    /// for finding files, such as "src/**/*.rs". Empty: all of them.
    Files {
        #[serde(default)]
        pattern: String,
        #[serde(default = "calm")]
        calm: u32,
    },
    /// When a free allowance that was used up is there again: that of this account, or of any.
    Allowance {
        #[serde(default)]
        account: Option<String>,
    },
}

fn calm() -> u32 {
    30
}

/// The time zone of this computer.
pub fn here() -> TimeZone {
    TimeZone::system()
}

impl When {
    /// What is wrong with it, in words for the user.
    pub fn check(&self) -> Result<(), String> {
        let times = |all: &[String]| match all.iter().find(|t| time(t).is_none()) {
            Some(bad) => Err(format!("\"{bad}\" is no time. Write it like 08:00 or 17:30.")),
            None if all.is_empty() => Err("Say at which time it starts.".into()),
            None if all.len() > TIMES => {
                Err(format!("At most {TIMES} times a day. For more, let it start every so many minutes."))
            }
            None => Ok(()),
        };
        match self {
            Self::Once { at } if moment(at).is_none() => Err("Say on which day and at which time it starts.".into()),
            Self::Week { days, .. } if days.iter().any(|d| !(1..=7).contains(d)) => {
                Err("The days of a week go from 1 for Monday to 7 for Sunday.".into())
            }
            Self::Month { day, .. } if !(1..=31).contains(day) => Err("The day of a month is from 1 to 31.".into()),
            Self::Week { times: all, .. } | Self::Month { times: all, .. } => times(all),
            Self::Every { minutes } if !(1..=LONGEST).contains(minutes) => {
                Err("Once a minute is the most often, and once a year the least.".into())
            }
            Self::Files { calm, .. } if !(5..=24 * 60 * 60).contains(calm) => {
                Err("The quiet after a change is from 5 seconds to a day.".into())
            }
            _ => Ok(()),
        }
    }

    /// Whether it goes by the clock.
    pub fn has_times(&self) -> bool {
        !matches!(self, Self::Files { .. } | Self::Allowance { .. })
    }

    /// The first start after `since`, in milliseconds. None: there is no other one, or it does not go by the clock.
    pub fn next(&self, since: i64, zone: &TimeZone) -> Option<i64> {
        let day = || Some(Timestamp::from_millisecond(since).ok()?.to_zoned_datetime(zone.clone()).date());
        // A time that the clock leaves out when summer time begins is as much later as the clock jumps. One that comes twice
        // when it ends counts the first time.
        let at = |t: DateTime| Some(t.to_zoned_datetime(zone.clone()).ok()?.timestamp().as_millisecond());
        let first = |days: Vec<Date>, times: &[String]| {
            let mut times: Vec<Time> = times.iter().filter_map(|t| time(t)).collect();
            times.sort();
            days.into_iter().find_map(|d| times.iter().filter_map(|t| at(d.to_datetime(*t))).find(|t| *t > since))
        };
        match self {
            Self::Once { at: when } => at(moment(when)?).filter(|t| *t > since),
            Self::Week { days, times } => {
                let today = day()?;
                let on = |d: &Date| days.is_empty() || days.contains(&(d.weekday().to_monday_one_offset() as u8));
                // Eight days, because the time of today may just be over.
                let all = (0..=8).filter_map(|n| today.checked_add(Span::new().days(n)).ok());
                first(all.filter(on).collect(), times)
            }
            Self::Month { day: wanted, times } => {
                let begin = day()?.first_of_month();
                let all = (0..=2).filter_map(|n| begin.checked_add(Span::new().months(n)).ok());
                let on = |m: Date| Date::new(m.year(), m.month(), (*wanted as i8).min(m.days_in_month())).ok();
                first(all.filter_map(on).collect(), times)
            }
            Self::Every { minutes } => Some(since + i64::from(*minutes) * MINUTE),
            Self::Files { .. } | Self::Allowance { .. } => None,
        }
    }

    /// The next few starts from now on, to show them. `since`: when the last one was, or when the plan was made.
    pub fn some(&self, since: i64, now: i64, zone: &TimeZone, most: usize) -> Vec<i64> {
        let mut out: Vec<i64> = Vec::new();
        let mut last = since;
        while out.len() < most {
            match self.next(last, zone) {
                // This one is due already, and what comes after it counts from then on.
                Some(t) if t <= now => last = now,
                Some(t) if t - now < 400 * DAY => {
                    out.push(t);
                    last = t;
                }
                _ => break,
            }
        }
        out
    }
}

/// "8:00" and "08:00". Seconds are nothing for a plan.
fn time(text: &str) -> Option<Time> {
    let (hour, minute) = text.trim().split_once(':')?;
    let number = |t: &str| -> Option<i8> {
        let fits = (1..=2).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
        t.parse().ok().filter(|_| fits)
    };
    Time::new(number(hour)?, number(minute).filter(|_| minute.len() == 2)?, 0, 0).ok()
}

fn moment(text: &str) -> Option<DateTime> {
    let (day, hours) = text.trim().split_once(['T', ' '])?;
    Some(day.parse::<Date>().ok()?.to_datetime(time(hours)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{HOUR, parse_time};

    const KL: &str = "Asia/Kuala_Lumpur";

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }
    fn ms(text: &str) -> i64 {
        parse_time(text).unwrap()
    }
    fn said(when: &When, now: &str, place: &str, most: usize) -> Vec<String> {
        let show = |t: &i64| {
            let there = Timestamp::from_millisecond(*t).unwrap().to_zoned_datetime(zone(place));
            there.strftime("%a %-d %b %H:%M").to_string()
        };
        when.some(ms(now), ms(now), &zone(place), most).iter().map(show).collect()
    }
    fn week(days: &[u8], times: &[&str]) -> When {
        When::Week { days: days.to_vec(), times: times.iter().map(|t| t.to_string()).collect() }
    }

    #[test]
    fn days_and_times_come_in_their_order() {
        // A Saturday afternoon there.
        let now = "2026-12-26T07:00:00Z";
        let twice = week(&[], &["18:00", "8:00"]);
        assert_eq!(said(&twice, now, KL, 3), ["Sat 26 Dec 18:00", "Sun 27 Dec 08:00", "Sun 27 Dec 18:00"]);
        let some = week(&[1, 3], &["09:30"]);
        assert_eq!(said(&some, now, KL, 3), ["Mon 28 Dec 09:30", "Wed 30 Dec 09:30", "Mon 4 Jan 09:30"]);
        // The same day and time next week, when it has just been.
        assert_eq!(said(&week(&[6], &["15:00"]), now, KL, 1), ["Sat 2 Jan 15:00"]);
        assert_eq!(said(&week(&[6], &["15:01"]), now, KL, 1), ["Sat 26 Dec 15:01"]);
    }

    #[test]
    fn a_short_month_has_its_last_day() {
        let when = When::Month { day: 31, times: vec!["07:00".into()] };
        let all = said(&when, "2027-01-31T12:00:00Z", KL, 3);
        assert_eq!(all, ["Sun 28 Feb 07:00", "Wed 31 Mar 07:00", "Fri 30 Apr 07:00"]);
        assert_eq!(said(&when, "2028-02-01T12:00:00Z", "UTC", 1), ["Tue 29 Feb 07:00"]);
    }

    #[test]
    fn a_time_stays_the_same_on_the_wall_when_summer_time_comes_and_goes() {
        let (when, berlin) = (week(&[], &["08:00"]), zone("Europe/Berlin"));
        let day = |t: &str| when.next(ms(t), &berlin).unwrap();
        assert_eq!(day("2027-03-27T12:00:00Z") - day("2027-03-26T12:00:00Z"), 23 * HOUR);
        assert_eq!(day("2027-10-30T12:00:00Z") - day("2027-10-29T12:00:00Z"), 25 * HOUR);
        // 02:30 is left out on the first of these days, and comes twice on the second one.
        let night = week(&[], &["02:30"]);
        assert_eq!(night.next(ms("2027-03-28T00:00:00Z"), &berlin), Some(ms("2027-03-28T01:30:00Z")));
        let evening = ms("2027-10-30T12:00:00Z");
        let twice = night.some(evening, evening, &berlin, 2);
        assert_eq!(twice, [ms("2027-10-31T00:30:00Z"), ms("2027-11-01T01:30:00Z")], "it starts only once");
    }

    #[test]
    fn another_country_has_its_own_eight_o_clock() {
        let when = week(&[], &["08:00"]);
        let since = ms("2026-12-26T07:00:00Z");
        assert_eq!(when.next(since, &zone(KL)), Some(ms("2026-12-27T00:00:00Z")));
        assert_eq!(when.next(since, &zone("America/New_York")), Some(ms("2026-12-26T13:00:00Z")));
    }

    #[test]
    fn an_interval_counts_from_the_last_start() {
        let (when, utc) = (When::Every { minutes: 90 }, TimeZone::UTC);
        let start = ms("2026-12-26T00:00:00Z");
        assert_eq!(when.next(start, &utc), Some(start + 90 * MINUTE));
        // After a night without the app, one is due, and the others are shown from now on.
        let morning = start + 10 * HOUR;
        assert_eq!(when.some(start, morning, &utc, 2), [morning + 90 * MINUTE, morning + 180 * MINUTE]);
    }

    #[test]
    fn once_is_once_and_other_kinds_have_no_time() {
        let once = When::Once { at: "2027-01-05T08:00".into() };
        assert_eq!(said(&once, "2026-12-26T07:00:00Z", KL, 5), ["Tue 5 Jan 08:00"]);
        assert_eq!(once.next(ms("2027-01-05T00:00:00Z"), &zone(KL)), None, "this moment is over");
        for when in [When::Files { pattern: String::new(), calm: 30 }, When::Allowance { account: None }] {
            assert!(when.check().is_ok() && !when.has_times() && when.next(0, &TimeZone::UTC).is_none());
        }
    }

    #[test]
    fn what_makes_no_sense_is_said_in_words() {
        let bad = [
            week(&[], &[]),
            week(&[8], &["08:00"]),
            week(&[], &["25:00"]),
            week(&[], &["8"]),
            week(&[], &["08:5"]),
            week(&[], &["+8:00"]),
            week(&[], &["08:00"; 25]),
            When::Month { day: 0, times: vec!["08:00".into()] },
            When::Every { minutes: 0 },
            When::Files { pattern: String::new(), calm: 0 },
            When::Once { at: "tomorrow".into() },
            When::Once { at: "2027-02-30T08:00".into() },
        ];
        for when in bad {
            assert!(when.check().is_err(), "{when:?}");
        }
        let read: When = serde_json::from_str(r#"{"kind":"week","times":["08:00"]}"#).unwrap();
        assert_eq!(read, week(&[], &["08:00"]));
        let written = serde_json::to_value(When::Every { minutes: 5 }).unwrap();
        assert_eq!(written, serde_json::json!({ "kind": "every", "minutes": 5 }));
    }
}
