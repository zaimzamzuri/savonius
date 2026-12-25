//! Chat websites that the user can work with by hand. This is only what is known about them. Nothing in this app opens one of
//! them, sends something there or reads what it answers, and there is no setting for that: their terms speak against it, or
//! nobody has shown that they allow it.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Stands before the name of a website where otherwise the id of a model stands.
pub const SIGN: &str = "web:";

/// Why the app does nothing there by itself. There is no word for "allowed", because there is no code that could use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Automatic {
    /// The terms speak against it.
    Blocked,
    /// Nobody has shown that they allow it.
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Website {
    pub id: String,
    pub name: String,
    pub maker: String,
    pub address: String,
    /// Where the address of a chat there may lead.
    pub hosts: Vec<String>,
    /// Lines of models that come from the same maker. The app may know a free way to ask one of them by itself.
    pub lines: Vec<String>,
    /// Something to try. Nobody has measured it here.
    pub good_for: String,
    pub automatic: Automatic,
    pub why: String,
    pub terms: String,
    pub training: String,
    /// So many tokens of a conversation a chat there is trusted to remember, and where that number comes from.
    pub holds: u32,
    pub holds_from: String,
}

#[derive(Deserialize)]
struct List {
    /// The day on which the terms were read.
    checked: String,
    website: Vec<Website>,
}

fn list() -> &'static List {
    static LIST: OnceLock<List> = OnceLock::new();
    LIST.get_or_init(|| {
        let read = toml::from_str(include_str!("../../../config/websites.toml"));
        read.unwrap_or_else(|e| {
            tracing::error!("the list of websites cannot be read: {e}");
            List { checked: String::new(), website: vec![] }
        })
    })
}

pub fn all() -> &'static [Website] {
    &list().website
}

pub fn checked() -> &'static str {
    &list().checked
}

pub fn find(id: &str) -> Option<&'static Website> {
    all().iter().find(|w| w.id == id)
}

/// Whether this is a website and no model.
pub fn is_one(route_id: &str) -> bool {
    route_id.starts_with(SIGN)
}

/// The model that was picked, if it is one that the app can ask.
pub fn no_website(route_id: &Option<String>) -> Option<&String> {
    route_id.as_ref().filter(|r| !is_one(r))
}

impl Website {
    /// Whether this is the address of a page there. It is only ever shown to the user.
    pub fn fits(&self, address: &str) -> bool {
        let Some(rest) = address.strip_prefix("https://") else { return false };
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        address.len() <= 500
            && !address.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\' || c == '"')
            && self.hosts.iter().any(|h| h == host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_of_them_is_ever_asked_by_the_app() {
        let text = include_str!("../../../config/websites.toml");
        assert_eq!(
            all().iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
            ["chatgpt", "qwen", "deepseek", "kimi", "glm"]
        );
        for w in all() {
            assert!(w.fits(&w.address), "{}: its own address", w.id);
            assert!(w.terms.starts_with("https://") && !w.why.is_empty() && !w.training.is_empty(), "{}", w.id);
            assert!(w.holds >= 2_000 && !w.holds_from.is_empty() && !w.lines.is_empty(), "{}", w.id);
        }
        // Whoever writes "allowed" into the list gets no list, and not a website that the app asks.
        for word in ["\"allowed\"", "\"authorized\"", "true"] {
            let changed = text.replacen("automatic = \"blocked\"", &format!("automatic = {word}"), 1);
            assert!(changed != text && toml::from_str::<List>(&changed).is_err(), "{word}");
        }
        assert!(toml::from_str::<List>(&text.replacen("id = \"qwen\"", "id = \"qwen\"\nbase_url = \"x\"", 1)).is_err());
    }

    #[test]
    fn only_pages_of_the_website_itself_count_as_its_address() {
        let w = find("chatgpt").unwrap();
        for good in ["https://chatgpt.com/", "https://chatgpt.com/c/68a-1f?x=1#y", "https://chatgpt.com"] {
            assert!(w.fits(good), "{good}");
        }
        for bad in [
            "",
            "chatgpt.com/c/1",
            "http://chatgpt.com/c/1",
            "javascript:alert(1)//https://chatgpt.com/",
            "https://chatgpt.com.example.com/c/1",
            "https://example.com/https://chatgpt.com/",
            "https://chatgpt.com@example.com/",
            "https://me@chatgpt.com/",
            "https://chatgpt.com:8443/",
            "https://chatgpt.com\\@example.com/",
            "https://chatgpt.com/ x",
            "https://chatgpt.com/\"onclick=",
        ] {
            assert!(!w.fits(bad), "{bad}");
        }
        assert!(!w.fits(&format!("https://chatgpt.com/{}", "x".repeat(500))));
    }
}
