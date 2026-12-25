//! What was used, counted from the requests themselves. Different units are never added up, and a number a provider
//! did not report stays unknown instead of becoming zero.

use domain::clock::DAY;
use serde::Serialize;
use serde_json::{Value, json};
use store::{Connection, Db, Result, params};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Sums {
    /// What the row is about: a provider, a model, a purpose.
    pub id: String,
    pub name: String,
    pub requests: i64,
    pub succeeded: i64,
    pub failed: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub reasoning_tokens: i64,
    pub cached_tokens: i64,
    /// Requests for which the provider reported no complete numbers.
    pub unreported: i64,
    pub request_units: f64,
    /// What providers said they charged. Anything above zero is a fault that somebody has to look at.
    pub cost_usd: f64,
    /// Requests for which the provider said anything about money at all.
    pub cost_reported: i64,
    pub first_token_ms: Option<f64>,
    pub tokens_per_second: Option<f64>,
}

const SUMS: &str = "count(*), sum(q.status = 'succeeded'), sum(q.status IN ('failed', 'partial')), coalesce(sum(q.input_tokens), 0), coalesce(sum(q.output_tokens), 0),
  coalesce(sum(q.reasoning_tokens), 0), coalesce(sum(q.cached_tokens), 0), sum(q.usage_status <> 'reported' AND q.status IN ('succeeded', 'partial')),
  coalesce(sum(q.request_units), 0.0), coalesce(sum(q.cost_usd), 0.0), count(q.cost_usd),
  avg(CASE WHEN q.status = 'succeeded' THEN q.first_token_ms END),
  avg(CASE WHEN q.status = 'succeeded' AND q.output_tokens > 0 THEN q.output_tokens * 1000.0 / max(q.latency_ms - coalesce(q.first_token_ms, 0), 50) END)";

fn sums(c: &Connection, id: &str, name: &str, join: &str, since: i64, practice: bool) -> Result<Vec<Sums>> {
    let sql = format!(
        "SELECT {id}, {name}, {SUMS} FROM model_requests q {join} WHERE q.created_at >= ?1 AND q.simulated = ?2 AND q.status <> 'running' GROUP BY 1 ORDER BY 3 DESC, 1 LIMIT 200"
    );
    let mut s = c.prepare_cached(&sql)?;
    let rows = s.query_map(params![since, practice], |r| {
        Ok(Sums {
            id: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
            name: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            requests: r.get(2)?,
            succeeded: r.get(3)?,
            failed: r.get(4)?,
            input_tokens: r.get(5)?,
            output_tokens: r.get(6)?,
            reasoning_tokens: r.get(7)?,
            cached_tokens: r.get(8)?,
            unreported: r.get(9)?,
            request_units: r.get(10)?,
            cost_usd: r.get(11)?,
            cost_reported: r.get(12)?,
            first_token_ms: r.get(13)?,
            tokens_per_second: r.get(14)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// `offset`: minutes between the user's clock and UTC, so that a day is the user's day.
pub fn overview(db: &Db, now: i64, days: u32, offset: i32, practice: bool) -> Result<Value> {
    let shift = offset as i64 * 60_000;
    let today = (now + shift).div_euclid(DAY);
    let days = days.clamp(1, 365) as i64;
    let since = (today - days + 1) * DAY - shift;
    db.read(|c| {
        let total = sums(c, "'all'", "'all'", "", since, practice)?.into_iter().next().unwrap_or_default();
        let providers =
            sums(c, "q.provider_id", "p.name", "LEFT JOIN providers p ON p.id = q.provider_id", since, practice)?;
        let models = sums(
            c,
            "q.route_id",
            "coalesce(r.name, q.upstream_id)",
            "LEFT JOIN model_routes r ON r.id = q.route_id",
            since,
            practice,
        )?;
        let purposes = sums(c, "q.purpose", "q.purpose", "", since, practice)?;
        let mut s = c.prepare_cached(
            "SELECT (created_at + ?3) / 86400000, provider_id, count(*), sum(status = 'succeeded'), coalesce(sum(coalesce(input_tokens, 0) + coalesce(output_tokens, 0)), 0)
             FROM model_requests WHERE created_at >= ?1 AND simulated = ?2 AND status <> 'running' GROUP BY 1, 2 ORDER BY 1, 2",
        )?;
        let by_day: Vec<Value> = s
            .query_map(params![since, practice, shift], |r| {
                Ok(json!({ "day": r.get::<_, i64>(0)? * DAY, "provider_id": r.get::<_, String>(1)?, "requests": r.get::<_, i64>(2)?, "succeeded": r.get::<_, i64>(3)?, "tokens": r.get::<_, i64>(4)? }))
            })?
            .collect::<std::result::Result<_, _>>()?;
        let mut s = c.prepare_cached(
            "SELECT provider_id, error_kind, count(*), max(created_at), error_message FROM model_requests
             WHERE created_at >= ?1 AND simulated = ?2 AND error_kind IS NOT NULL AND error_kind <> 'cancelled' GROUP BY 1, 2 ORDER BY 3 DESC LIMIT 50",
        )?;
        let errors: Vec<Value> = s
            .query_map(params![since, practice], |r| {
                Ok(json!({ "provider_id": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "times": r.get::<_, i64>(2)?, "last_at": r.get::<_, i64>(3)?, "message": r.get::<_, Option<String>>(4)? }))
            })?
            .collect::<std::result::Result<_, _>>()?;
        let mut s = c.prepare_cached("SELECT mode, status, count(*) FROM runs WHERE created_at >= ?1 GROUP BY 1, 2 ORDER BY 1, 2")?;
        let runs: Vec<Value> = s
            .query_map([since], |r| Ok(json!({ "mode": r.get::<_, String>(0)?, "status": r.get::<_, String>(1)?, "times": r.get::<_, i64>(2)? })))?
            .collect::<std::result::Result<_, _>>()?;
        let mut s = c.prepare_cached("SELECT tool, count(*), sum(status = 'SUCCEEDED') FROM tool_executions WHERE created_at >= ?1 AND tool <> ?2 GROUP BY 1 ORDER BY 2 DESC LIMIT 50")?;
        // Going back is what the user did, not a model.
        let tools: Vec<Value> = s
            .query_map(params![since, crate::toolbox::back::NAME], |r| Ok(json!({ "tool": r.get::<_, String>(0)?, "times": r.get::<_, i64>(1)?, "succeeded": r.get::<_, i64>(2)? })))?
            .collect::<std::result::Result<_, _>>()?;
        let (running, held): (i64, i64) = c.query_row(
            "SELECT (SELECT count(*) FROM model_requests WHERE status = 'running'), (SELECT count(DISTINCT reservation_id) FROM quota_reservations WHERE state = 'held' AND expires_at > ?1)",
            [now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(json!({
            "since": since, "days": days, "practice": practice, "total": total, "providers": providers, "models": models, "purposes": purposes,
            "by_day": by_day, "errors": errors, "runs": runs, "tools": tools, "running": running, "held": held,
        }))
    })
}

/// How a route did in the last two weeks, for the list of models.
pub fn records(db: &Db, now: i64) -> Result<Vec<Sums>> {
    db.read(|c| {
        let mut all = sums(c, "q.route_id", "''", "", now - 14 * DAY, false)?;
        all.extend(sums(c, "q.route_id", "''", "", now - 14 * DAY, true)?);
        Ok(all)
    })
}

/// The last requests, for somebody who wants to know exactly what happened.
pub fn requests(db: &Db, route_id: Option<&str>, before: Option<i64>, limit: usize) -> Result<Vec<Value>> {
    db.read(|c| {
        let mut s = c.prepare_cached(
            "SELECT q.id, q.run_id, q.conversation_id, q.route_id, coalesce(r.name, q.upstream_id), q.provider_id, q.purpose, q.kind, q.status, q.simulated, q.input_tokens, q.output_tokens,
               q.reasoning_tokens, q.cached_tokens, q.cost_usd, q.usage_status, q.first_token_ms, q.latency_ms, q.error_kind, q.error_message, q.created_at
             FROM model_requests q LEFT JOIN model_routes r ON r.id = q.route_id
             WHERE (?1 IS NULL OR q.route_id = ?1) AND (?2 IS NULL OR q.created_at < ?2) ORDER BY q.created_at DESC, q.rowid DESC LIMIT ?3",
        )?;
        let rows = s.query_map(params![route_id, before, limit.min(500) as i64], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?, "run_id": r.get::<_, Option<String>>(1)?, "conversation_id": r.get::<_, Option<String>>(2)?, "route_id": r.get::<_, String>(3)?,
                "model": r.get::<_, String>(4)?, "provider_id": r.get::<_, String>(5)?, "purpose": r.get::<_, String>(6)?, "kind": r.get::<_, String>(7)?, "status": r.get::<_, String>(8)?,
                "simulated": r.get::<_, bool>(9)?, "input_tokens": r.get::<_, Option<i64>>(10)?, "output_tokens": r.get::<_, Option<i64>>(11)?, "reasoning_tokens": r.get::<_, Option<i64>>(12)?,
                "cached_tokens": r.get::<_, Option<i64>>(13)?, "cost_usd": r.get::<_, Option<f64>>(14)?, "usage_status": r.get::<_, String>(15)?, "first_token_ms": r.get::<_, Option<i64>>(16)?,
                "latency_ms": r.get::<_, Option<i64>>(17)?, "error_kind": r.get::<_, Option<String>>(18)?, "error": r.get::<_, Option<String>>(19)?, "created_at": r.get::<_, i64>(20)?
            }))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::clock::parse_time;

    #[test]
    fn unknown_numbers_stay_unknown_and_days_are_the_users_days() {
        let db = Db::memory().unwrap();
        let now = parse_time("2026-12-23T20:00:00Z").unwrap();
        let add = |id: &str, at: &str, status: &str, tokens: Option<i64>, practice: bool| {
            let usage = if tokens.is_some() { "reported" } else { "unknown" };
            db.write(|tx| {
                tx.execute(
                    "INSERT INTO model_requests(id, route_id, provider_id, account_id, upstream_id, canonical_id, purpose, kind, status, simulated, input_tokens, output_tokens, usage_status, latency_ms, created_at)
                     VALUES (?1, 'r', 'groq', 'a', 'm', 'm', 'chat', 'chat', ?2, ?3, ?4, ?4, ?5, 900, ?6)",
                    params![id, status, practice, tokens, usage, parse_time(at).unwrap()],
                )?;
                Ok(())
            })
            .unwrap();
        };
        add("a", "2026-12-23T19:00:00Z", "succeeded", Some(100), false);
        add("b", "2026-12-23T15:00:00Z", "succeeded", None, false);
        add("c", "2026-12-20T15:00:00Z", "failed", None, false);
        add("d", "2026-12-23T19:00:00Z", "succeeded", Some(5), true);
        // At UTC+8 it is already the 24th, and only the first of them happened on that day.
        let day = overview(&db, now, 1, 480, false).unwrap();
        assert_eq!((day["total"]["requests"].as_i64(), day["total"]["input_tokens"].as_i64()), (Some(1), Some(100)));
        let week = overview(&db, now, 7, 480, false).unwrap();
        assert_eq!((week["total"]["requests"].as_i64(), week["total"]["unreported"].as_i64()), (Some(3), Some(1)));
        assert_eq!((week["total"]["failed"].as_i64(), week["by_day"].as_array().unwrap().len()), (Some(1), 3));
        assert_eq!(overview(&db, now, 7, 480, true).unwrap()["total"]["requests"], 1, "practice is counted apart");
        let list = requests(&db, None, None, 10).unwrap();
        assert!(list.len() == 4 && list.iter().any(|r| r["input_tokens"].is_null()));
        assert_eq!(records(&db, now).unwrap().len(), 2);
    }
}
