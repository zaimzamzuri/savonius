//! Times, as people and models write them.

use serde::{Deserialize, Deserializer, de::Error};

/// Thousandths of a second.
pub type Ms = i64;

/// "1:02.35", "0:04,5" and "62.35" all mean a time.
pub fn read(text: &str) -> Option<Ms> {
    let parts: Vec<&str> = text.trim().trim_end_matches(['s', ' ']).split(':').collect();
    let mut all = 0.0;
    for (i, part) in parts.iter().enumerate() {
        let n: f64 = part.trim().replace(',', ".").parse().ok()?;
        let last = i + 1 == parts.len();
        if !n.is_finite() || n < 0.0 || parts.len() > 3 || (i > 0 && n >= 60.0) || (!last && n.fract() != 0.0) {
            return None;
        }
        all = all * 60.0 + n;
    }
    Some(from_seconds(all))
}

pub fn from_seconds(seconds: f64) -> Ms {
    (seconds * 1_000.0).round() as Ms
}

/// "1:02.35". Two places are finer than one picture of a film.
pub fn show(t: Ms) -> String {
    let t = (t.max(0) + 5) / 10;
    let (minutes, seconds, rest) = (t / 6_000, t / 100 % 60, t % 100);
    match minutes / 60 {
        0 => format!("{minutes}:{seconds:02}.{rest:02}"),
        hours => format!("{hours}:{:02}:{seconds:02}.{rest:02}", minutes % 60),
    }
}

/// "62.35": seconds, for models. A small one that reads "0:12.30" writes "12:30" and means it.
pub fn plain(t: Ms) -> String {
    let t = (t.max(0) + 5) / 10;
    format!("{}.{:02}", t / 100, t % 100)
}

/// A number of seconds, or a time in words.
pub(crate) fn given<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Ms>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Number(f64),
        Text(String),
    }
    let wrong = |what: &str| D::Error::custom(format!("\"{what}\" is no time. Write seconds, or 1:02.5"));
    match Option::<Given>::deserialize(from)? {
        None => Ok(None),
        Some(Given::Number(n)) if n.is_finite() && n >= 0.0 => Ok(Some(from_seconds(n))),
        Some(Given::Number(n)) => Err(wrong(&n.to_string())),
        Some(Given::Text(t)) if t.trim().is_empty() => Ok(None),
        Some(Given::Text(t)) => read(&t).map(Some).ok_or_else(|| wrong(&t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_and_shown() {
        for (text, ms) in
            [("62.35", 62_350), ("1:02.35", 62_350), ("0:04,5", 4_500), ("1:00:01", 3_601_000), ("7 s", 7_000)]
        {
            assert_eq!(read(text), Some(ms), "{text}");
        }
        for wrong in ["", "soon", "-1", "1:70", "1.5:00", "1:2:3:4", "NaN"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
        assert_eq!(
            [show(62_350), show(4), show(3_601_996), show(59_999)],
            ["1:02.35", "0:00.00", "1:00:02.00", "1:00.00"]
        );
        assert_eq!([plain(62_350), plain(4), plain(3_601_996)], ["62.35", "0.00", "3602.00"]);
        for t in [0, 40, 12_340, 3_723_450] {
            assert_eq!((read(&plain(t)), read(&show(t))), (Some(t), Some(t)), "what was shown is understood again");
        }
    }
}
