//! Telegram's interface for bots, version 10.5: https://core.telegram.org/bots/api, read on 2026-12-25. The app fetches the
//! messages itself, so nobody has to be able to reach this computer.

use crate::text::{self, Block};
use crate::{Button, File, Letter, Look, Person, Place, Trouble, What, at_most, away, client, form, pieces};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::time::Duration;

pub const ADDRESS: &str = "https://api.telegram.org";
/// Larger files are not given to a bot.
pub const FETCHES: u64 = 20 << 20;
/// Larger files are not taken from one.
pub const SENDS: usize = 50 << 20;
/// Larger pictures have to go as files.
const PICTURE: usize = 10 << 20;
/// What one plain message holds.
const PLAIN: usize = 4096;
/// How long a message waits when Telegram says that too many came at once.
const PATIENCE: u64 = 90;

pub struct Telegram {
    client: Client,
    address: String,
    token: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Me {
    pub id: String,
    pub name: String,
    /// Its name in addresses: https://t.me/HANDLE
    pub handle: String,
    /// Chats with it can be divided into topics.
    pub topics: bool,
}

impl Telegram {
    pub fn new(user_agent: &str, address: &str, token: &str) -> Result<Self, Trouble> {
        // It becomes a part of the address, so nothing else may stand in it.
        let right = token.split_once(':').is_some_and(|(id, rest)| {
            (3..20).contains(&id.len())
                && id.bytes().all(|b| b.is_ascii_digit())
                && (20..100).contains(&rest.len())
                && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        });
        if !right {
            return Err(Trouble::Token);
        }
        let client = client(user_agent, address).build().map_err(away)?;
        Ok(Self { client, address: address.trim_end_matches('/').into(), token: token.into() })
    }

    async fn answer(request: RequestBuilder) -> Result<Value, Trouble> {
        let response = request.send().await.map_err(away)?;
        let status = response.status().as_u16() as u64;
        let body = at_most(response, 8 << 20).await?.unwrap_or_default();
        let mut said: Value = serde_json::from_slice(&body).unwrap_or_default();
        if said["ok"] == true {
            return Ok(said["result"].take());
        }
        let why = said["description"].as_str().unwrap_or("no reason given");
        Err(match said["error_code"].as_u64().unwrap_or(status) {
            401 | 404 => Trouble::Token,
            403 => Trouble::Closed,
            409 => Trouble::Elsewhere,
            429 => Trouble::Wait(said["parameters"]["retry_after"].as_u64().unwrap_or(5)),
            // The topic was deleted. Then nobody waits for this message any more.
            400 if why.contains("thread not found") || why.contains("TOPIC_") => Trouble::Closed,
            400..500 => Trouble::Refused(why.into()),
            code => Trouble::Away(format!("it answered {code}")),
        })
    }

    fn at(&self, method: &str) -> RequestBuilder {
        self.client.post(format!("{}/bot{}/{method}", self.address, self.token))
    }

    async fn call(&self, method: &str, body: &Value) -> Result<Value, Trouble> {
        Self::answer(self.at(method).json(body)).await
    }

    /// The same, but it waits for its turn.
    async fn surely(&self, request: impl Fn() -> RequestBuilder) -> Result<Value, Trouble> {
        let mut waited = 0;
        loop {
            match Self::answer(request()).await {
                Err(Trouble::Wait(s)) if waited + s <= PATIENCE => {
                    waited += s.max(1);
                    tokio::time::sleep(Duration::from_secs(s.max(1))).await;
                }
                said => return said,
            }
        }
    }

    pub async fn me(&self) -> Result<Me, Trouble> {
        let me = self.call("getMe", &json!({})).await?;
        let text = |name: &str| me[name].as_str().unwrap_or("").to_string();
        Ok(Me {
            id: me["id"].as_i64().unwrap_or(0).to_string(),
            name: text("first_name"),
            handle: text("username"),
            topics: me["has_topics_enabled"] == true,
        })
    }

    /// Makes the bot ready: one topic for each chat, the list of commands, and nobody can put it into a group. What it says
    /// about itself is only written if nothing stands there yet.
    pub async fn prepare(&self, commands: &[(&str, &str)], about: &str) -> Result<Me, Trouble> {
        let settings = json!({
            "has_topics_enabled": true,
            "allows_users_to_create_topics": true,
            "can_join_groups": false,
            "supports_guest_queries": false,
        });
        // Without topics there is one chat at a time. That works too.
        match self.call("setMySettings", &settings).await {
            Err(Trouble::Refused(why)) => tracing::info!(why, "Telegram did not take the settings of the bot"),
            said => drop(said?),
        }
        let list: Vec<Value> = commands.iter().map(|(c, d)| json!({ "command": c, "description": d })).collect();
        self.call("setMyCommands", &json!({ "commands": list })).await?;
        let now = self.call("getMyDescription", &json!({})).await?;
        if now["description"].as_str().is_none_or(str::is_empty) {
            self.call("setMyDescription", &json!({ "description": about })).await?;
        }
        self.me().await
    }

    /// Waits up to `wait` seconds for something new. Everything before `from` counts as read and is never given again.
    /// Returns the letters and the highest number that was seen.
    pub async fn letters(&self, from: Option<i64>, wait: u64) -> Result<(Vec<Letter>, Option<i64>), Trouble> {
        let mut body = json!({
            "timeout": wait,
            "allowed_updates": ["message", "callback_query", "stopped_message_generation"],
        });
        if let Some(from) = from {
            body["offset"] = from.into();
        }
        let request = self.at("getUpdates").json(&body).timeout(Duration::from_secs(wait + 20));
        let said = Self::answer(request).await?;
        let all = said.as_array().map(Vec::as_slice).unwrap_or_default();
        Ok((all.iter().filter_map(letter).collect(), all.iter().filter_map(|u| u["update_id"].as_i64()).max()))
    }

    /// Returns the number of the message.
    pub async fn send(
        &self,
        place: &Place,
        blocks: &[Block],
        buttons: &[Vec<Button>],
        silent: bool,
    ) -> Result<i64, Trouble> {
        let mut body = to(place);
        body["disable_notification"] = silent.into();
        let mut rich = body.clone();
        rich["rich_message"] = written(blocks, "");
        if !buttons.is_empty() {
            rich["reply_markup"] = keyboard(buttons);
        }
        let mut said = self.surely(|| self.at("sendRichMessage").json(&rich)).await;
        // Whatever it does not like about the form, the words have to arrive.
        if let Err(Trouble::Refused(why)) = &said {
            tracing::warn!(why, "Telegram refused a message, so it is sent without its form");
            let all = pieces(&text::plain(blocks), PLAIN);
            for (n, piece) in all.iter().enumerate() {
                let mut body = body.clone();
                body["text"] = piece.as_str().into();
                body["link_preview_options"] = json!({ "is_disabled": true });
                if !buttons.is_empty() && n + 1 == all.len() {
                    body["reply_markup"] = keyboard(buttons);
                }
                said = Ok(self.surely(|| self.at("sendMessage").json(&body)).await?);
            }
        }
        Ok(said?["message_id"].as_i64().unwrap_or(0))
    }

    /// Shows an answer that is still being written. It is gone after half a minute, or when a message comes.
    pub async fn draft(&self, place: &Place, id: i64, blocks: Vec<Block>, doing: &str) -> Result<(), Trouble> {
        let mut body = to(place);
        body["draft_id"] = id.into();
        body["can_stop"] = true.into();
        // Of a very long one, only the end is new.
        let part = text::for_telegram(blocks).pop().unwrap_or_default();
        body["rich_message"] = written(&part, doing);
        self.call("sendRichMessageDraft", &body).await.map(drop)
    }

    pub async fn edit(
        &self,
        place: &Place,
        message: i64,
        blocks: &[Block],
        buttons: &[Vec<Button>],
    ) -> Result<(), Trouble> {
        let mut body = to(place);
        body["message_id"] = message.into();
        body["rich_message"] = written(blocks, "");
        body["reply_markup"] = keyboard(buttons);
        match self.surely(|| self.at("editMessageText").json(&body)).await {
            Err(Trouble::Refused(why)) if why.contains("not modified") => Ok(()),
            said => said.map(drop),
        }
    }

    /// Every press has to be answered, or the button goes on waiting.
    pub async fn pressed(&self, press: &str, words: &str) -> Result<(), Trouble> {
        let words: String = words.chars().take(190).collect();
        self.call("answerCallbackQuery", &json!({ "callback_query_id": press, "text": words })).await.map(drop)
    }

    /// None: it is larger than that.
    pub async fn fetch(&self, file: &File, most: usize) -> Result<Option<Vec<u8>>, Trouble> {
        if file.size > most as u64 {
            return Ok(None);
        }
        let said = self.surely(|| self.at("getFile").json(&json!({ "file_id": file.id }))).await?;
        let path = said["file_path"].as_str().ok_or(Trouble::Refused("the file is gone".into()))?;
        let address = format!("{}/file/bot{}/{path}", self.address, self.token);
        let response = self.client.get(address).timeout(Duration::from_secs(180)).send().await.map_err(away)?;
        if !response.status().is_success() {
            return Err(Trouble::Away(format!("the file could not be fetched ({})", response.status().as_u16())));
        }
        at_most(response, most).await
    }

    pub async fn send_file(
        &self,
        place: &Place,
        name: &str,
        mime: &str,
        bytes: &[u8],
        silent: bool,
    ) -> Result<(), Trouble> {
        let mut fields = vec![("chat_id", place.chat.clone()), ("disable_notification", silent.to_string())];
        fields.extend(place.topic.map(|t| ("message_thread_id", t.to_string())));
        let send = async |method: &str, field: &str| {
            let (kind, body) = form(&fields, &[(field, name, mime, bytes)]);
            let request =
                || self.at(method).header("content-type", &kind).body(body.clone()).timeout(Duration::from_secs(300));
            self.surely(request).await.map(drop)
        };
        if matches!(mime, "image/png" | "image/jpeg" | "image/webp") && bytes.len() <= PICTURE {
            match send("sendPhoto", "photo").await {
                // A very long or a very wide one is only taken as a file.
                Err(Trouble::Refused(_)) => {}
                said => return said,
            }
        }
        send("sendDocument", "document").await
    }

    pub async fn open_topic(&self, chat: &str, name: &str) -> Result<Place, Trouble> {
        let mut body = to(&Place { chat: chat.into(), topic: None });
        body["name"] = topic_name(name).into();
        let said = self.surely(|| self.at("createForumTopic").json(&body)).await?;
        Ok(Place { chat: chat.into(), topic: said["message_thread_id"].as_i64() })
    }

    pub async fn name_topic(&self, place: &Place, name: &str) -> Result<(), Trouble> {
        let mut body = to(place);
        body["name"] = topic_name(name).into();
        self.surely(|| self.at("editForumTopic").json(&body)).await.map(drop)
    }
}

fn topic_name(name: &str) -> String {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
    if name.is_empty() { "New chat".into() } else { name }
}

fn to(place: &Place) -> Value {
    let mut out = json!({ "chat_id": place.chat.parse::<i64>().map_or(json!(place.chat), |n| json!(n)) });
    if let Some(topic) = place.topic {
        out["message_thread_id"] = topic.into();
    }
    out
}

/// A rich message. `doing`: what happens right now, which only an unfinished one may say.
fn written(blocks: &[Block], doing: &str) -> Value {
    let mut html = text::html(blocks);
    if !doing.is_empty() {
        html.push_str(&format!("<tg-thinking>{}</tg-thinking>", text::escaped(doing)));
    }
    let mut out = json!({ "html": html, "skip_entity_detection": true });
    if text::from_the_right(blocks) {
        out["is_rtl"] = true.into();
    }
    out
}

fn keyboard(buttons: &[Vec<Button>]) -> Value {
    let button = |b: &Button| {
        let mut out = json!({ "text": b.words, "callback_data": b.sends });
        match b.look {
            Look::Yes => out["style"] = "success".into(),
            Look::No => out["style"] = "danger".into(),
            Look::Plain => {}
        }
        out
    };
    let rows: Vec<Vec<Value>> = buttons.iter().map(|row| row.iter().map(button).collect()).collect();
    json!({ "inline_keyboard": rows })
}

// What comes -------------------------------------------------------------------------------------

fn person(from: &Value) -> Option<Person> {
    if from["is_bot"] == true {
        return None;
    }
    let name =
        [&from["first_name"], &from["last_name"]].iter().filter_map(|n| n.as_str()).collect::<Vec<_>>().join(" ");
    Some(Person { id: from["id"].as_i64()?.to_string(), name })
}

/// Only for a chat between the bot and one person. In a group, others would read along.
fn place(message: &Value) -> Option<Place> {
    let chat = &message["chat"];
    let alone = chat["type"] == "private";
    alone
        .then(|| Some(Place { chat: chat["id"].as_i64()?.to_string(), topic: message["message_thread_id"].as_i64() }))?
}

fn letter(update: &Value) -> Option<Letter> {
    let id = update["update_id"].as_i64()?;
    if let Some(press) = update.get("callback_query") {
        let message = &press["message"];
        let what = What::Pressed {
            button: press["data"].as_str()?.into(),
            message: message["message_id"].as_i64()?,
            press: press["id"].as_str()?.into(),
        };
        return Some(Letter { id, from: person(&press["from"])?, place: place(message)?, sent: 0, what });
    }
    if let Some(stop) = update.get("stopped_message_generation") {
        let place = place(stop)?;
        // A private chat has the number of the person.
        let from = Person { id: place.chat.clone(), name: String::new() };
        let draft = stop["draft_id"].as_i64().unwrap_or(0);
        return Some(Letter { id, from, place, sent: 0, what: What::Stopped { draft } });
    }
    let message = update.get("message")?;
    let what = if let Some(topic) = message.get("forum_topic_created") {
        let name = topic["name"].as_str().unwrap_or("").into();
        What::Topic { name, unnamed: topic["is_name_implicit"] == true }
    } else {
        let (words, files) = (words(message), files(message));
        if words.is_empty() && files.is_empty() {
            const NOT_READ: [&str; 9] =
                ["sticker", "contact", "location", "venue", "poll", "dice", "story", "checklist", "paid_media"];
            // Everything else only says that something about the chat has changed.
            NOT_READ.iter().any(|k| message.get(k).is_some()).then_some(What::Other)?
        } else {
            let group = message["media_group_id"].as_str().map(String::from);
            What::Words { text: answered(message, words), files, group, press: None }
        }
    };
    let sent = message["date"].as_i64().unwrap_or(0) * 1_000;
    Some(Letter { id, from: person(&message["from"])?, place: place(message)?, sent, what })
}

/// The words of a message, whatever kind of text it is.
fn words(message: &Value) -> String {
    let plain = message["text"].as_str().or(message["caption"].as_str());
    plain.map_or_else(|| said(&message["rich_message"], 0), String::from).trim().into()
}

/// The words in a rich message: it is a tree of blocks and texts.
fn said(value: &Value, depth: usize) -> String {
    let all = |v: &Vec<Value>, between: &str| {
        v.iter().map(|x| said(x, depth + 1)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(between)
    };
    match value {
        _ if depth > 40 => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(parts) => all(parts, ""),
        Value::Object(o) => {
            let lists = ["blocks", "items", "rows", "cells"].iter().filter_map(|k| o.get(*k)?.as_array());
            let lists = lists.map(|l| all(l, "\n"));
            let texts = ["summary", "text", "caption", "expression"]
                .iter()
                .filter_map(|k| o.get(*k))
                .map(|t| said(t, depth + 1));
            texts.chain(lists).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// With the words it answers to, if some were marked or an older message was chosen.
fn answered(message: &Value, words: String) -> String {
    let marked = message["quote"]["text"].as_str().map(String::from).filter(|q| !q.trim().is_empty());
    let before = marked.unwrap_or_else(|| self::words(&message["reply_to_message"]));
    crate::answering(&before, words)
}

fn files(message: &Value) -> Vec<File> {
    let number = message["message_id"].as_i64().unwrap_or(0);
    let mut out = Vec::new();
    let mut add = |file: &Value, name: String, mime: &str| {
        if let Some(id) = file["file_id"].as_str() {
            out.push(File {
                id: id.into(),
                name: file["file_name"].as_str().map_or(name, String::from),
                mime: file["mime_type"].as_str().unwrap_or(mime).into(),
                size: file["file_size"].as_u64().unwrap_or(0),
            });
        }
    };
    // The same picture in several sizes.
    let largest = message["photo"].as_array().into_iter().flatten().max_by_key(|p| p["width"].as_u64());
    if let Some(photo) = largest {
        add(photo, format!("picture-{number}.jpg"), "image/jpeg");
    }
    for (kind, name, mime) in [
        ("document", format!("file-{number}"), "application/octet-stream"),
        ("audio", format!("audio-{number}.mp3"), "audio/mpeg"),
        ("voice", format!("voice-{number}.ogg"), "audio/ogg"),
        ("video", format!("video-{number}.mp4"), "video/mp4"),
        ("video_note", format!("video-{number}.mp4"), "video/mp4"),
    ] {
        add(&message[kind], name, mime);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend;
    use crate::text::read;

    fn bot(there: &pretend::Telegram) -> Telegram {
        Telegram::new("test/1", &there.address, pretend::TELEGRAM).unwrap()
    }

    #[test]
    fn only_a_token_gets_into_the_address() {
        for bad in [
            "",
            "123",
            "123:short",
            "12345:AAAAAAAAAAAAAAAAAAAAAAAAA/../x",
            "12345:AAAAAAAAAAAAAAAAAAAAAAAAAA?a=b",
            "x:AAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ] {
            assert_eq!(Telegram::new("test/1", ADDRESS, bad).err(), Some(Trouble::Token), "{bad}");
        }
        assert!(Telegram::new("test/1", ADDRESS, "110201543:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw").is_ok());
    }

    #[tokio::test]
    async fn an_error_never_tells_the_token() {
        let nobody = Telegram::new("test/1", "http://127.0.0.1:9", pretend::TELEGRAM).unwrap();
        let e = nobody.me().await.unwrap_err();
        assert!(matches!(e, Trouble::Away(_)));
        assert!(!format!("{e} {e:?}").contains(&pretend::TELEGRAM[..12]), "{e:?}");
        let there = pretend::Telegram::start().await;
        let wrong = Telegram::new("test/1", &there.address, "123456:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB").unwrap();
        assert_eq!(wrong.me().await, Err(Trouble::Token));
    }

    #[tokio::test]
    async fn a_new_bot_is_made_ready() {
        let there = pretend::Telegram::start().await;
        let me = bot(&there).prepare(&[("new", "Start a new chat")], "My assistant").await.unwrap();
        assert_eq!((me.handle.as_str(), me.topics), ("tea_helper_bot", true));
        let set = &there.calls("setMySettings")[0];
        assert!(
            set["has_topics_enabled"] == true
                && set["can_join_groups"] == false
                && set["supports_guest_queries"] == false
        );
        assert_eq!(there.calls("setMyCommands")[0]["commands"][0]["command"], "new");
        assert_eq!(there.calls("setMyDescription").len(), 1);
        // A bot that has its own words keeps them.
        there.describe("Words of its owner");
        bot(&there).prepare(&[], "My assistant").await.unwrap();
        assert_eq!(there.calls("setMyDescription").len(), 1);
        // An older server knows nothing of the settings, and nothing else suffers from that.
        there.refuse("setMySettings", 400, "Bad Request: unknown", 1);
        there.topics(false);
        assert!(!bot(&there).prepare(&[], "").await.unwrap().topics);
    }

    #[tokio::test]
    async fn everything_that_can_come_is_understood() {
        let there = pretend::Telegram::start().await;
        let bot = bot(&there);
        there.says("Hello");
        there.comes(json!({ "text": "And this?", "message_thread_id": 7, "is_topic_message": true,
            "quote": { "text": "Green tea\nis best", "is_manual": true }, "reply_to_message": { "text": "all of it" } }));
        there.comes(json!({ "text": "Why?", "reply_to_message": { "rich_message": { "blocks": [
            { "type": "paragraph", "text": ["Because ", { "type": "bold", "text": "water" }, " boils."] },
            { "type": "list", "items": [{ "blocks": [{ "type": "paragraph", "text": "at 100" }] }] }
        ] } } }));
        there.comes(
            json!({ "photo": [{ "file_id": "small", "width": 90 }, { "file_id": "big", "width": 1280, "file_size": 9 }],
            "caption": "What is this?", "media_group_id": "g1" }),
        );
        there.comes(json!({ "document": { "file_id": "d", "file_name": "plan.pdf", "mime_type": "application/pdf", "file_size": 5 } }));
        there.comes(json!({ "sticker": { "file_id": "s" } }));
        there.comes(
            json!({ "forum_topic_created": { "name": "Tea", "is_name_implicit": true }, "message_thread_id": 8 }),
        );
        // These three are not for the app.
        there.comes(json!({ "forum_topic_edited": { "name": "Tea" } }));
        there.comes(json!({ "text": "in a group", "chat": { "id": -5, "type": "group" } }));
        there.comes(json!({ "text": "a bot", "from": { "id": 9, "is_bot": true } }));
        there.presses("yes:1", 44);
        there.stops(3);

        let (all, last) = bot.letters(None, 0).await.unwrap();
        assert!(all.iter().all(|l| l.from.id == "4711" && l.place.chat == "4711"));
        assert!(all[0].from.name == "Tea Drinker" && last == Some(all.last().unwrap().id));
        assert_eq!(all[1].sent - all[0].sent, 10_000);
        let texts: Vec<&str> = all
            .iter()
            .filter_map(|l| match &l.what {
                What::Words { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            [
                "Hello",
                "> Green tea\n> is best\n\nAnd this?",
                "> Because water boils.\n> at 100\n\nWhy?",
                "What is this?",
                ""
            ]
        );
        assert_eq!(all[1].place.topic, Some(7));
        let What::Words { files, group, .. } = &all[3].what else { panic!() };
        assert_eq!((files[0].id.as_str(), files[0].mime.as_str(), group.as_deref()), ("big", "image/jpeg", Some("g1")));
        let What::Words { files, .. } = &all[4].what else { panic!() };
        assert_eq!((files[0].name.as_str(), files[0].size), ("plan.pdf", 5));
        assert_eq!(all[5].what, What::Other);
        let topic = What::Topic { name: "Tea".into(), unnamed: true };
        assert_eq!((all[6].what.clone(), all[6].place.topic), (topic, Some(8)));
        assert!(matches!(&all[7].what, What::Pressed { button, message: 44, .. } if button == "yes:1"));
        assert_eq!(all[8].what, What::Stopped { draft: 3 });
        assert_eq!(all.len(), 9);

        // What was read does not come again, and something new comes at once.
        let from = last.map(|n| n + 1);
        assert_eq!(bot.letters(from, 0).await.unwrap(), (Vec::new(), None));
        let waiting = std::time::Instant::now();
        let (new, _) = tokio::join!(bot.letters(from, 20), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            there.says("Later");
        });
        assert!(new.unwrap().0.len() == 1 && waiting.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn a_message_goes_out_with_its_form_and_its_buttons() {
        let there = pretend::Telegram::start().await;
        let bot = bot(&there);
        let place: Place = "4711/7".parse().unwrap();
        let buttons = [vec![Button::new("Yes", "yes:1", Look::Yes), Button::new("No", "no:1", Look::No)]];
        let id = bot.send(&place, &read("**Hello** a & b"), &buttons, true).await.unwrap();
        let sent = &there.calls("sendRichMessage")[0];
        assert_eq!((&sent["chat_id"], &sent["message_thread_id"]), (&json!(4711), &json!(7)));
        assert_eq!(sent["rich_message"]["html"], "<p><b>Hello</b> a &amp; b</p>");
        assert!(sent["disable_notification"] == true && sent["rich_message"]["skip_entity_detection"] == true);
        assert_eq!(
            sent["reply_markup"]["inline_keyboard"][0][1],
            json!({ "text": "No", "callback_data": "no:1", "style": "danger" })
        );

        bot.edit(&place, id, &read("Done"), &[]).await.unwrap();
        assert_eq!(there.calls("editMessageText")[0]["reply_markup"], json!({ "inline_keyboard": [] }));
        there.refuse("editMessageText", 400, "Bad Request: message is not modified", 1);
        bot.edit(&place, id, &read("Done"), &[]).await.unwrap();

        bot.draft(&place, 5, read("So far"), "Reads <a file>").await.unwrap();
        let draft = &there.calls("sendRichMessageDraft")[0];
        assert_eq!(draft["rich_message"]["html"], "<p>So far</p><tg-thinking>Reads &lt;a file&gt;</tg-thinking>");
        assert!(draft["can_stop"] == true && draft["draft_id"] == 5);
        bot.pressed("p1", "Thank you").await.unwrap();

        assert_eq!(bot.open_topic("4711", "  A\nnew one ").await.unwrap().topic, Some(100));
        assert_eq!(there.calls("createForumTopic")[0]["name"], "A new one");
        bot.name_topic(&place, &"x".repeat(300)).await.unwrap();
        assert_eq!(there.calls("editForumTopic")[0]["name"].as_str().unwrap().len(), 120);
    }

    #[tokio::test]
    async fn an_answer_arrives_even_if_its_form_is_refused_or_too_many_came_at_once() {
        let there = pretend::Telegram::start().await;
        let bot = bot(&there);
        let place: Place = "4711".parse().unwrap();
        there.refuse("sendRichMessage", 400, "Bad Request: can't parse entities", 1);
        let long = format!("**Hello** {}", "tea ".repeat(1500));
        let buttons = [vec![Button::new("Yes", "yes:1", Look::Plain)]];
        bot.send(&place, &read(&long), &buttons, false).await.unwrap();
        let sent = there.calls("sendMessage");
        assert!(sent.len() == 2 && sent[0]["text"].as_str().unwrap().starts_with("Hello tea"));
        assert!(sent[0].get("reply_markup").is_none() && sent[1].get("reply_markup").is_some());

        there.refuse("sendRichMessage", 429, "Too Many Requests: retry after 1", 2);
        bot.send(&place, &read("Hello"), &[], false).await.unwrap();
        assert_eq!(there.calls("sendRichMessage").len(), 4);
        // A draft does not wait. The next one follows anyway.
        there.refuse("sendRichMessageDraft", 429, "Too Many Requests: retry after 1", 1);
        assert_eq!(bot.draft(&place, 1, Vec::new(), "x").await, Err(Trouble::Wait(1)));

        for (code, words, trouble) in [
            (403, "Forbidden: bot was blocked by the user", Trouble::Closed),
            (400, "Bad Request: message thread not found", Trouble::Closed),
            (409, "Conflict: terminated by other getUpdates request", Trouble::Elsewhere),
            (502, "Bad Gateway", Trouble::Away("it answered 502".into())),
        ] {
            there.refuse("sendRichMessage", code, words, 1);
            assert_eq!(bot.send(&place, &read("Hello"), &[], false).await, Err(trouble));
        }
    }

    #[tokio::test]
    async fn files_go_both_ways() {
        let there = pretend::Telegram::start().await;
        let bot = bot(&there);
        there.file("f1", b"0123456789");
        let file = |size| File { id: "f1".into(), size, ..File::default() };
        assert_eq!(bot.fetch(&file(10), 100).await.unwrap().unwrap(), b"0123456789");
        // Too large, whether it says so or not.
        assert_eq!(bot.fetch(&file(10), 9).await.unwrap(), None);
        assert_eq!(bot.fetch(&file(0), 9).await.unwrap(), None);
        assert!(bot.fetch(&File { id: "gone".into(), ..File::default() }, 9).await.is_err());

        let place: Place = "4711/7".parse().unwrap();
        bot.send_file(&place, "a.txt", "text/plain", b"tea", true).await.unwrap();
        let sent = there.calls("sendDocument")[0]["form"].as_str().unwrap().to_string();
        for part in [
            "name=\"chat_id\"\r\n\r\n4711",
            "name=\"message_thread_id\"\r\n\r\n7",
            "filename=\"a.txt\"",
            "\r\n\r\ntea\r\n",
        ] {
            assert!(sent.contains(part), "{part} in {sent}");
        }
        bot.send_file(&place, "a.png", "image/png", b"png", true).await.unwrap();
        assert_eq!((there.calls("sendPhoto").len(), there.calls("sendDocument").len()), (1, 1));
        there.refuse("sendPhoto", 400, "Bad Request: PHOTO_INVALID_DIMENSIONS", 1);
        bot.send_file(&place, "long.png", "image/png", b"png", true).await.unwrap();
        assert_eq!(there.calls("sendDocument").len(), 2);
    }
}
