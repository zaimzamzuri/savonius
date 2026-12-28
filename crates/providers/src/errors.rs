//! Turns every provider's way of saying no into one of ours.

use crate::headers::{duration, moment};
use domain::error::{ErrorKind, LimitHint, ProviderError};
use domain::quota::{Metric, Window};
use reqwest::header::HeaderMap;
use serde_json::Value;

const LONGEST: usize = 600;

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// The readable part of an error reply, whatever its shape.
fn message_of(body: &str) -> (String, String, Value) {
    let json: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    // Google wraps errors in a list when a stream was asked for.
    let json = match json {
        Value::Array(mut list) if !list.is_empty() => list.remove(0),
        other => other,
    };
    let error = json.get("error").cloned().unwrap_or(Value::Null);
    let pick = |v: &Value| v.as_str().map(str::to_string);
    let mut message = pick(&error)
        .or_else(|| error.get("message").and_then(pick))
        .or_else(|| json.get("message").and_then(pick))
        .or_else(|| json.get("detail").and_then(pick))
        .unwrap_or_else(|| if json.is_null() { strip_html(body) } else { json.to_string() });
    // OpenRouter puts what the model's own host said one level deeper.
    if let Some(raw) = error.pointer("/metadata/raw").and_then(pick)
        && !message.contains(&raw)
    {
        message = format!("{message} ({raw})");
    }
    let codes: Vec<String> = ["code", "type", "status", "reason"]
        .iter()
        .filter_map(|k| error.get(k).or_else(|| json.get(k)))
        .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
        .collect();
    (shorten(&message), codes.join(" ").to_lowercase(), if error.is_object() { error } else { json })
}

fn strip_html(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars().take(4_000) {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shorten(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= LONGEST { text.to_string() } else { text.chars().take(LONGEST).chain(['…']).collect() }
}

/// Which allowance the words speak of.
fn limit_hint(text: &str) -> Option<LimitHint> {
    let window = if has(text, &["per-day", "per day", "perday", "daily", "(rpd)", "(tpd)", "_day", "today", "/day"]) {
        Some(Window::Day)
    } else if has(text, &["5-hour", "5 hour", "five-hour", "5h"]) {
        Some(Window::Seconds(5 * 3600))
    } else if has(text, &["per-week", "per week", "weekly"]) {
        Some(Window::Week)
    } else if has(text, &["per-month", "per month", "monthly"]) {
        Some(Window::Month)
    } else if has(text, &["concurren", "simultaneous", "parallel request"]) {
        Some(Window::InFlight)
    } else if has(text, &["per-min", "per minute", "perminute", "(rpm)", "(tpm)", "_rpm", "_tpm", "/min"]) {
        Some(Window::Seconds(60))
    } else if has(text, &["per second", "persecond"]) {
        Some(Window::Seconds(1))
    } else {
        None
    };
    let metric = if window == Some(Window::InFlight) {
        Some(Metric::Concurrent)
    } else if has(text, &["token", "(tpm)", "(tpd)", "_tpm"]) {
        Some(Metric::TokensTotal)
    } else if has(text, &["request", "(rpm)", "(rpd)", "_rpm", "free-models"]) {
        Some(Metric::Requests)
    } else {
        None
    };
    (window.is_some() || metric.is_some()).then_some(LimitHint { metric, window })
}

/// "Please try again in 7m12.5s", "retry after 12 seconds", Google's `retryDelay`, OpenRouter's reset header in the body.
fn retry_in_text(text: &str, error: &Value, now: i64) -> Option<i64> {
    let details = error.get("details").and_then(Value::as_array);
    if let Some(delay) = details.into_iter().flatten().find_map(|d| d.get("retryDelay")?.as_str()) {
        return duration(delay).map(|d| now + d);
    }
    if let Some(reset) = error
        .pointer("/metadata/headers/X-RateLimit-Reset")
        .and_then(|v| v.as_str().map(str::to_string).or_else(|| Some(v.to_string())))
    {
        return moment(&reset, now);
    }
    let after = ["try again in ", "retry in ", "retry after ", "try again after "]
        .iter()
        .find_map(|p| text.find(p).map(|i| &text[i + p.len()..]))?;
    let mut words = after.split_whitespace();
    let first = words.next()?.trim_end_matches(['.', ',']);
    let unit = words.next().unwrap_or("");
    duration(first)
        .or_else(|| {
            let number: f64 = first.parse().ok()?;
            let unit = if unit.starts_with("ms") || unit.starts_with("milli") {
                1.0
            } else if unit.starts_with("min") {
                60_000.0
            } else if unit.starts_with("hour") {
                3_600_000.0
            } else if unit.starts_with("day") {
                86_400_000.0
            } else {
                1_000.0
            };
            Some((number * unit) as i64)
        })
        .map(|d| now + d)
}

pub fn from_reply(status: u16, headers: &HeaderMap, body: &str, now: i64) -> ProviderError {
    let (message, codes, error) = message_of(body);
    let whole = format!(
        "{} {codes} {}",
        message.to_lowercase(),
        error.get("details").map(Value::to_string).unwrap_or_default().to_lowercase()
    );
    let kind = kind_of(status, &whole);
    let mut out = ProviderError::new(
        kind,
        if message.is_empty() {
            format!("The provider answered with status {status} and no explanation.")
        } else {
            message
        },
    );
    out.status = Some(status);
    if matches!(kind, ErrorKind::RateLimited | ErrorKind::QuotaExhausted) {
        out.limit = limit_hint(&whole);
    }
    if matches!(kind, ErrorKind::RateLimited | ErrorKind::QuotaExhausted | ErrorKind::ProviderUnavailable) {
        out.retry_at = headers
            .get("retry-after-ms")
            .and_then(|v| v.to_str().ok()?.trim().parse::<f64>().ok())
            .map(|ms| now + ms as i64)
            .or_else(|| headers.get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| retry_after(v, now)))
            .or_else(|| retry_in_text(&message_lower(&out.message), &error, now));
    }
    out
}

fn message_lower(text: &str) -> String {
    text.to_lowercase()
}

/// Seconds, or a date.
fn retry_after(value: &str, now: i64) -> Option<i64> {
    if let Ok(seconds) = value.trim().parse::<f64>() {
        return (seconds >= 0.0).then_some(now + (seconds * 1000.0) as i64);
    }
    jiff::fmt::rfc2822::parse(value.trim()).ok().map(|t| t.timestamp().as_millisecond())
}

fn kind_of(status: u16, text: &str) -> ErrorKind {
    let too_long = has(
        text,
        &[
            "context length",
            "context_length",
            "context window",
            "context size",
            "maximum context",
            "too many tokens",
            "prompt is too long",
            "input is too long",
            "exceeds the maximum number of tokens",
            "exceeds model max length",
            "reduce the length",
            "input token count",
        ],
    );
    let bad_key = has(
        text,
        &[
            "api key not valid",
            "api_key_invalid",
            "invalid api key",
            "invalid_api_key",
            "incorrect api key",
            "no auth credentials",
            "unauthorized",
        ],
    );
    let no_money = has(
        text,
        &[
            "insufficient_balance",
            "insufficient balance",
            "insufficient credits",
            "insufficient_user_quota",
            "insufficient_quota",
            "add credits",
            "credit balance is too low",
            "requires more credits",
            "payment required",
            "payg_limit_reached",
        ],
    );
    let cannot = has(
        text,
        &[
            "support tool use",
            "does not support tool",
            "tools is not supported",
            "tool use is not supported",
            "tool calling is not supported",
            "does not support image",
            "image input",
            "not support response_format",
            "unsupported parameter",
            "unsupported_parameter",
            "json_schema is not supported",
        ],
    );
    let limited = has(
        text,
        &[
            "rate limit",
            "rate_limit",
            "quota",
            "too many requests",
            "resource_exhausted",
            "tokens per minute",
            "tokens per day",
            "requests per",
        ],
    );
    match status {
        401 => ErrorKind::AuthenticationFailed,
        402 => ErrorKind::PaymentRequired,
        _ if bad_key => ErrorKind::AuthenticationFailed,
        403 if no_money => ErrorKind::PaymentRequired,
        403 if has(text, &["moderation", "flagged", "content policy"]) => ErrorKind::Refused,
        403 if limited => ErrorKind::QuotaExhausted,
        403 => ErrorKind::AccountNotEligible,
        404 if cannot || has(text, &["no endpoints found that support", "no endpoints found matching"]) => {
            ErrorKind::UnsupportedCapability
        }
        404 | 410 => ErrorKind::ModelNotFound,
        // Groq sends 413 when one request is bigger than the allowance per minute.
        413 if limited => ErrorKind::RateLimited,
        413 => ErrorKind::ContextTooLong,
        429 if has(text, &["insufficient_balance", "insufficient credits"]) => ErrorKind::PaymentRequired,
        429 => {
            let window = limit_hint(text).and_then(|h| h.window);
            if window.is_some_and(|w| !w.is_short()) { ErrorKind::QuotaExhausted } else { ErrorKind::RateLimited }
        }
        400 | 409 | 422 if too_long => ErrorKind::ContextTooLong,
        400 | 409 | 422 if no_money => ErrorKind::PaymentRequired,
        400 | 409 | 422 if cannot => ErrorKind::UnsupportedCapability,
        400 | 409 | 422
            if has(
                text,
                &["model_not_found", "model not found", "does not exist", "is not a valid model", "decommissioned"],
            ) =>
        {
            ErrorKind::ModelNotFound
        }
        400 | 409 | 422 => ErrorKind::InvalidRequest,
        408 => ErrorKind::NetworkTimeout,
        // Codes below 500 that gateways use for "busy".
        498..=599 => ErrorKind::ProviderUnavailable,
        _ => ErrorKind::UnknownProviderError,
    }
}

/// An error that arrives inside a stream that had already begun, with the status in the body.
pub fn from_event(error: &Value, now: i64) -> ProviderError {
    let status = error
        .get("code")
        .or_else(|| error.get("status"))
        .and_then(|c| c.as_u64().or_else(|| c.as_str()?.parse().ok()))
        .filter(|c| (400..600).contains(c))
        .unwrap_or(500) as u16;
    from_reply(status, &HeaderMap::new(), &serde_json::json!({ "error": error }).to_string(), now)
}

/// Nothing came back at all.
pub fn from_transport(error: &reqwest::Error) -> ProviderError {
    // The address may carry secrets, so it is not repeated.
    let mut chain = Vec::new();
    let mut source: Option<&dyn std::error::Error> = std::error::Error::source(error);
    while let Some(cause) = source {
        chain.push(cause.to_string());
        source = cause.source();
    }
    let detail = shorten(chain.last().map_or("no details", String::as_str));
    if error.is_connect() || error.is_builder() {
        let more = kept_away(&detail);
        return ProviderError::not_sent(ErrorKind::ProviderUnavailable, format!("Could not connect: {detail}{more}"));
    }
    if error.is_timeout() {
        return ProviderError::new(ErrorKind::NetworkTimeout, "The provider did not answer in time.");
    }
    ProviderError::new(ErrorKind::ProviderUnavailable, format!("The connection failed: {detail}"))
}

/// macOS keeps an app from the devices around it until its owner allows that. All that the app hears then is that no way
/// leads to them.
fn kept_away(detail: &str) -> &'static str {
    if cfg!(target_os = "macos") && detail.contains("(os error 65)") {
        ". If that is a computer in your own network, macOS may be keeping the app from it: allow it under System Settings > Privacy & Security > Local Network."
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn a_mac_that_keeps_the_app_from_the_network_is_explained() {
        let no_way = std::io::Error::from_raw_os_error(65).to_string();
        assert_eq!(kept_away(&no_way).contains("Local Network"), cfg!(target_os = "macos"));
        assert_eq!(kept_away("Connection refused (os error 61)"), "");
    }

    fn read(status: u16, body: &str) -> ProviderError {
        from_reply(status, &HeaderMap::new(), body, NOW)
    }

    #[test]
    fn a_daily_limit_is_not_a_short_pause() {
        let e = read(
            429,
            r#"{"error":{"message":"Rate limit exceeded: free-models-per-day","code":429,"metadata":{"headers":{"X-RateLimit-Reset":"1800003600000"}}}}"#,
        );
        assert_eq!(
            (e.kind, e.limit.unwrap().window, e.retry_at),
            (ErrorKind::QuotaExhausted, Some(Window::Day), Some(1_800_003_600_000))
        );
        let e = read(
            429,
            r#"{"error":{"message":"free-model rate limit reached; slow down and retry","type":"rate_limit_exceeded","code":"free_quota_rpm"}}"#,
        );
        assert_eq!((e.kind, e.limit.unwrap().window), (ErrorKind::RateLimited, Some(Window::Seconds(60))));
        let e = read(429, r#"{"error":{"message":"quota","code":"free_quota_daily"}}"#);
        assert_eq!(e.kind, ErrorKind::QuotaExhausted);
    }

    #[test]
    fn reads_when_to_come_back() {
        let e = read(
            429,
            r#"{"error":{"message":"Rate limit reached for model `x` on tokens per minute (TPM): Limit 8000, Used 7000, Requested 3000. Please try again in 1m12.5s.","type":"tokens","code":"rate_limit_exceeded"}}"#,
        );
        assert_eq!((e.kind, e.retry_at), (ErrorKind::RateLimited, Some(NOW + 72_500)));
        assert_eq!(e.limit, Some(LimitHint { metric: Some(Metric::TokensTotal), window: Some(Window::Seconds(60)) }));
        let e = read(429, r#"{"error":{"message":"Please retry after 12 seconds."}}"#);
        assert_eq!(e.retry_at, Some(NOW + 12_000));
        for (words, hours) in [("in 2 days", 48), ("in 1 day.", 24), ("in 3 hours", 3)] {
            let e =
                read(429, &format!(r#"{{"error":{{"message":"The weekly quota is used up. Try again {words}"}}}}"#));
            assert_eq!((e.kind, e.retry_at), (ErrorKind::QuotaExhausted, Some(NOW + hours * 3_600_000)), "{words}");
        }
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "30".parse().unwrap());
        assert_eq!(from_reply(429, &headers, "", NOW).retry_at, Some(NOW + 30_000));
        headers.insert("retry-after", "Wed, 23 Dec 2026 10:00:00 GMT".parse().unwrap());
        assert_eq!(from_reply(503, &headers, "", NOW).retry_at, domain::clock::parse_time("2026-12-23T10:00:00Z"));
    }

    #[test]
    fn reads_googles_errors() {
        let body = r#"[{"error":{"code":429,"message":"You exceeded your current quota, please check your plan and billing details.","status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.QuotaFailure","violations":[{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]},{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"34.5s"}]}}]"#;
        let e = read(429, body);
        assert_eq!((e.kind, e.retry_at), (ErrorKind::QuotaExhausted, Some(NOW + 34_500)));
        assert_eq!(e.limit.unwrap(), LimitHint { metric: Some(Metric::Requests), window: Some(Window::Day) });
        let e = read(
            400,
            r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#,
        );
        assert_eq!(e.kind, ErrorKind::AuthenticationFailed);
    }

    #[test]
    fn money_is_never_taken_for_a_pause() {
        for (status, body) in [
            (402, "{}"),
            (403, r#"{"error":{"code":"insufficient_user_quota","message":"no balance"}}"#),
            (429, r#"{"error":{"code":"insufficient_balance"}}"#),
            (400, r#"{"error":{"message":"This request requires more credits"}}"#),
        ] {
            assert_eq!(read(status, body).kind, ErrorKind::PaymentRequired, "{status} {body}");
        }
    }

    #[test]
    fn a_request_too_big_for_the_minute_is_a_limit_and_too_big_for_the_model_is_not() {
        let e = read(
            413,
            r#"{"error":{"message":"Request too large for model `m` on tokens per minute (TPM): Limit 8000, Requested 9000"}}"#,
        );
        assert_eq!(e.kind, ErrorKind::RateLimited);
        let e = read(
            400,
            r#"{"error":{"message":"This model's maximum context length is 131072 tokens.","code":"context_length_exceeded"}}"#,
        );
        assert_eq!(e.kind, ErrorKind::ContextTooLong);
        // MLX and OpenVINO say it in plain words.
        for why in [
            "request (7929 tokens) exceeds the available context size (4096 tokens)",
            "Calculator::Process() for node LLMExecutor failed: Number of prompt tokens: 77401 exceeds model max length: 40960",
        ] {
            assert_eq!(read(400, &format!(r#"{{"error": "{why}"}}"#)).kind, ErrorKind::ContextTooLong, "{why}");
        }
    }

    #[test]
    fn the_rest_of_the_list() {
        for (status, body, kind) in [
            (401, "nope", ErrorKind::AuthenticationFailed),
            (
                404,
                r#"{"error":{"message":"No endpoints found that support tool use."}}"#,
                ErrorKind::UnsupportedCapability,
            ),
            (404, r#"{"error":{"message":"model not found"}}"#, ErrorKind::ModelNotFound),
            (410, "", ErrorKind::ModelNotFound),
            (403, r#"{"error":{"message":"Your input was flagged by moderation"}}"#, ErrorKind::Refused),
            (403, r#"{"error":{"message":"verify your email"}}"#, ErrorKind::AccountNotEligible),
            (502, "<html><body><h1>Bad gateway</h1></body></html>", ErrorKind::ProviderUnavailable),
            (529, "", ErrorKind::ProviderUnavailable),
            (418, "", ErrorKind::UnknownProviderError),
            (400, r#"{"detail":"temperature must be below 2"}"#, ErrorKind::InvalidRequest),
        ] {
            let e = read(status, body);
            assert_eq!(e.kind, kind, "{status} {body}");
            assert!(!e.message.is_empty() && !e.message.contains('<'), "{}", e.message);
        }
    }

    #[test]
    fn long_errors_are_cut() {
        assert!(read(500, &"x".repeat(100_000)).message.chars().count() <= LONGEST + 1);
    }
}
