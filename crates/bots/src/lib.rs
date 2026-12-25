//! Bots of Telegram and Discord: how both are spoken to. What comes in is told in the same words for either of them, and
//! what goes out is put into its own. Who may write to the app, and what happens then, is decided elsewhere.

pub mod discord;
#[cfg(any(test, feature = "pretend"))]
#[doc(hidden)]
pub mod pretend;
pub mod telegram;
pub mod text;
#[cfg(test)]
mod text_tests;

use reqwest::Response;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
}

/// Where a chat takes place: the chat, and a topic in it where there are topics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Place {
    pub chat: String,
    pub topic: Option<i64>,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.topic {
            Some(topic) => write!(f, "{}/{topic}", self.chat),
            None => f.write_str(&self.chat),
        }
    }
}

impl FromStr for Place {
    type Err = std::num::ParseIntError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(match text.split_once('/') {
            Some((chat, topic)) => Self { chat: chat.into(), topic: Some(topic.parse()?) },
            None => Self { chat: text.into(), topic: None },
        })
    }
}

/// A file that came with a message. It still lies at the service.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct File {
    /// Its number there, or its address.
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Letter {
    /// Its number at the service. The same letter can come twice, and then it has the same number.
    pub id: i64,
    pub from: Person,
    pub place: Place,
    /// When it was sent, in milliseconds.
    pub sent: i64,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum What {
    Words {
        text: String,
        files: Vec<File>,
        /// Pictures that were sent together come as several letters with the same sign.
        group: Option<String>,
        /// It was chosen from Discord's list of commands, which wants its answer here.
        press: Option<String>,
    },
    /// One of the app's own buttons.
    Pressed { button: String, message: i64, press: String },
    /// The button that stops an answer which is still being written.
    Stopped { draft: i64 },
    /// A topic was opened by hand. `unnamed`: its name is only a guess, and the app may give it a better one.
    Topic { name: String, unnamed: bool },
    /// Something without words, such as a sticker.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Look {
    Yes,
    No,
    Plain,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub words: String,
    /// What comes back when it is pressed: at most 64 bytes.
    pub sends: String,
    pub look: Look,
}

impl Button {
    pub fn new(words: impl Into<String>, sends: impl Into<String>, look: Look) -> Self {
        Self { words: words.into(), sends: sends.into(), look }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// The service does not know the token.
    Token,
    /// Another program reads the messages of the same bot.
    Elsewhere,
    /// Too much at once. Seconds until it may go on.
    Wait(u64),
    /// Not to be reached just now.
    Away(String),
    /// The person has blocked the bot, or the chat is gone.
    Closed,
    /// It does not take this one, and says why.
    Refused(String),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token => f.write_str("the token is not accepted"),
            Self::Elsewhere => f.write_str("another program reads the messages of this bot"),
            Self::Wait(s) => write!(f, "too many messages at once, wait {s} seconds"),
            Self::Away(why) => write!(f, "not reachable: {why}"),
            Self::Closed => f.write_str("the chat is blocked or gone"),
            Self::Refused(why) => write!(f, "refused: {why}"),
        }
    }
}

/// The address of a request can hold the token, so it never gets into an error.
fn away(e: reqwest::Error) -> Trouble {
    Trouble::Away(if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "no connection. Is this computer on the internet?".into()
    } else {
        e.without_url().to_string()
    })
}

fn client(user_agent: &str, address: &str) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(user_agent)
        // The token goes to this one address and nowhere else.
        .redirect(reqwest::redirect::Policy::none())
        .https_only(address.starts_with("https://"))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(40))
}

/// The body, but only so much of it. None: there is more.
async fn at_most(mut response: Response, most: usize) -> Result<Option<Vec<u8>>, Trouble> {
    if response.content_length().is_some_and(|n| n > most as u64) {
        return Ok(None);
    }
    let mut out = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(away)? {
        if out.len() + piece.len() > most {
            return Ok(None);
        }
        out.extend_from_slice(&piece);
    }
    Ok(Some(out))
}

/// A form with files in it, as browsers send one. What it is and its bytes.
fn form(fields: &[(&str, String)], files: &[(&str, &str, &str, &[u8])]) -> (String, Vec<u8>) {
    let mut random = [0; 16];
    getrandom::fill(&mut random).expect("random numbers");
    let edge: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let safe = |name: &str| name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
    let mut out = Vec::new();
    for (name, value) in fields {
        out.extend(format!("--{edge}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    for (name, file, mime, bytes) in files {
        let head =
            format!("--{edge}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{}\"\r\n", safe(file));
        out.extend(head.bytes());
        out.extend(format!("Content-Type: {}\r\n\r\n", safe(mime)).bytes());
        out.extend_from_slice(bytes);
        out.extend(b"\r\n");
    }
    out.extend(format!("--{edge}--\r\n").bytes());
    (format!("multipart/form-data; boundary={edge}"), out)
}

/// Pieces of a text that is too long for one message, cut where it is best.
fn pieces(text: &str, most: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let mut end = 0;
        let mut length = 0;
        for c in rest.chars() {
            length += c.len_utf16();
            if length > most {
                break;
            }
            end += c.len_utf8();
        }
        if end < rest.len() {
            let good = ["\n\n", "\n", ". ", " "].iter().find_map(|s| rest[..end].rfind(s).filter(|at| *at > end / 2));
            end = good.map_or(end, |at| at + 1);
        }
        out.push(rest[..end].trim_end().to_string());
        rest = rest[end..].trim_start_matches('\n');
    }
    out
}

/// Words that answer to an older message, with the beginning of that one above them.
fn answering(before: &str, words: String) -> String {
    let before = before.trim();
    if before.is_empty() {
        return words;
    }
    let short: String = before.chars().take(400).collect();
    let end = if short.len() < before.len() { " …" } else { "" };
    format!("{}{end}\n\n{words}", short.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_can_be_written_down() {
        for place in ["4711", "4711/12", "-100123/1"] {
            assert_eq!(place.parse::<Place>().unwrap().to_string(), place);
        }
        assert!("4711/x".parse::<Place>().is_err());
    }

    #[test]
    fn a_long_text_is_cut_between_words_and_nothing_is_lost() {
        let text = "Tea is a drink. ".repeat(700);
        let all = pieces(&text, 4096);
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|p| p.encode_utf16().count() <= 4096 && !p.is_empty()));
        assert_eq!(all.join(" ").split_whitespace().count(), text.split_whitespace().count());
        // Signs that count twice, and no word to cut between.
        let faces = "😀".repeat(3000);
        let all = pieces(&faces, 2000);
        assert_eq!(all.iter().map(|p| p.chars().count()).collect::<Vec<_>>(), [1000, 1000, 1000]);
        assert!(pieces("  \n ", 10).is_empty());
    }

    #[test]
    fn a_file_cannot_add_a_field_to_a_form() {
        let name = "a\"; name=\"chat_id\"\r\n\r\n1.txt";
        let (kind, body) = form(&[("chat_id", "7".into())], &[("document", name, "text/plain", b"tea")]);
        let edge = kind.split_once("boundary=").unwrap().1;
        let body = String::from_utf8(body).unwrap();
        assert_eq!(body.matches(&format!("--{edge}")).count(), 3);
        assert_eq!(body.matches("name=\"chat_id\"").count(), 1, "{body}");
        assert!(body.contains("\r\n\r\ntea\r\n--"));
    }
}
