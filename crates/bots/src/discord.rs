//! Discord's interface for apps, version 10: https://docs.discord.com/developers, read on 2026-12-25. New messages come
//! over a line that the app opens and keeps open, so nobody has to be able to reach this computer.

use crate::text::{self, Block};
use crate::{Button, File, Letter, Look, Person, Place, Trouble, What, answering, at_most, away, client, form, pieces};
use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Method, RequestBuilder, StatusCode, Url};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::{client::generate_key, derive_accept_key};
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig, frame::coding::CloseCode};
use tokio_util::sync::CancellationToken;

pub const ADDRESS: &str = "https://discord.com/api/v10";
/// Larger files are not taken from an app.
pub const SENDS: usize = 20 << 20;
/// What one message holds.
const PLAIN: usize = 2000;
/// Messages that a person writes to the app alone, with their words. No permission has to be asked for these.
const DIRECT_MESSAGES: u64 = 1 << 12;
/// No small pictures of the pages that a message names, and no sound.
const NO_PREVIEWS: u64 = 1 << 2;
const SILENT: u64 = 1 << 12;
const PATIENCE: Duration = Duration::from_secs(90);

pub struct Discord {
    client: Client,
    /// For the open line, which the newer kinds of HTTP do not know.
    line: Client,
    address: String,
    token: String,
    /// Until when a kind of request has to wait.
    turns: Mutex<HashMap<String, Instant>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Me {
    pub id: String,
    pub name: String,
    /// Who made the app at Discord.
    pub owner: Person,
    /// Everybody could invite it to a server of their own.
    pub public: bool,
}

/// A line that was open before. For a few minutes it can go on where it broke.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    address: String,
    id: String,
    last: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The line is open. `again`: it goes on, so nothing was missed.
    Open {
        again: bool,
    },
    Letter(Letter),
}

impl Discord {
    pub fn new(user_agent: &str, address: &str, token: &str) -> Result<Self, Trouble> {
        if !(20..300).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Trouble::Token);
        }
        let line = Client::builder()
            .user_agent(user_agent)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(address.starts_with("https://"))
            .connect_timeout(Duration::from_secs(15))
            .http1_only();
        Ok(Self {
            client: client(user_agent, address).build().map_err(away)?,
            line: line.build().map_err(away)?,
            address: address.trim_end_matches('/').into(),
            token: token.into(),
            turns: Mutex::default(),
        })
    }

    fn at(&self, method: Method, path: &str) -> RequestBuilder {
        let request = self.client.request(method, format!("{}{path}", self.address));
        request.header("authorization", format!("Bot {}", self.token))
    }

    /// `kind`: requests that share their turns.
    async fn once(&self, kind: &str, request: RequestBuilder) -> Result<Value, Trouble> {
        let turn = self.turns.lock().unwrap().get(kind).copied();
        if let Some(turn) = turn.filter(|t| *t > Instant::now()) {
            tokio::time::sleep_until(turn).await;
        }
        let response = request.send().await.map_err(away)?;
        let status = response.status();
        let told = |name: &str| response.headers().get(name)?.to_str().ok()?.parse::<f64>().ok();
        // It says when the last one of a turn was used. Whoever goes on asking is shut out for longer.
        if told("x-ratelimit-remaining") == Some(0.0)
            && let Some(s) = told("x-ratelimit-reset-after")
        {
            let turn = Instant::now() + Duration::from_secs_f64(s.clamp(0.0, 3600.0));
            self.turns.lock().unwrap().insert(kind.into(), turn);
        }
        let after = told("retry-after");
        if status == StatusCode::NO_CONTENT {
            return Ok(Value::Null);
        }
        let body = at_most(response, 8 << 20).await?.unwrap_or_default();
        let said: Value = serde_json::from_slice(&body).unwrap_or_default();
        if status.is_success() {
            return Ok(said);
        }
        let why = said["message"].as_str().unwrap_or("no reason given");
        Err(match (status.as_u16(), said["code"].as_u64().unwrap_or(0)) {
            (401, _) => Trouble::Token,
            (429, _) => Trouble::Wait(said["retry_after"].as_f64().or(after).unwrap_or(5.0).ceil() as u64),
            // The person does not take messages of this app, shares no server with it, or the chat is gone.
            (_, 10_003 | 50_001 | 50_007 | 50_278) => Trouble::Closed,
            (400..500, code) => Trouble::Refused(format!("{why} ({code})")),
            (code, _) => Trouble::Away(format!("it answered {code}")),
        })
    }

    /// The same, but it waits for its turn.
    async fn surely(&self, kind: &str, request: impl Fn() -> RequestBuilder) -> Result<Value, Trouble> {
        let end = Instant::now() + PATIENCE;
        loop {
            match self.once(kind, request()).await {
                Err(Trouble::Wait(s)) if Instant::now() + Duration::from_secs(s) < end => {
                    tokio::time::sleep(Duration::from_secs(s.max(1))).await;
                }
                said => return said,
            }
        }
    }

    pub async fn me(&self) -> Result<Me, Trouble> {
        let me = self.once("me", self.at(Method::GET, "/applications/@me")).await?;
        let owner = match me["team"]["owner_user_id"].as_str() {
            Some(id) => {
                let all = me["team"]["members"].as_array().into_iter().flatten();
                let user = all.map(|m| &m["user"]).find(|u| u["id"] == id).map(person).unwrap_or_default();
                Person { id: id.into(), ..user }
            }
            None => person(&me["owner"]),
        };
        Ok(Me {
            id: me["id"].as_str().unwrap_or("").into(),
            name: me["name"].as_str().unwrap_or("").into(),
            owner,
            public: me["bot_public"] == true,
        })
    }

    /// Tells Discord which commands there are, so that it offers them. `(name, what it does, what can follow)`
    pub async fn prepare(&self, me: &Me, commands: &[(&str, &str, Option<&str>)]) -> Result<(), Trouble> {
        const ALONE_WITH_THE_APP: u8 = 1;
        let command = |(name, does, more): &(&str, &str, Option<&str>)| {
            let options: Vec<Value> = more
                .iter()
                .map(|m| json!({ "type": 3, "name": "text", "description": m, "required": false }))
                .collect();
            json!({ "type": 1, "name": name, "description": does, "options": options, "contexts": [ALONE_WITH_THE_APP] })
        };
        let list: Vec<Value> = commands.iter().map(command).collect();
        let path = format!("/applications/{}/commands", me.id);
        self.surely("commands", || self.at(Method::PUT, &path).json(&list)).await.map(drop)
    }

    /// The chat with this person alone.
    pub async fn place_of(&self, person: &str) -> Result<Place, Trouble> {
        let body = json!({ "recipient_id": person });
        let said = self.surely("open", || self.at(Method::POST, "/users/@me/channels").json(&body)).await?;
        let chat = said["id"].as_str().ok_or(Trouble::Away("it did not open the chat".into()))?;
        Ok(Place { chat: chat.into(), topic: None })
    }

    /// Returns the number of the message.
    pub async fn send(
        &self,
        place: &Place,
        blocks: &[Block],
        buttons: &[Vec<Button>],
        silent: bool,
    ) -> Result<i64, Trouble> {
        let words = text::marked(blocks);
        let said = match words.encode_utf16().count() <= PLAIN {
            true => self.post(place, &words, buttons, silent).await,
            false => Err(Trouble::Refused("too long".into())),
        };
        // Whatever it does not like about the form, the words have to arrive.
        if let Err(Trouble::Refused(why)) = &said {
            tracing::warn!(why, "Discord refused a message, so it is sent without its form");
            let all = pieces(&text::marked(&[text::words(&text::plain(blocks))]), PLAIN);
            let mut last = 0;
            for (n, piece) in all.iter().enumerate() {
                let buttons = if n + 1 == all.len() { buttons } else { &[] };
                last = self.post(place, piece, buttons, silent).await?;
            }
            return Ok(last);
        }
        said
    }

    async fn post(&self, place: &Place, words: &str, buttons: &[Vec<Button>], silent: bool) -> Result<i64, Trouble> {
        let mut body = message(words, buttons, silent);
        // If the answer to this request gets lost, the second one makes no second message.
        let mut random = [0; 8];
        getrandom::fill(&mut random).expect("random numbers");
        body["nonce"] = u64::from_ne_bytes(random).to_string().into();
        body["enforce_nonce"] = true.into();
        let path = format!("/channels/{}/messages", place.chat);
        let said = self.surely("send", || self.at(Method::POST, &path).json(&body)).await?;
        number(&said["id"]).ok_or(Trouble::Away("it did not say which message it is".into()))
    }

    pub async fn edit(&self, place: &Place, id: i64, blocks: &[Block], buttons: &[Vec<Button>]) -> Result<(), Trouble> {
        let body = message(&text::marked(blocks), buttons, false);
        let path = format!("/channels/{}/messages/{id}", place.chat);
        self.surely("edit", || self.at(Method::PATCH, &path).json(&body)).await.map(drop)
    }

    pub async fn remove(&self, place: &Place, id: i64) -> Result<(), Trouble> {
        let path = format!("/channels/{}/messages/{id}", place.chat);
        self.surely("remove", || self.at(Method::DELETE, &path)).await.map(drop)
    }

    /// Says within its three seconds that a press arrived. What becomes of the message follows as a change of it.
    pub async fn pressed(&self, press: &str) -> Result<(), Trouble> {
        self.callback(press, &json!({ "type": 6 })).await
    }

    /// Answers a command where it was given.
    pub async fn reply(&self, press: &str, blocks: &[Block], buttons: &[Vec<Button>]) -> Result<(), Trouble> {
        self.callback(press, &json!({ "type": 4, "data": message(&text::marked(blocks), buttons, false) })).await
    }

    async fn callback(&self, press: &str, body: &Value) -> Result<(), Trouble> {
        let path = format!("/interactions/{press}/callback");
        self.once("press", self.at(Method::POST, &path).json(body)).await.map(drop)
    }

    /// None: it is larger than that.
    pub async fn fetch(&self, file: &File, most: usize) -> Result<Option<Vec<u8>>, Trouble> {
        if file.size > most as u64 {
            return Ok(None);
        }
        let url: Url = file.id.parse().map_err(|_| Trouble::Refused("the file has no address".into()))?;
        let known = matches!(url.host_str(), Some("cdn.discordapp.com" | "media.discordapp.net"));
        if !(known && url.scheme() == "https" || file.id.starts_with(&self.address)) {
            return Err(Trouble::Refused("the file is not at Discord".into()));
        }
        // Without the token: the address alone opens the file.
        let response = self.client.get(url).timeout(Duration::from_secs(180)).send().await.map_err(away)?;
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
        let mut body = message("", &[], silent);
        body["attachments"] = json!([{ "id": 0, "filename": name }]);
        let (kind, form) = form(&[("payload_json", body.to_string())], &[("files[0]", name, mime, bytes)]);
        let path = format!("/channels/{}/messages", place.chat);
        let request = || {
            let request = self.at(Method::POST, &path).header("content-type", &kind).body(form.clone());
            request.timeout(Duration::from_secs(300))
        };
        self.surely("send", request).await.map(drop)
    }

    /// What was written there after this message, oldest first.
    pub async fn missed(&self, place: &Place, after: i64) -> Result<Vec<Letter>, Trouble> {
        let path = format!("/channels/{}/messages?after={after}&limit=100", place.chat);
        let said = self.surely("read", || self.at(Method::GET, &path)).await?;
        Ok(said.as_array().into_iter().flatten().rev().filter_map(written).collect())
    }

    // The open line ------------------------------------------------------------------------------

    /// Opens the line and reads until it breaks or is stopped. Says why it broke. With a session it goes on where that
    /// one ended, and afterwards the session tells whether that is possible again.
    pub async fn listen(
        &self,
        session: &mut Option<Session>,
        hear: &mpsc::Sender<Heard>,
        stop: &CancellationToken,
    ) -> Result<(), Trouble> {
        let mut line = tokio::select! {
            _ = stop.cancelled() => return Ok(()),
            line = tokio::time::timeout(Duration::from_secs(40), self.open(session)) => {
                line.unwrap_or(Err(Trouble::Away("no answer in time".into())))?
            }
        };
        let hello = tokio::time::timeout(Duration::from_secs(20), line.next()).await;
        let hello = hello.map_err(|_| Trouble::Away("no answer in time".into()))?;
        let hello = event(hello, session)?.unwrap_or_default();
        let beat = hello["d"]["heartbeat_interval"].as_u64().filter(|_| hello["op"] == 10);
        let beat = Duration::from_millis(beat.ok_or(Trouble::Away("it did not say hello".into()))?.max(50));
        let mut random = [0];
        getrandom::fill(&mut random).expect("random numbers");
        let first = Instant::now() + beat.mul_f64(random[0] as f64 / 255.0);
        let mut beats = tokio::time::interval_at(first, beat);
        beats.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        let begin = match &*session {
            Some(s) => json!({ "op": 6, "d": { "token": self.token, "session_id": s.id, "seq": s.last } }),
            None => {
                let properties = json!({ "os": std::env::consts::OS, "browser": "app", "device": "app" });
                json!({ "op": 2, "d": { "token": self.token, "intents": DIRECT_MESSAGES, "properties": properties } })
            }
        };
        say(&mut line, &begin).await?;
        let mut last = session.as_ref().and_then(|s| s.last);
        let mut alive = true;
        loop {
            let came = tokio::select! {
                _ = stop.cancelled() => {
                    // Only so the bot is shown as away at once.
                    let bye = CloseFrame { code: CloseCode::Normal, reason: "".into() };
                    let _ = tokio::time::timeout(Duration::from_secs(2), line.close(Some(bye))).await;
                    *session = None;
                    return Ok(());
                }
                _ = beats.tick() => {
                    // Without its answer to the last beat the line is dead, even if nobody closed it.
                    if !std::mem::take(&mut alive) {
                        return Err(Trouble::Away("the line went dead".into()));
                    }
                    say(&mut line, &json!({ "op": 1, "d": last })).await?;
                    continue;
                }
                came = line.next() => came,
            };
            let Some(mut came) = event(came, session)? else { continue };
            match came["op"].as_u64() {
                Some(0) => {
                    last = came["s"].as_u64().or(last);
                    if let Some(s) = session.as_mut() {
                        s.last = last;
                    }
                    let kind = came["t"].as_str().unwrap_or("").to_string();
                    let data = came["d"].take();
                    let heard = match kind.as_str() {
                        "READY" => {
                            *session = data["session_id"]
                                .as_str()
                                .zip(data["resume_gateway_url"].as_str())
                                .map(|(id, a)| Session { address: a.into(), id: id.into(), last });
                            Some(Heard::Open { again: false })
                        }
                        "RESUMED" => Some(Heard::Open { again: true }),
                        "MESSAGE_CREATE" => written(&data).map(Heard::Letter),
                        "INTERACTION_CREATE" => chosen(&data).map(Heard::Letter),
                        _ => None,
                    };
                    if let Some(heard) = heard
                        && hear.send(heard).await.is_err()
                    {
                        return Ok(());
                    }
                }
                Some(1) => say(&mut line, &json!({ "op": 1, "d": last })).await?,
                Some(7) => return Err(Trouble::Away("it wants a new line".into())),
                Some(9) => {
                    if came["d"] != true {
                        *session = None;
                    }
                    return Err(Trouble::Away("the line has to be opened again".into()));
                }
                Some(11) => alive = true,
                _ => {}
            }
        }
    }

    async fn open(&self, session: &Option<Session>) -> Result<Line, Trouble> {
        let address = match session {
            Some(s) => s.address.clone(),
            None => {
                let said = self.once("line", self.at(Method::GET, "/gateway/bot")).await?;
                // So many lines may be opened in a day. After the last one Discord would take the token away.
                let limit = &said["session_start_limit"];
                if limit["remaining"].as_u64().is_some_and(|n| n <= 5) {
                    return Err(Trouble::Wait(limit["reset_after"].as_u64().unwrap_or(3_600_000) / 1000 + 1));
                }
                said["url"].as_str().unwrap_or("").to_string()
            }
        };
        let mut url: Url = address.parse().map_err(|_| Trouble::Away("it named no address".into()))?;
        // The token is said there, so it has to be Discord, and nobody on the way may read it.
        let host = url.host_str().unwrap_or("").to_string();
        let real = ["discord.gg", "discord.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")));
        let trial = !self.address.starts_with("https://");
        if !(real && url.scheme() == "wss" || trial && url.scheme() == "ws") {
            return Err(Trouble::Away(format!("it named an address that is not its own: {host}")));
        }
        let scheme = if url.scheme() == "wss" { "https" } else { "http" };
        url =
            address.replacen(&format!("{}://", url.scheme()), &format!("{scheme}://"), 1).parse().expect("an address");
        url.set_query(Some("v=10&encoding=json"));
        let key = generate_key();
        let request = self.line.get(url).header("connection", "Upgrade").header("upgrade", "websocket");
        let request = request.header("sec-websocket-version", "13").header("sec-websocket-key", &key);
        let response = request.send().await.map_err(away)?;
        let right =
            response.headers().get("sec-websocket-accept").is_some_and(|a| a == &derive_accept_key(key.as_bytes()));
        if response.status() != StatusCode::SWITCHING_PROTOCOLS || !right {
            return Err(Trouble::Away(format!("it did not open the line ({})", response.status().as_u16())));
        }
        let config = WebSocketConfig::default().max_message_size(Some(16 << 20)).max_frame_size(Some(16 << 20));
        Ok(WebSocketStream::from_raw_socket(response.upgrade().await.map_err(away)?, Role::Client, Some(config)).await)
    }
}

type Line = WebSocketStream<reqwest::Upgraded>;
type Came = Option<Result<Message, tokio_tungstenite::tungstenite::Error>>;

async fn say(line: &mut Line, what: &Value) -> Result<(), Trouble> {
    line.send(Message::text(what.to_string())).await.map_err(|e| Trouble::Away(e.to_string()))
}

/// One event of the line. None: only a sign of life.
fn event(came: Came, session: &mut Option<Session>) -> Result<Option<Value>, Trouble> {
    match came {
        None => Err(Trouble::Away("the line broke".into())),
        Some(Err(e)) => Err(Trouble::Away(e.to_string())),
        Some(Ok(Message::Text(text))) => Ok(serde_json::from_str(&text).ok()),
        Some(Ok(Message::Close(why))) => {
            let code = why.as_ref().map_or(0, |w| u16::from(w.code));
            let why = why.map(|w| w.reason.to_string()).unwrap_or_default();
            Err(match code {
                4004 => Trouble::Token,
                // With these it would be the same every time.
                4010..=4014 => Trouble::Refused(format!("{why} ({code})")),
                code => {
                    if matches!(code, 1000 | 1001 | 4007 | 4009) {
                        *session = None;
                    }
                    Trouble::Away(format!("the line was closed ({code})"))
                }
            })
        }
        Some(Ok(_)) => Ok(None),
    }
}

fn message(words: &str, buttons: &[Vec<Button>], silent: bool) -> Value {
    let button = |b: &Button| {
        let style = match b.look {
            Look::Yes => 3,
            Look::No => 4,
            Look::Plain => 2,
        };
        let words: String = b.words.chars().take(80).collect();
        json!({ "type": 2, "style": style, "label": words, "custom_id": b.sends })
    };
    let row = |row: &Vec<Button>| json!({ "type": 1, "components": row.iter().map(button).collect::<Vec<_>>() });
    json!({
        "content": words,
        "components": buttons.iter().map(row).collect::<Vec<_>>(),
        "flags": if silent { NO_PREVIEWS | SILENT } else { NO_PREVIEWS },
        // Whatever stands in the words, nobody is called by them.
        "allowed_mentions": { "parse": [] },
    })
}

// What comes -------------------------------------------------------------------------------------

/// Numbers are written as texts here.
fn number(value: &Value) -> Option<i64> {
    value.as_str()?.parse().ok()
}

/// Every number at Discord begins with the time it was given out: milliseconds since the start of 2015.
const BEGAN: i64 = 1_420_070_400_000;

/// When something with this number was made.
pub fn time_of(number: i64) -> i64 {
    (number >> 22) + BEGAN
}

/// The first number of this moment.
pub fn number_at(time: i64) -> i64 {
    (time - BEGAN).max(0) << 22
}

fn person(user: &Value) -> Person {
    let name = user["global_name"].as_str().or(user["username"].as_str()).unwrap_or("");
    Person { id: user["id"].as_str().unwrap_or("").into(), name: name.into() }
}

/// Only what was written in a chat with the app alone.
fn alone(data: &Value) -> bool {
    data.get("guild_id").is_none_or(Value::is_null) && data["channel_type"].as_u64().is_none_or(|t| t == 1)
}

fn written(data: &Value) -> Option<Letter> {
    let from = person(&data["author"]);
    // An ordinary message, or one that answers to another. The rest is about the chat itself.
    let ordinary = matches!(data["type"].as_u64(), None | Some(0 | 19));
    if !alone(data) || !ordinary || data["author"]["bot"] == true || from.id.is_empty() {
        return None;
    }
    // One that was passed on has its words inside.
    let inside = &data["message_snapshots"][0]["message"];
    let part =
        |name: &str| if data[name].as_array().is_some_and(|a| !a.is_empty()) { &data[name] } else { &inside[name] };
    let own = data["content"].as_str().unwrap_or("").trim();
    let words = if own.is_empty() { inside["content"].as_str().unwrap_or("").trim() } else { own };
    let file = |a: &Value| {
        let mime = a["content_type"].as_str().unwrap_or("application/octet-stream");
        Some(File {
            id: a["url"].as_str()?.into(),
            name: a["filename"].as_str().unwrap_or("file").into(),
            mime: mime.split(';').next().unwrap_or(mime).trim().into(),
            size: a["size"].as_u64().unwrap_or(0),
        })
    };
    let files: Vec<File> = part("attachments").as_array().into_iter().flatten().filter_map(file).collect();
    let what = if words.is_empty() && files.is_empty() {
        What::Other
    } else {
        let before = data["referenced_message"]["content"].as_str().unwrap_or("");
        What::Words { text: answering(before, words.into()), files, group: None, press: None }
    };
    let place = Place { chat: data["channel_id"].as_str()?.into(), topic: None };
    let id = number(&data["id"])?;
    Some(Letter { id, from, place, sent: time_of(id), what })
}

/// A command from the list, or a button.
fn chosen(data: &Value) -> Option<Letter> {
    if !alone(data) {
        return None;
    }
    let press = format!("{}/{}", data["id"].as_str()?, data["token"].as_str()?);
    let what = match data["type"].as_u64()? {
        2 => {
            let name = data["data"]["name"].as_str()?;
            let more = data["data"]["options"].as_array().into_iter().flatten().filter_map(|o| o["value"].as_str());
            let text = std::iter::once(format!("/{name}")).chain(more.map(String::from)).collect::<Vec<_>>().join(" ");
            What::Words { text, files: Vec::new(), group: None, press: Some(press) }
        }
        3 => What::Pressed {
            button: data["data"]["custom_id"].as_str()?.into(),
            message: number(&data["message"]["id"])?,
            press,
        },
        _ => return None,
    };
    let place = Place { chat: data["channel_id"].as_str()?.into(), topic: None };
    let id = number(&data["id"])?;
    Some(Letter { id, from: person(&data["user"]), place, sent: time_of(id), what })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend;
    use crate::text::read;

    fn bot(there: &pretend::Discord) -> Discord {
        Discord::new("DiscordBot (https://app.example, 1)", &there.address, pretend::DISCORD).unwrap()
    }

    /// Reads in the background, as the engine does, and hands over what comes.
    async fn reading(
        there: &pretend::Discord,
    ) -> (mpsc::Receiver<Heard>, CancellationToken, tokio::task::JoinHandle<Vec<Trouble>>) {
        let (tx, rx) = mpsc::channel(50);
        let stop = CancellationToken::new();
        let (bot, ended) = (bot(there), stop.clone());
        let task = tokio::spawn(async move {
            let (mut session, mut why) = (None, Vec::new());
            while !ended.is_cancelled() && why.len() < 20 {
                match bot.listen(&mut session, &tx, &ended).await {
                    Ok(()) => break,
                    Err(t) => why.push(t),
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            why
        });
        (rx, stop, task)
    }

    async fn next(rx: &mut mpsc::Receiver<Heard>) -> Heard {
        tokio::time::timeout(Duration::from_secs(20), rx.recv()).await.expect("nothing came").expect("it has stopped")
    }

    async fn letter(rx: &mut mpsc::Receiver<Heard>) -> Letter {
        match next(rx).await {
            Heard::Letter(l) => l,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn who_owns_the_app_is_known_and_its_commands_are_told() {
        let there = pretend::Discord::start().await;
        let bot = bot(&there);
        let me = bot.me().await.unwrap();
        assert_eq!(
            (me.name.as_str(), me.owner.id.as_str(), me.owner.name.as_str(), me.public),
            ("Tea Helper", "4711", "Tea Drinker", true)
        );
        bot.prepare(&me, &[("new", "Start a new chat", Some("How it begins")), ("stop", "Stop", None)]).await.unwrap();
        let list = &there.calls("PUT /applications/777/commands")[0];
        assert_eq!(
            (&list[0]["name"], &list[0]["contexts"], &list[0]["options"][0]["name"]),
            (&json!("new"), &json!([1]), &json!("text"))
        );
        assert_eq!(list[1]["options"], json!([]));
        // This one is explained in Discord's documentation.
        assert_eq!(time_of(175_928_847_299_117_063), 1_462_015_105_796);
        assert_eq!(time_of(number_at(1_462_015_105_796)), 1_462_015_105_796);
        // An app that belongs to a team: its owner counts, not the team.
        there.team(true);
        assert_eq!(bot.me().await.unwrap().owner, Person { id: "4711".into(), name: "Tea Drinker".into() });
        assert_eq!(bot.place_of("4711").await.unwrap().chat, "8800");

        let wrong = Discord::new("test/1", &there.address, "a.wrong.token.that.is.long.enough").unwrap();
        assert_eq!(wrong.me().await, Err(Trouble::Token));
        assert_eq!(Discord::new("test/1", ADDRESS, "two words in the token, or more").err(), Some(Trouble::Token));
    }

    #[tokio::test]
    async fn everything_that_can_come_is_understood() {
        let there = pretend::Discord::start().await;
        let (mut rx, stop, task) = reading(&there).await;
        assert_eq!(next(&mut rx).await, Heard::Open { again: false });
        let begun = &there.calls("line 2")[0];
        assert!(begun["d"]["intents"] == 4096 && begun["d"]["token"] == pretend::DISCORD);

        there.says("Hello");
        there.comes(
            json!({ "content": "Why?", "type": 19, "referenced_message": { "content": "Because water boils." } }),
        );
        there.comes(json!({ "content": "", "message_snapshots": [{ "message": { "content": "Passed on" } }] }));
        there.comes(json!({ "content": "", "attachments": [{ "id": "1", "filename": "a.txt", "content_type": "text/plain; charset=utf-8", "size": 3, "url": "https://cdn.discordapp.com/a.txt" }] }));
        there.comes(json!({ "content": "", "sticker_items": [{ "id": "1" }] }));
        // These are not for the app: a server, another bot, a note about the chat.
        there.comes(json!({ "content": "in a server", "guild_id": "5", "channel_type": 0 }));
        there.comes(json!({ "content": "a bot", "author": { "id": "9", "bot": true } }));
        there.comes(json!({ "content": "", "type": 6 }));
        there.command("new", Some("About tea"));
        there.presses("yes:1", 44);

        let first = letter(&mut rx).await;
        assert_eq!(
            (first.from.id.as_str(), first.from.name.as_str(), first.place.chat.as_str()),
            ("4711", "Tea Drinker", "8800")
        );
        let mut texts = vec![first];
        for _ in 0..6 {
            texts.push(letter(&mut rx).await);
        }
        let text = |n: usize| match &texts[n].what {
            What::Words { text, .. } => text.as_str(),
            other => panic!("{other:?}"),
        };
        assert_eq!([text(0), text(1), text(2), text(3)], ["Hello", "> Because water boils.\n\nWhy?", "Passed on", ""]);
        let What::Words { files, .. } = &texts[3].what else { panic!() };
        assert_eq!((files[0].name.as_str(), files[0].mime.as_str(), files[0].size), ("a.txt", "text/plain", 3));
        assert_eq!(texts[4].what, What::Other);
        assert!(
            matches!(&texts[5].what, What::Words { text, press: Some(p), .. } if text == "/new About tea" && p.contains('/'))
        );
        assert!(matches!(&texts[6].what, What::Pressed { button, message: 44, .. } if button == "yes:1"));
        assert!(rx.try_recv().is_err());

        // It says goodbye, so that nobody writes to a bot that only seems to be there.
        stop.cancel();
        assert!(task.await.unwrap().is_empty());
        assert_eq!(there.until("line closed", 1).await[0], 1000);
    }

    #[tokio::test]
    async fn a_line_that_breaks_goes_on_where_it_was() {
        let there = pretend::Discord::start().await;
        let (mut rx, stop, task) = reading(&there).await;
        assert_eq!(next(&mut rx).await, Heard::Open { again: false });
        there.says("One");
        letter(&mut rx).await;
        // It breaks, and something is said before it is open again.
        there.break_line(None);
        there.says("Two");
        let mut heard = [next(&mut rx).await, next(&mut rx).await];
        heard.sort_by_key(|h| matches!(h, Heard::Open { .. }));
        assert!(matches!(&heard[0], Heard::Letter(Letter { what: What::Words { text, .. }, .. }) if text == "Two"));
        assert_eq!(heard[1], Heard::Open { again: true });
        let on = &there.calls("line 6")[0]["d"];
        assert!(on["session_id"] == "session-1" && on["seq"].as_u64().unwrap() >= 2);

        // Too late to go on: a new one begins.
        there.forget();
        there.break_line(Some(4000));
        assert_eq!(next(&mut rx).await, Heard::Open { again: false });
        there.says("Three");
        letter(&mut rx).await;
        // Discord may ask for a new line, or for a beat at once.
        there.sends(json!({ "op": 1, "d": null }));
        there.sends(json!({ "op": 7, "d": null }));
        assert_eq!(next(&mut rx).await, Heard::Open { again: true });
        assert!(!there.calls("line 1").is_empty());
        stop.cancel();
        assert_eq!(task.await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn a_dead_line_is_noticed_and_a_hopeless_one_is_not_opened_again() {
        let there = pretend::Discord::start().await;
        there.beat(80);
        there.deaf(true);
        let (mut rx, stop, task) = reading(&there).await;
        assert_eq!(next(&mut rx).await, Heard::Open { again: false });
        // No answer to the first beat, so it is opened anew.
        assert_eq!(next(&mut rx).await, Heard::Open { again: true });
        stop.cancel();
        assert_eq!(task.await.unwrap()[0], Trouble::Away("the line went dead".into()));

        for (code, trouble) in [(4004, Trouble::Token), (4014, Trouble::Refused("why it was (4014)".into()))] {
            let there = pretend::Discord::start().await;
            let (tx, mut rx) = mpsc::channel(5);
            let (bot, mut session) = (bot(&there), None);
            let stop = CancellationToken::new();
            let (why, _) = tokio::join!(bot.listen(&mut session, &tx, &stop), async {
                next(&mut rx).await;
                there.break_line(Some(code));
            });
            assert_eq!(why, Err(trouble));
        }
        // Nearly all lines of the day are used up.
        let there = pretend::Discord::start().await;
        there.lines_left(3);
        let (tx, _rx) = mpsc::channel(5);
        let why = bot(&there).listen(&mut None, &tx, &CancellationToken::new()).await;
        assert_eq!(why, Err(Trouble::Wait(14_401)));
    }

    #[tokio::test]
    async fn the_token_is_only_said_to_discord() {
        let real = Discord::new("test/1", "https://127.0.0.1:9", pretend::DISCORD).unwrap();
        for bad in [
            "wss://discord.gg.evil.example/",
            "wss://evildiscord.gg/",
            "ws://gateway.discord.gg/",
            "https://gateway.discord.gg/",
        ] {
            let session = Some(Session { address: bad.into(), id: "1".into(), last: None });
            let Err(Trouble::Away(why)) = real.open(&session).await else { panic!("{bad}") };
            assert!(why.contains("not its own"), "{bad}: {why}");
        }
        let there = pretend::Discord::start().await;
        let file = |id: &str| File { id: id.into(), ..File::default() };
        assert!(matches!(bot(&there).fetch(&file("https://evil.example/a"), 99).await, Err(Trouble::Refused(_))));
        assert!(matches!(bot(&there).fetch(&file("http://cdn.discordapp.com/a"), 99).await, Err(Trouble::Refused(_))));
        // A file is fetched without it.
        there.file("a.txt", b"0123456789");
        let bot = bot(&there);
        let file = |size| File { id: format!("{}/files/a.txt", there.address), size, ..File::default() };
        assert_eq!(bot.fetch(&file(10), 100).await.unwrap().unwrap(), b"0123456789");
        assert_eq!((bot.fetch(&file(10), 9).await.unwrap(), bot.fetch(&file(0), 9).await.unwrap()), (None, None));
    }

    #[tokio::test]
    async fn a_message_goes_out_with_its_form_and_its_buttons() {
        let there = pretend::Discord::start().await;
        let bot = bot(&there);
        let place: Place = "8800".parse().unwrap();
        let buttons = [vec![Button::new("Yes", "yes:1", Look::Yes), Button::new("No", "no:1", Look::No)]];
        let id = bot.send(&place, &read("**Hello** @everyone"), &buttons, true).await.unwrap();
        let sent = &there.calls("POST /channels/8800/messages")[0];
        assert_eq!((&sent["content"], &sent["flags"]), (&json!("**Hello** @everyone"), &json!(4100)));
        assert_eq!(sent["allowed_mentions"], json!({ "parse": [] }));
        assert_eq!(
            sent["components"][0]["components"][1],
            json!({ "type": 2, "style": 4, "label": "No", "custom_id": "no:1" })
        );
        assert!(sent["enforce_nonce"] == true && sent["nonce"].as_str().unwrap().len() <= 25);

        bot.edit(&place, id, &read("Done"), &[]).await.unwrap();
        assert_eq!(there.calls(&format!("PATCH /channels/8800/messages/{id}"))[0]["components"], json!([]));
        bot.remove(&place, id).await.unwrap();
        bot.pressed("1/abc").await.unwrap();
        bot.reply("1/abc", &read("A new chat"), &[]).await.unwrap();
        let said = there.calls("POST /interactions/1/abc/callback");
        assert_eq!(
            (&said[0]["type"], &said[1]["type"], &said[1]["data"]["content"]),
            (&json!(6), &json!(4), &json!("A new chat"))
        );

        bot.send_file(&place, "a.txt", "text/plain", b"tea", true).await.unwrap();
        let sent = there.calls("POST /channels/8800/messages")[1]["form"].as_str().unwrap().to_string();
        for part in [
            "name=\"payload_json\"",
            "\"filename\":\"a.txt\"",
            "name=\"files[0]\"; filename=\"a.txt\"",
            "\r\n\r\ntea\r\n",
        ] {
            assert!(sent.contains(part), "{part} in {sent}");
        }
    }

    #[tokio::test]
    async fn an_answer_arrives_even_if_its_form_is_refused_or_too_many_came_at_once() {
        let there = pretend::Discord::start().await;
        let bot = bot(&there);
        let place: Place = "8800".parse().unwrap();
        let to = "POST /channels/8800/messages";
        there.refuse(to, 400, 50_035, "Invalid Form Body", 1);
        bot.send(&place, &read("**Hello** <@1>"), &[], false).await.unwrap();
        assert_eq!(there.calls(to)[1]["content"], "Hello \\<@1>");
        // Too long for one, because somebody did not split it.
        bot.send(&place, &read(&"tea ".repeat(900)), &[], false).await.unwrap();
        assert_eq!(there.calls(to).len(), 4);

        there.refuse(to, 429, 0, "You are being rate limited.", 1);
        bot.send(&place, &read("Hello"), &[], false).await.unwrap();
        let sent = there.calls(to);
        // The same one again, not another one.
        assert_eq!((sent.len(), &sent[4]["nonce"]), (6, &sent[5]["nonce"]));

        // It keeps to the turns that Discord announces, before it is told to.
        there.turns(1, 0.4);
        let started = Instant::now();
        for _ in 0..3 {
            bot.send(&place, &read("Hello"), &[], false).await.unwrap();
        }
        assert!(started.elapsed() >= Duration::from_millis(780), "{:?}", started.elapsed());

        for (status, code, trouble) in [
            (403, 50_278, Trouble::Closed),
            (404, 10_003, Trouble::Closed),
            (500, 0, Trouble::Away("it answered 500".into())),
        ] {
            there.refuse(to, status, code, "no", 1);
            assert_eq!(bot.send(&place, &read("Hello"), &[], false).await, Err(trouble));
        }
    }

    #[tokio::test]
    async fn what_was_written_while_the_app_was_closed_is_read() {
        let there = pretend::Discord::start().await;
        let first = there.says("One");
        there.says("Two");
        there.says("Three");
        let missed = bot(&there).missed(&"8800".parse().unwrap(), first).await.unwrap();
        let texts: Vec<String> = missed.iter().map(|l| format!("{:?}", l.what)).collect();
        assert!(texts.len() == 2 && texts[0].contains("Two") && texts[1].contains("Three"), "{texts:?}");
    }
}
