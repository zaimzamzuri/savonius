//! Keeps keys out of logs, errors, tool arguments and everything a model gets to read.

use regex::Regex;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::{LazyLock, RwLock};

const MASK: &str = "[hidden]";

static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)((?:proxy-)?authorization|x-api-key|x-goog-api-key|api[-_ ]?key|access[-_]?token|client[-_]?secret|password)("?\s*[:=]\s*"?)(?:(?:bearer|basic|token)\s+)?[^\s"',;&}\]]{6,}"#,
    )
    .unwrap()
});
static BEARER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bbearer\s+[a-z0-9._~+/=-]{12,}").unwrap());
static SHAPED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:sk|pk|rk)-[A-Za-z0-9_-]{16,}|\bgsk_[A-Za-z0-9]{20,}|\bAIza[0-9A-Za-z_-]{30,}|\bAQ\.[A-Za-z0-9_-]{20,}",
        r"|\bnvapi-[A-Za-z0-9_-]{20,}|\bgh[pousr]_[A-Za-z0-9]{30,}|\bgithub_pat_[A-Za-z0-9_]{30,}",
        r"|\bxox[abprs]-[A-Za-z0-9-]{10,}|\bAKIA[0-9A-Z]{16}\b|\bsav-[0-9a-z]{40,}",
    ))
    .unwrap()
});
static IN_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)([?&](?:key|api_key|token|access_token)=)[^&\s]+").unwrap());

/// Hides anything that has the shape of a key.
pub fn mask(text: &str) -> String {
    let text = IN_URL.replace_all(text, format!("${{1}}{MASK}"));
    let text = NAMED.replace_all(&text, format!("${{1}}${{2}}{MASK}"));
    let text = BEARER.replace_all(&text, format!("Bearer {MASK}"));
    SHAPED.replace_all(&text, MASK).into_owned()
}

/// Knows the keys in use, so they are hidden whatever shape they have.
#[derive(Default)]
pub struct Redactor {
    secrets: RwLock<Vec<String>>,
}

impl Redactor {
    pub fn learn(&self, secret: &str) {
        let secret = secret.trim();
        if secret.len() < 6 {
            return;
        }
        let mut list = self.secrets.write().unwrap_or_else(|e| e.into_inner());
        if !list.iter().any(|s| s == secret) {
            list.push(secret.to_string());
            // The longest first: one key may be the beginning of another.
            list.sort_by_key(|s| std::cmp::Reverse(s.len()));
        }
    }
    /// For a key that is never used again, such as the one of a model that has left the memory.
    pub fn forget(&self, secret: &str) {
        self.secrets.write().unwrap_or_else(|e| e.into_inner()).retain(|s| s != secret);
    }
    /// Hides the keys the app knows and nothing else.
    fn known<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut out = Cow::Borrowed(text);
        for secret in self.secrets.read().unwrap_or_else(|e| e.into_inner()).iter() {
            if out.contains(secret.as_str()) {
                out = Cow::Owned(out.replace(secret.as_str(), MASK));
            }
        }
        out
    }
    pub fn clean(&self, text: &str) -> String {
        mask(&self.known(text))
    }
    /// The same for every text inside a JSON value. Its shape stays as it is.
    pub fn clean_json(&self, value: &Value) -> Value {
        each(value, &|text| self.clean(text))
    }
    /// Hides only the keys that the app itself keeps, in every text inside a JSON value. For conversations that have to stay
    /// as they were otherwise.
    pub fn own(&self, value: &Value) -> Value {
        each(value, &|text| self.known(text).into_owned())
    }
    /// For a question to the user. They have to see all of what they agree to, so only keys that the app itself keeps are
    /// hidden, and signs that hide or turn around what stands beside them are shown.
    pub fn ask(&self, text: &str) -> String {
        visible(&self.known(text))
    }
    pub fn ask_json(&self, value: &Value) -> Value {
        each(value, &|text| self.ask(text))
    }
    pub fn holds_secret(&self, text: &str) -> bool {
        self.secrets.read().unwrap_or_else(|e| e.into_inner()).iter().any(|s| text.contains(s.as_str()))
    }
}

/// Takes out words that only the user may see, such as a password that is to be typed. Short ones only where they stand
/// alone, because they could be a part of any other word.
pub fn leave_out(value: &Value, words: &[String]) -> Value {
    let mut words: Vec<&str> = words.iter().map(String::as_str).filter(|w| !w.is_empty()).collect();
    // The longest first: one may be the beginning of another.
    words.sort_by_key(|w| std::cmp::Reverse(w.len()));
    each(value, &|text| {
        if words.contains(&text) {
            return MASK.into();
        }
        words.iter().fold(text.to_string(), |text, word| match word.chars().count() {
            0..=3 => text.replace(&format!("\"{word}\""), &format!("\"{MASK}\"")),
            _ => text.replace(word, MASK),
        })
    })
}

fn each(value: &Value, change: &dyn Fn(&str) -> String) -> Value {
    match value {
        Value::String(text) => change(text).into(),
        Value::Array(list) => list.iter().map(|v| each(v, change)).collect(),
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), each(v, change))).collect(),
        other => other.clone(),
    }
}

/// Some signs have no picture of their own and change how the text around them looks: a command could read as another one.
fn visible(text: &str) -> String {
    let hides = |c: char| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}')
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{e0000}'..='\u{e007f}')
    };
    let text = text.replace("\r\n", "\n");
    if !text.contains(hides) {
        return text;
    }
    text.chars().map(|c| if hides(c) { format!("⟨U+{:04X}⟩", c as u32) } else { c.to_string() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_keys_by_shape() {
        for (text, leaked) in [
            ("Authorization: Bearer abcdefghijklmnop", "abcdefghijklmnop"),
            ("{\"api_key\":\"very-secret-value\"}", "very-secret-value"),
            ("GET https://x.test/v1?key=AbCdEf123456&alt=sse", "AbCdEf123456"),
            ("used sk-or-v1-0123456789abcdef0123456789 here", "0123456789abcdef"),
            ("gsk_abcdefghijklmnopqrstuvwx", "gsk_abcdefgh"),
            ("x-goog-api-key: AIzaSyA0123456789012345678901234567890", "AIzaSy"),
        ] {
            let clean = mask(text);
            assert!(!clean.contains(leaked), "{clean}");
            assert!(clean.contains(MASK));
        }
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        let text = "The key idea: tokens per minute, 200 OK, path=C:\\work\\app, token count 12";
        assert_eq!(mask(text), text);
    }

    #[test]
    fn a_question_shows_everything_but_the_apps_own_keys() {
        let redactor = Redactor::default();
        redactor.learn("own-key-123456");
        let code = "const password=eval(atob('x'))\nconst token = \"own-key-123456\"";
        assert_eq!(redactor.ask(code), "const password=eval(atob('x'))\nconst token = \"[hidden]\"");
        assert!(redactor.clean(code).contains("password=[hidden]"), "a model still sees less");
        // Turned around, this would read as a harmless ending.
        let trick = redactor.ask_json(&serde_json::json!({ "line": "node a\u{202e}txt.sj", "n": 1 }));
        assert_eq!(trick, serde_json::json!({ "line": "node a⟨U+202E⟩txt.sj", "n": 1 }));
        for fine in ["日本語 مرحبا नमस्ते 👩‍💻", "a\tb\nc", "می‌خواهم"] {
            assert_eq!(redactor.ask(fine), fine);
        }
        assert_eq!(redactor.ask("a\r\nb\rc"), "a\nb⟨U+000D⟩c");
    }

    #[test]
    fn leaves_out_what_is_to_be_typed() {
        let words = ["hunter2", "hunter2-long", "7", ""].map(String::from);
        let steps = serde_json::json!({ "on": 7, "steps": ["type \"hunter2-long\" into 7 fields", "type \"7\" into it", "7", "x hunter2"] });
        assert_eq!(
            leave_out(&steps, &words),
            serde_json::json!({ "on": 7, "steps": ["type \"[hidden]\" into 7 fields", "type \"[hidden]\" into it", "[hidden]", "x [hidden]"] })
        );
    }

    #[test]
    fn hides_known_keys_of_any_shape() {
        let redactor = Redactor::default();
        redactor.learn("plainword");
        redactor.learn("plainword-longer");
        assert_eq!(redactor.clean("a plainword-longer b plainword c"), "a [hidden] b [hidden] c");
        assert!(redactor.holds_secret("xx plainword"));
        let value = serde_json::json!({ "a": ["say \"plainword\"", 1], "b": { "c": "password=hunter22\"" } });
        let clean = redactor.clean_json(&value);
        assert_eq!(clean, serde_json::json!({ "a": ["say \"[hidden]\"", 1], "b": { "c": "password=[hidden]\"" } }));
    }
}
