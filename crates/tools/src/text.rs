//! Small exact helpers that need neither files nor the network.

use crate::calc::{calculate, show};
use crate::{Failure, Output, Result, schema, text_of};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{ToSpan, ZonedDateTime};
use serde_json::Value;

pub fn title(name: &str, args: &Value) -> String {
    match name {
        "calculator" => format!("Calculate {}", crate::middle_cut(text_of(args, "expression"), 200)),
        "date_time" => "Look at the clock".into(),
        "token_counter" => "Count tokens".into(),
        "validate_json" => "Check JSON".into(),
        _ => format!("Change a text: {}", text_of(args, "operation").replace('_', " ")),
    }
}

fn date_time(args: &Value) -> Result<String> {
    let zone = match text_of(args, "time_zone") {
        "" => TimeZone::system(),
        name => TimeZone::get(name).map_err(|_| {
            Failure::invalid(format!("\"{name}\" is not a time zone. Use a name such as Europe/Berlin."))
        })?,
    };
    let now = ZonedDateTime::now().with_time_zone(zone.clone());
    let days = args["add_days"].as_i64().unwrap_or(0);
    let given = text_of(args, "date");
    if given.is_empty() && days == 0 {
        let utc = now.with_time_zone(TimeZone::UTC);
        return Ok(format!(
            "{} ({})\nUTC: {}",
            now.strftime("%Y-%m-%d %H:%M:%S, %A, week %V"),
            zone.iana_name().unwrap_or("local time"),
            utc.strftime("%Y-%m-%d %H:%M:%S")
        ));
    }
    let start: Date = if given.is_empty() {
        now.date()
    } else {
        given.parse().map_err(|_| Failure::invalid(format!("\"{given}\" is not a date like 2026-12-23.")))?
    };
    let end = start.checked_add(days.days()).map_err(|_| Failure::invalid("That date is too far away."))?;
    let away = now.date().until(end).map(|s| s.get_days()).unwrap_or(0);
    let relation = match away {
        0 => "today".to_string(),
        n if n > 0 => format!("{n} days from today"),
        n => format!("{} days ago", -n),
    };
    Ok(format!("{}, {} ({relation})", end, end.strftime("%A, week %V")))
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn unpercent(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match code {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
    }
    out
}

fn transform(text: &str, operation: &str) -> Result<String> {
    let lines = || text.lines().collect::<Vec<_>>();
    Ok(match operation {
        "upper" => text.to_uppercase(),
        "lower" => text.to_lowercase(),
        "title" => {
            let mut start = true;
            text.chars()
                .flat_map(|c| {
                    let out: Vec<char> = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
                    start = !(c.is_alphanumeric() || c == '\'' || c == '’');
                    out
                })
                .collect()
        }
        "trim_lines" => lines().iter().map(|l| l.trim()).collect::<Vec<_>>().join("\n"),
        "sort_lines" => {
            let mut l = lines();
            l.sort_by_key(|x| x.to_lowercase());
            l.join("\n")
        }
        "unique_lines" => {
            let mut seen = std::collections::HashSet::new();
            lines().into_iter().filter(|l| seen.insert(*l)).collect::<Vec<_>>().join("\n")
        }
        "reverse_lines" => lines().into_iter().rev().collect::<Vec<_>>().join("\n"),
        "number_lines" => {
            lines().iter().enumerate().map(|(i, l)| format!("{}. {l}", i + 1)).collect::<Vec<_>>().join("\n")
        }
        "slug" => text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("-"),
        "base64_encode" => STANDARD.encode(text),
        "base64_decode" => {
            let compact: String = text.split_whitespace().collect();
            let bytes = STANDARD.decode(compact).map_err(|_| Failure::invalid("This is not Base64."))?;
            String::from_utf8(bytes).map_err(|_| Failure::invalid("The decoded data is not text."))?
        }
        "url_encode" => percent(text),
        "url_decode" => String::from_utf8_lossy(&unpercent(text)).into_owned(),
        "sha256" => crate::hash(text.as_bytes()),
        "format_json" => {
            let value: Value =
                serde_json::from_str(text).map_err(|e| Failure::invalid(format!("Not valid JSON: {e}")))?;
            serde_json::to_string_pretty(&value).unwrap_or_default()
        }
        _ => return Err(Failure::invalid(format!("\"{operation}\" is not one of the operations."))),
    })
}

pub fn run(name: &str, args: &Value) -> Result<Output> {
    match name {
        "calculator" => {
            let expression = text_of(args, "expression");
            let result = show(calculate(expression).map_err(Failure::invalid)?);
            Ok(Output::new(format!("= {result}"), format!("{expression} = {result}")))
        }
        "date_time" => {
            let text = date_time(args)?;
            Ok(Output::new(text.lines().next().unwrap_or("").to_string(), text))
        }
        "token_counter" => {
            let text = text_of(args, "text");
            let tokens = domain::tokens::estimate_text(text);
            let counts = format!(
                "about {tokens} tokens, {} characters, {} words, {} lines",
                text.chars().count(),
                text.split_whitespace().count(),
                text.lines().count()
            );
            Ok(Output::new(format!("about {tokens} tokens"), counts))
        }
        "validate_json" => {
            let value: Value = match serde_json::from_str(text_of(args, "json")) {
                Ok(value) => value,
                Err(e) => return Ok(Output::new("Not valid", format!("Not valid JSON: {e}"))),
            };
            if args["schema"].is_object()
                && let Err(why) = schema::check(&args["schema"], &value)
            {
                return Ok(Output::new("Does not fit", format!("Valid JSON, but it does not fit the schema: {why}")));
            }
            Ok(Output::new("Valid", "Valid."))
        }
        "transform_text" => Ok(Output::new("Done", transform(text_of(args, "text"), text_of(args, "operation"))?)),
        _ => Err(Failure::invalid(format!("There is no tool \"{name}\"."))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dates() {
        let day = |args: Value| run("date_time", &args).unwrap().text;
        assert!(
            day(json!({ "date": "2026-12-23", "add_days": 10 })).starts_with("2027-01-02, Saturday, week 53"),
            "{}",
            day(json!({ "date": "2026-12-23", "add_days": 10 }))
        );
        assert!(day(json!({ "time_zone": "Asia/Kuala_Lumpur" })).contains("(Asia/Kuala_Lumpur)\nUTC: "));
        assert!(run("date_time", &json!({ "time_zone": "Mars/Base" })).is_err());
        assert!(run("date_time", &json!({ "date": "tomorrow" })).is_err());
    }

    #[test]
    fn texts() {
        let t = |text: &str, op: &str| transform(text, op).unwrap();
        assert_eq!(t("it's a fine-day", "title"), "It's A Fine-Day");
        assert_eq!(t("Héllo, World!", "slug"), "héllo-world");
        assert_eq!(t("b\na\nb", "unique_lines"), "b\na");
        assert_eq!(t("a b&ü", "url_encode"), "a%20b%26%C3%BC");
        assert_eq!(t("a%20b%26%C3%BC%zz", "url_decode"), "a b&ü%zz");
        assert_eq!(t(&t("hey 😀", "base64_encode"), "base64_decode"), "hey 😀");
        assert_eq!(t("abc", "sha256"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(transform("%%", "base64_decode").is_err());
    }

    #[test]
    fn json_is_checked() {
        let check = |json: &str, schema: Value| {
            run("validate_json", &json!({ "json": json, "schema": schema })).unwrap().summary
        };
        assert_eq!(check("{\"a\":1}", json!({ "required": ["a"] })), "Valid");
        assert_eq!(check("{\"b\":1}", json!({ "required": ["a"] })), "Does not fit");
        assert_eq!(check("{a}", Value::Null), "Not valid");
    }
}
