//! What reply headers say about allowances, in the many ways providers write numbers and times.

use crate::profile::{Alarm, HeaderReport};
use domain::event::Alert;
use domain::quota::{QuotaReport, ReportItem};
use reqwest::header::HeaderMap;

/// "2m59.56s", "7.66s", "120ms", "1h2m" in milliseconds.
pub fn duration(text: &str) -> Option<i64> {
    let mut total = 0f64;
    let mut rest = text.trim();
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let number: f64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let letters = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        total += number
            * match &rest[..letters] {
                "ms" => 1.0,
                "s" => 1_000.0,
                "m" => 60_000.0,
                "h" => 3_600_000.0,
                "d" => 86_400_000.0,
                _ => return None,
            };
        rest = &rest[letters..];
    }
    Some(total.ceil() as i64)
}

/// A reset time written as a length ("7.66s"), as seconds from now, as Unix seconds or milliseconds, or as a date.
pub fn moment(text: &str, now: i64) -> Option<i64> {
    let text = text.trim();
    if let Ok(number) = text.parse::<f64>() {
        return if !number.is_finite() || number < 0.0 {
            None
        } else if number > 1e12 {
            Some(number as i64)
        } else if number > 1e9 {
            Some((number * 1000.0) as i64)
        } else {
            Some(now + (number * 1000.0).ceil() as i64)
        };
    }
    duration(text).map(|d| now + d).or_else(|| domain::clock::parse_time(text))
}

fn number(headers: &HeaderMap, name: &str) -> Option<f64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

pub fn read_report(headers: &HeaderMap, rules: &[HeaderReport], now: i64) -> QuotaReport {
    let items = rules
        .iter()
        .filter_map(|rule| {
            let remaining = number(headers, &rule.remaining);
            let limit = rule.limit.as_deref().and_then(|n| number(headers, n));
            let reset_at = rule
                .reset
                .as_deref()
                .and_then(|n| headers.get(n))
                .and_then(|v| v.to_str().ok())
                .and_then(|v| moment(v, now));
            remaining.is_some().then_some(ReportItem {
                metric: rule.metric,
                window: rule.window,
                limit,
                remaining,
                reset_at,
            })
        })
        .collect();
    QuotaReport { items }
}

pub fn read_alarm(headers: &HeaderMap, rules: &[Alarm], model: &str) -> Option<Alert> {
    rules.iter().find_map(|rule| {
        let value = headers.get(&rule.header)?.to_str().unwrap_or("").trim();
        let rings = if rule.names_model {
            !value.eq_ignore_ascii_case(model)
        } else if let Some(most) = rule.above {
            value.parse::<f64>().is_ok_and(|n| n > most)
        } else {
            rule.value.as_deref().is_none_or(|v| v.eq_ignore_ascii_case(value))
        };
        rings.then(|| Alert { why: rule.means.clone(), account: rule.account })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::quota::Metric;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn reads_every_way_of_writing_a_time() {
        for (text, expected) in [
            ("2m59.56s", Some(NOW + 179_560)),
            ("7.66s", Some(NOW + 7_660)),
            ("120ms", Some(NOW + 120)),
            ("1h2m", Some(NOW + 3_720_000)),
            ("30", Some(NOW + 30_000)),
            ("1800000060", Some(1_800_000_060_000)),
            ("1800000060000", Some(1_800_000_060_000)),
            ("2027-01-15T08:00:00Z", Some(1_800_000_000_000)),
            ("soon", None),
            ("", None),
            ("-5", None),
        ] {
            assert_eq!(moment(text, NOW), expected, "{text}");
        }
    }

    #[test]
    fn a_report_needs_what_is_left() {
        let rule = HeaderReport {
            metric: Metric::TokensTotal,
            window: Some("minute".parse().unwrap()),
            limit: Some("x-ratelimit-limit-tokens".into()),
            remaining: "x-ratelimit-remaining-tokens".into(),
            reset: Some("x-ratelimit-reset-tokens".into()),
        };
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-limit-tokens", "8000".parse().unwrap());
        assert!(read_report(&headers, std::slice::from_ref(&rule), NOW).items.is_empty());
        headers.insert("x-ratelimit-remaining-tokens", "7500".parse().unwrap());
        headers.insert("x-ratelimit-reset-tokens", "3.75s".parse().unwrap());
        let report = read_report(&headers, &[rule], NOW);
        assert_eq!(
            (report.items[0].limit, report.items[0].remaining, report.items[0].reset_at),
            (Some(8000.0), Some(7500.0), Some(NOW + 3750))
        );
    }

    #[test]
    fn alarms_ring_only_for_what_they_name() {
        let alarm = |header: &str, value: Option<&str>, names_model| Alarm {
            header: header.into(),
            value: value.map(Into::into),
            names_model,
            above: None,
            account: false,
            means: header.into(),
        };
        let rules =
            [alarm("x-balance", None, false), alarm("x-fallback", Some("true"), false), alarm("x-model", None, true)];
        let ring = |name: &'static str, value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(name, value.parse().unwrap());
            read_alarm(&headers, &rules, "glm-free").map(|a| a.why)
        };
        assert_eq!(read_alarm(&HeaderMap::new(), &rules, "glm-free"), None);
        assert_eq!(ring("x-balance", "0"), Some("x-balance".into()));
        assert_eq!((ring("x-fallback", "false"), ring("x-fallback", "True")), (None, Some("x-fallback".into())));
        let high = Alarm { above: Some(100.0), account: true, ..alarm("x-limit", None, false) };
        let mut headers = HeaderMap::new();
        headers.insert("x-limit", "250000".parse().unwrap());
        assert!(read_alarm(&headers, std::slice::from_ref(&high), "m").unwrap().account);
        headers.insert("x-limit", "100".parse().unwrap());
        assert!(read_alarm(&headers, &[high], "m").is_none());
        assert_eq!((ring("x-model", "GLM-free"), ring("x-model", "glm-paid")), (None, Some("x-model".into())));
    }
}
