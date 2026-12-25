//! Keeps every allowance honest. A request first holds what it may need at most, in one step that no other request
//! can get in between of; afterwards the hold is replaced by what was really used.

use domain::chat::Usage;
use domain::clock::{DAY, HOUR, MINUTE, SharedClock};
use domain::error::LimitHint;
use domain::ids::new_id;
use domain::quota::{Constraint, LimitSource, Metric, Need, QuotaReport, Window};
use domain::route::ModelRoute;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use store::{Connection, Db, Result, Row, Transaction, optional, params};

/// No request runs longer than this, so older holds belong to a program that is gone.
pub const MAX_HOLD: i64 = 30 * MINUTE;

#[derive(Debug, Clone)]
struct Bucket {
    id: String,
    constraint: Constraint,
}

/// What a request has taken for itself until it is settled.
#[derive(Debug, Clone)]
pub struct Hold {
    pub id: String,
    pub request_id: String,
    need: Need,
    buckets: Vec<Bucket>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Refusal {
    /// It will fit later. `at` is None when that depends on other requests finishing.
    Later { message: String, at: Option<i64>, short: bool },
    /// One request alone is bigger than the whole allowance.
    Never { message: String },
}

impl Refusal {
    pub fn message(&self) -> &str {
        match self {
            Self::Later { message, .. } | Self::Never { message } => message,
        }
    }
    pub fn at(&self) -> Option<i64> {
        match self {
            Self::Later { at, .. } => *at,
            Self::Never { .. } => None,
        }
    }
}

pub enum Outcome<'a> {
    /// The provider worked on it. Missing numbers in the usage keep what was planned.
    Used(&'a Usage),
    /// The provider said no before any work: that counts as a request but not as tokens.
    Rejected,
    /// It never left this computer.
    NotSent,
}

/// One allowance as it stands now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Level {
    pub bucket_id: String,
    pub metric: Metric,
    pub label: String,
    pub window: Window,
    pub scope: domain::quota::Scope,
    pub limit: Option<f64>,
    pub used: f64,
    pub held: f64,
    pub remaining: Option<f64>,
    pub resets_at: Option<i64>,
    pub source: LimitSource,
    /// True when the provider's own number was lower than ours, for example because another program uses the account too.
    pub from_provider: bool,
}

impl Level {
    pub fn fraction_left(&self) -> Option<f64> {
        match (self.remaining, self.limit) {
            (Some(left), Some(limit)) if limit > 0.0 => Some((left / limit).clamp(0.0, 1.0)),
            (Some(left), _) => Some(if left > 0.0 { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
    /// Of the allowance for a day or longer that is used up first. Those for a minute are back in a moment.
    pub fn least_left(levels: &[Self]) -> f64 {
        levels.iter().filter(|l| !l.window.is_short()).filter_map(Self::fraction_left).fold(1.0, f64::min)
    }
}

pub struct Quotas {
    db: Arc<Db>,
    clock: SharedClock,
}

struct Report {
    remaining: Option<f64>,
    at: i64,
    reset_at: Option<i64>,
}

impl Quotas {
    pub fn new(db: Arc<Db>, clock: SharedClock) -> Self {
        Self { db, clock }
    }

    fn buckets(route: &ModelRoute) -> Vec<Bucket> {
        let mut out: Vec<Bucket> = Vec::with_capacity(route.constraints.len());
        for c in &route.constraints {
            let id = c.bucket_key(&route.provider_id, &route.account_id, &route.family, &route.upstream_id);
            if !out.iter().any(|b| b.id == id) {
                out.push(Bucket { id, constraint: c.clone() });
            }
        }
        out
    }

    fn save(tx: &Transaction, route: &ModelRoute, bucket: &Bucket, now: i64) -> Result<()> {
        let c = &bucket.constraint;
        // A limit the provider reported in a reply is better than the published one, so it stays until the profile changes.
        tx.prepare_cached(
            "INSERT INTO quota_buckets(id, account_id, scope, metric, window, limit_value, constraint_json, source, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               limit_value = CASE WHEN quota_buckets.source = 'response_header' AND quota_buckets.constraint_json = excluded.constraint_json
                                  THEN quota_buckets.limit_value ELSE excluded.limit_value END,
               source = CASE WHEN quota_buckets.source = 'response_header' AND quota_buckets.constraint_json = excluded.constraint_json
                             THEN quota_buckets.source ELSE excluded.source END,
               constraint_json = excluded.constraint_json, updated_at = excluded.updated_at
             WHERE quota_buckets.constraint_json <> excluded.constraint_json",
        )?
        .execute(params![
            bucket.id,
            route.account_id,
            text(&c.scope)?,
            c.metric.as_str(),
            c.window.to_string(),
            c.limit,
            serde_json::to_string(c)?,
            text(&c.source)?,
            now
        ])?;
        Ok(())
    }

    /// Reads one allowance. Works before the bucket was ever saved: then nothing has been used.
    fn level(c: &Connection, bucket: &Bucket, now: i64) -> Result<(Level, Option<Report>, i64)> {
        let k = &bucket.constraint;
        let bounds = k.reset.bounds(k.window, now);
        // Calendar windows include their first moment, rolling ones leave out the moment that just fell off.
        let after = if bounds.end.is_some() { bounds.start - 1 } else { bounds.start };
        let stored = optional(c.prepare_cached("SELECT limit_value, source, reported_remaining, reported_at, reported_reset_at FROM quota_buckets WHERE id = ?1")?.query_row(
            [&bucket.id],
            |r| {
                Ok((
                    r.get::<_, Option<f64>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            },
        ))?;
        let (limit, source, report) = match stored {
            Some((limit, source, remaining, at, reset_at)) => {
                let source: LimitSource = serde_json::from_value(source.into())?;
                let limit = if source == LimitSource::ResponseHeader { limit } else { k.limit };
                // A report counts until the window it speaks of is over.
                let report = at.filter(|at| *at > after && reset_at.is_none_or(|r| now < r)).map(|at| Report {
                    remaining,
                    at,
                    reset_at,
                });
                (limit, source, report)
            }
            None => (k.limit, k.source, None),
        };
        let since_report = report.as_ref().map_or(i64::MAX, |r| r.at);
        let (used, held, later): (f64, f64, f64) = c
            .prepare_cached(
                "SELECT
                   coalesce(sum(CASE WHEN state IN ('settled', 'expired') AND created_at > ?2 THEN coalesce(settled, reserved) END), 0.0),
                   coalesce(sum(CASE WHEN state = 'held' THEN reserved END), 0.0),
                   coalesce(sum(CASE WHEN state <> 'released' AND created_at > ?3 THEN coalesce(settled, reserved) END), 0.0)
                 FROM quota_reservations WHERE bucket_id = ?1 AND created_at > ?4",
            )?
            .query_row(params![bucket.id, after, since_report, after.min(now - 2 * MAX_HOLD)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let used = if k.window == Window::InFlight { 0.0 } else { used };
        let ours = limit.map(|l| l - used - held);
        let theirs = report.as_ref().and_then(|r| r.remaining).map(|left| left - later);
        let remaining = match (ours, theirs) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let from_provider =
            matches!((ours, theirs), (Some(a), Some(b)) if b < a) || (ours.is_none() && theirs.is_some());
        let resets_at = bounds.end.or(report.as_ref().and_then(|r| r.reset_at)).or_else(|| {
            let length = k.window.length()?;
            optional(c.prepare_cached("SELECT min(created_at) FROM quota_reservations WHERE bucket_id = ?1 AND created_at > ?2 AND state <> 'released'").ok()?.query_row(
                params![bucket.id, after],
                |r| r.get::<_, Option<i64>>(0),
            ))
            .ok()??
            .map(|first| first + length)
        });
        let level = Level {
            bucket_id: bucket.id.clone(),
            metric: k.metric,
            label: k.metric.label().to_string(),
            window: k.window,
            scope: k.scope,
            limit,
            used,
            held,
            remaining: remaining.map(|r| r.max(0.0)),
            resets_at,
            source,
            from_provider,
        };
        Ok((level, report, after))
    }

    /// When enough of a rolling window will have passed for `missing` to be free again.
    fn free_at(c: &Connection, bucket: &Bucket, after: i64, missing: f64) -> Result<Option<i64>> {
        let Some(length) = bucket.constraint.window.length() else { return Ok(None) };
        let mut statement = c.prepare_cached(
            "SELECT created_at, coalesce(settled, reserved) FROM quota_reservations
             WHERE bucket_id = ?1 AND created_at > ?2 AND state <> 'released' ORDER BY created_at",
        )?;
        let mut rows = statement.query(params![bucket.id, after])?;
        let mut freed = 0.0;
        while let Some(row) = rows.next()? {
            freed += row.get::<_, f64>(1)?;
            if freed >= missing {
                return Ok(Some(row.get::<_, i64>(0)? + length));
            }
        }
        Ok(None)
    }

    fn refuse(c: &Connection, bucket: &Bucket, planned: f64, now: i64) -> Result<Option<Refusal>> {
        let (level, report, after) = Self::level(c, bucket, now)?;
        let k = &bucket.constraint;
        if let Some(limit) = level.limit
            && planned > limit
        {
            return Ok(Some(Refusal::Never {
                message: format!(
                    "This needs {} {}, more than the {} allowed per {}.",
                    amount(planned),
                    k.metric.label(),
                    amount(limit),
                    k.window
                ),
            }));
        }
        let Some(left) = level.remaining else { return Ok(None) };
        if planned <= left {
            return Ok(None);
        }
        let bounds = k.reset.bounds(k.window, now);
        let at = match bounds.end {
            Some(end) => Some(end),
            None => match report.filter(|_| level.from_provider).and_then(|r| r.reset_at) {
                Some(at) => Some(at),
                None => Self::free_at(c, bucket, after, planned - left)?,
            },
        };
        let message = if k.window == Window::InFlight {
            format!("{} requests are already running there, which is the most allowed.", amount(level.held))
        } else {
            format!(
                "Needs {} {}, but only {} of {} are left for this {}.",
                amount(planned),
                k.metric.label(),
                amount(left),
                level.limit.map_or("?".into(), amount),
                k.window
            )
        };
        Ok(Some(Refusal::Later { message, at, short: k.window.is_short() }))
    }

    /// Holds everything the request may need, in all allowances at once, or nothing.
    pub fn try_hold(
        &self,
        route: &ModelRoute,
        need: &Need,
        request_id: &str,
        for_ms: i64,
    ) -> Result<std::result::Result<Hold, Refusal>> {
        let now = self.clock.now();
        let buckets = Self::buckets(route);
        self.db.write(|tx| {
            expire(tx, now)?;
            let mut refusal: Option<Refusal> = None;
            for bucket in &buckets {
                Self::save(tx, route, bucket, now)?;
                match Self::refuse(tx, bucket, bucket.constraint.planned(need), now)? {
                    Some(never @ Refusal::Never { .. }) => return Ok(Err(never)),
                    // Of several full allowances the one that takes longest decides when it is worth trying again.
                    Some(later) if refusal.as_ref().is_none_or(|r| later.at().unwrap_or(0) > r.at().unwrap_or(0)) => refusal = Some(later),
                    _ => {}
                }
            }
            if let Some(refusal) = refusal {
                return Ok(Err(refusal));
            }
            let hold = Hold { id: new_id("hold"), request_id: request_id.to_string(), need: *need, buckets };
            let mut insert = tx.prepare_cached(
                "INSERT INTO quota_reservations(reservation_id, bucket_id, request_id, reserved, state, created_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, 'held', ?5, ?6)",
            )?;
            for bucket in &hold.buckets {
                insert.execute(params![hold.id, bucket.id, hold.request_id, bucket.constraint.planned(need), now, now + for_ms.min(MAX_HOLD)])?;
            }
            Ok(Ok(hold))
        })
    }

    /// Would it fit right now? Changes nothing; used to compare routes.
    pub fn check(&self, route: &ModelRoute, need: &Need) -> Result<Option<Refusal>> {
        let now = self.clock.now();
        self.db.read(|c| {
            let mut worst: Option<Refusal> = None;
            for bucket in Self::buckets(route) {
                match Self::refuse(c, &bucket, bucket.constraint.planned(need), now)? {
                    Some(never @ Refusal::Never { .. }) => return Ok(Some(never)),
                    Some(later) if worst.as_ref().is_none_or(|r| later.at().unwrap_or(0) > r.at().unwrap_or(0)) => {
                        worst = Some(later)
                    }
                    _ => {}
                }
            }
            Ok(worst)
        })
    }

    /// Replaces the hold by what was used. Calling it twice changes nothing, and a late answer still corrects an expired hold.
    pub fn settle(&self, hold: &Hold, outcome: Outcome) -> Result<()> {
        let now = self.clock.now();
        self.db.write(|tx| {
            let mut update = tx.prepare_cached(
                "UPDATE quota_reservations SET state = ?3, settled = ?4, settled_at = ?5
                 WHERE reservation_id = ?1 AND bucket_id = ?2 AND state IN ('held', 'expired')",
            )?;
            for bucket in &hold.buckets {
                let k = &bucket.constraint;
                let planned = k.planned(&hold.need);
                let (state, amount) = match &outcome {
                    _ if k.metric == Metric::Concurrent => ("released", 0.0),
                    Outcome::NotSent => ("released", 0.0),
                    Outcome::Rejected if matches!(k.metric, Metric::Requests | Metric::RequestUnits) => {
                        ("settled", planned)
                    }
                    Outcome::Rejected => ("released", 0.0),
                    Outcome::Used(usage) => ("settled", k.taken(usage, &hold.need).unwrap_or(planned)),
                };
                update.execute(params![hold.id, bucket.id, state, amount, now])?;
            }
            Ok(())
        })
    }

    /// Takes over what the provider said in its reply.
    pub fn report(&self, route: &ModelRoute, report: &QuotaReport) -> Result<()> {
        if report.items.is_empty() {
            return Ok(());
        }
        let now = self.clock.now();
        self.db.write(|tx| {
            for item in &report.items {
                for bucket in Self::buckets(route) {
                    let k = &bucket.constraint;
                    if k.metric != item.metric || item.window.is_some_and(|w| w != k.window) {
                        continue;
                    }
                    Self::save(tx, route, &bucket, now)?;
                    tx.execute(
                        "UPDATE quota_buckets SET
                           limit_value = coalesce(?2, limit_value), source = CASE WHEN ?2 IS NULL THEN source ELSE 'response_header' END,
                           reported_remaining = ?3, reported_at = ?4, reported_reset_at = ?5, updated_at = ?4
                         WHERE id = ?1",
                        params![bucket.id, item.limit, item.remaining, now, item.reset_at],
                    )?;
                }
            }
            Ok(())
        })
    }

    /// The provider refused because an allowance is used up. Believes it over our own count until the reset.
    /// Returns when it is worth trying again.
    pub fn used_up(&self, route: &ModelRoute, hint: Option<LimitHint>, retry_at: Option<i64>) -> Result<Option<i64>> {
        let now = self.clock.now();
        let hint = hint.unwrap_or(LimitHint { metric: None, window: None });
        let mut until = retry_at;
        self.db.write(|tx| {
            for bucket in Self::buckets(route) {
                let k = &bucket.constraint;
                // Places for requests that run at the same time come back as soon as one of them ends, which nobody
                // announces. The route takes a rest, and that is all.
                if k.metric == Metric::Concurrent {
                    continue;
                }
                // Only what the provider named. A plain "too many requests" says nothing about which allowance it was.
                let named = hint.window == Some(k.window) && hint.metric.is_none_or(|m| m == k.metric || (m.is_tokens() && k.metric.is_tokens()));
                if !named {
                    continue;
                }
                Self::save(tx, route, &bucket, now)?;
                let reset = k.reset.bounds(k.window, now).end.or(retry_at).or_else(|| Some(now + k.window.length()?.min(DAY)));
                until = until.max(reset);
                tx.execute(
                    "UPDATE quota_buckets SET reported_remaining = 0, reported_at = ?2, reported_reset_at = ?3, updated_at = ?2 WHERE id = ?1",
                    params![bucket.id, now, reset],
                )?;
            }
            Ok(())
        })?;
        Ok(until)
    }

    pub fn levels(&self, route: &ModelRoute) -> Result<Vec<Level>> {
        let now = self.clock.now();
        self.db.read(|c| Self::buckets(route).iter().map(|b| Ok(Self::level(c, b, now)?.0)).collect())
    }

    /// How many requests are at work now, by account.
    pub fn under_way(&self) -> Result<HashMap<String, u32>> {
        let now = self.clock.now();
        self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT b.account_id, count(DISTINCT r.reservation_id) FROM quota_reservations r JOIN quota_buckets b ON b.id = r.bucket_id
                 WHERE r.state = 'held' AND r.expires_at > ?1 GROUP BY b.account_id",
            )?;
            let rows = s.query_map([now], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Holds of programs that crashed count as used, because the provider may well have done the work.
    /// Only for the start of the app, when no request can be under way.
    pub fn recover(&self) -> Result<usize> {
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute("UPDATE quota_reservations SET expires_at = min(expires_at, ?1) WHERE state = 'held'", [now])?;
            expire(tx, now)
        })
    }

    /// Drops ledger rows no window can still look at. Allowances that never renew keep theirs for good.
    pub fn prune(&self) -> Result<usize> {
        let before = self.clock.now() - 40 * DAY;
        self.db.write(|tx| {
            Ok(tx.execute(
                "DELETE FROM quota_reservations WHERE created_at < ?1 AND state <> 'held'
                 AND bucket_id IN (SELECT id FROM quota_buckets WHERE window <> 'total')",
                [before],
            )?)
        })
    }

    /// Every allowance of an account that was ever used, for the Usage page.
    pub fn account_levels(&self, account_id: &str) -> Result<Vec<Level>> {
        let now = self.clock.now();
        self.db.read(|c| {
            let mut statement =
                c.prepare("SELECT id, constraint_json FROM quota_buckets WHERE account_id = ?1 ORDER BY id")?;
            let buckets = statement
                .query_map([account_id], |r| Ok(Bucket { id: r.get("id")?, constraint: r.json("constraint_json")? }))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            buckets.iter().map(|b| Ok(Self::level(c, b, now)?.0)).collect()
        })
    }
}

fn expire(tx: &Transaction, now: i64) -> Result<usize> {
    Ok(tx
        .prepare_cached(
            "UPDATE quota_reservations SET
               state = CASE WHEN bucket_id LIKE '%|in_flight' THEN 'released' ELSE 'expired' END,
               settled = CASE WHEN bucket_id LIKE '%|in_flight' THEN 0 ELSE reserved END,
               settled_at = ?1
             WHERE state = 'held' AND expires_at <= ?1",
        )?
        .execute([now])?)
}

fn text<T: Serialize>(value: &T) -> Result<String> {
    Ok(serde_json::to_value(value)?.as_str().unwrap_or_default().to_string())
}

/// 1234567 becomes "1,234,567".
pub fn amount(value: f64) -> String {
    if value.fract().abs() > 0.001 {
        return format!("{value:.2}");
    }
    let digits = format!("{:.0}", value.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0.0 { format!("-{out}") } else { out }
}

/// Used by callers that need a length for a pause nobody gave a time for.
pub const DEFAULT_PAUSE: i64 = HOUR / 60;

#[cfg(test)]
#[path = "quota_tests.rs"]
mod tests;
