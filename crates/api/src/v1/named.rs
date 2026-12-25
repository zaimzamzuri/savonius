//! Conversations under a name that a program gives them. The two older formats carry the whole conversation in every
//! request and know nothing else, so the name comes in a header. With it, a program only sends what is new.

use super::{No, Read, name_results};
use crate::answers::{Kept, Mark};
use crate::app::{App, held};
use crate::keys::Key;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use domain::chat::{ChatRequest, Message, Part, Role};
use serde_json::{Value, json};
use std::ops::Range;
use std::sync::Arc;

pub const NAME: &str = "X-Conversation-ID";
const EXPECTED: &str = "X-Expected-Revision";
const MODE: &str = "X-Conversation-Mode";
pub const HEADERS: [&str; 3] = [NAME, EXPECTED, MODE];
const REVISION: HeaderName = HeaderName::from_static("x-conversation-revision");
/// So long may a name be.
const LONGEST: usize = 200;

/// A conversation that a request goes on with, until its answer is there.
pub struct Named {
    name: String,
    /// How many answers it has so far.
    revision: i64,
    _alone: Alone,
}

/// Of two requests that go on from the same place, each would miss what the other one adds.
struct Alone {
    app: Arc<App>,
    place: String,
}

impl Drop for Alone {
    fn drop(&mut self) {
        held(&self.app.talking).remove(&self.place);
    }
}

fn alone(app: &Arc<App>, key: &Key, name: &str) -> Read<Alone> {
    let place = [&key.id, key.scopes.project_id.as_deref().unwrap_or_default(), name].join("\n");
    if held(&app.talking).insert(place.clone()) {
        return Ok(Alone { app: app.clone(), place });
    }
    let why = format!("Another request goes on with the conversation \"{name}\" right now. Wait for its answer.");
    Err(No { wait: Some(1), ..conflict(why) }.at(NAME))
}

fn conflict(why: String) -> No {
    No::new(StatusCode::CONFLICT, "conversation_conflict", why)
}

impl Named {
    /// The answer becomes the next step. Without it, a program would go on from something that is not there.
    pub fn add(&self, app: &App, key: &Key, answer: &Kept, mark: Option<&Mark>) -> Read<()> {
        if app.answers.add(key, &self.name, self.revision, answer, mark)? {
            return Ok(());
        }
        let why = "was deleted in the app while the answer was being written. Send all of it again.";
        Err(conflict(format!("The conversation \"{}\" {why}", self.name)).at(NAME))
    }
}

/// What the program names the next time. In a stream the number holds as soon as the answer has ended well.
pub struct Tell {
    name: String,
    revision: i64,
}

impl Tell {
    pub fn to(self, response: &mut Response) {
        if let (true, Ok(name)) = (response.status().is_success(), HeaderValue::from_str(&self.name)) {
            response.headers_mut().insert(NAME, name);
            response.headers_mut().insert(REVISION, self.revision.into());
        }
    }
    /// For an answer that is there already. The request gets back what it had in front of it then.
    pub fn of(
        app: &App,
        key: &Key,
        headers: &HeaderMap,
        answer: &Kept,
        request: &mut ChatRequest,
    ) -> Read<Option<Self>> {
        let Some(name) = header(headers, NAME)? else { return Ok(None) };
        let Ok(mut past) = app.answers.past(key, &answer.id)? else { return Ok(None) };
        if let Some(last) = past.last_mut() {
            last.answer = None;
        }
        let (rules, said) = standing(&past);
        request.messages = [rules, said].concat();
        Ok(Some(Self { name: name.into(), revision: past.len() as i64 }))
    }
}

impl From<&Named> for Tell {
    fn from(n: &Named) -> Self {
        Self { name: n.name.clone(), revision: n.revision + 1 }
    }
}

/// How a request goes on with a conversation.
pub struct GoesOn {
    pub named: Named,
    /// The answer before this request, and which messages lead up to it.
    pub after: Option<(Kept, Range<usize>)>,
    /// What is new, and how many of these messages are rules that hold from now on.
    pub asked: Vec<Message>,
    pub about: Value,
}

pub fn header<'a>(headers: &'a HeaderMap, name: &str) -> Read<Option<&'a str>> {
    let Some(value) = headers.get(name) else { return Ok(None) };
    let text = value.to_str().map_err(|_| No::wrong(format!("{name} has to be plain letters.")).at(name))?;
    Ok(Some(text.trim()))
}

/// The conversation as it stands: the rules that hold, and everything that was said.
fn standing(past: &[Kept]) -> (Vec<Message>, Vec<Message>) {
    let (mut rules, mut said) = (vec![], vec![]);
    for k in past {
        let changed = k.about["rules"].as_u64().map(|n| (n as usize).min(k.asked.len()));
        if let Some(n) = changed {
            rules = k.asked[..n].to_vec();
        }
        said.extend(k.asked[changed.unwrap_or(0)..].iter().chain(k.spoken()).cloned());
    }
    (rules, said)
}

/// Whether two messages say the same. Libraries write spaces and the arguments of a call in their own way.
fn same(a: &Message, b: &Message) -> bool {
    let read = |text: &str| serde_json::from_str(text).unwrap_or_else(|_| Value::from(text));
    let calls = |m: &Message| -> Vec<_> {
        m.tool_calls.iter().map(|c| (c.id.clone(), c.name.clone(), read(&c.arguments))).collect()
    };
    let files =
        |m: &Message| -> Vec<Part> { m.parts.iter().filter(|p| !matches!(p, Part::Text { .. })).cloned().collect() };
    (a.role, a.text().trim(), &a.tool_call_id) == (b.role, b.text().trim(), &b.tool_call_id)
        && calls(a) == calls(b)
        && files(a) == files(b)
}

fn alike(a: &[Message], b: &[Message]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
}

/// Puts what is kept before what is new, if the request names a conversation. All of it is in the request afterwards.
pub fn go_on(app: &Arc<App>, key: &Key, headers: &HeaderMap, request: &mut ChatRequest) -> Read<Option<GoesOn>> {
    let (name, expected, mode) = (header(headers, NAME)?, header(headers, EXPECTED)?, header(headers, MODE)?);
    let Some(name) = name else {
        return match expected.or(mode) {
            Some(_) => Err(No::wrong(format!("Which conversation? Its name comes in {NAME}.")).at(NAME)),
            None => Ok(None),
        };
    };
    if name.is_empty() || name.len() > LONGEST {
        return Err(No::wrong(format!("{NAME} is a name of 1 to {LONGEST} letters.")).at(NAME));
    }
    let whole = match mode {
        None | Some("append") => false,
        Some("full") => true,
        Some(_) => return Err(No::wrong(format!("{MODE} is \"append\" or \"full\".")).at(MODE)),
    };
    let number =
        |n: &str| n.parse::<u32>().map_err(|_| No::wrong(format!("{EXPECTED} is a whole number.")).at(EXPECTED));
    let expected = expected.map(number).transpose()?.map(i64::from);

    let _alone = alone(app, key, name)?;
    let there = app.answers.thread(key, name)?;
    let revision = there.as_ref().map_or(0, |t| t.revision);
    match expected {
        Some(1..) if there.is_none() => {
            let why = format!("No conversation \"{name}\" is kept for this key. Send all of it, with {EXPECTED}: 0.");
            return Err(No::new(StatusCode::NOT_FOUND, "conversation_not_found", why).at(NAME));
        }
        Some(n) if n != revision => {
            let why = format!("The conversation \"{name}\" has the revision {revision}, and not {n}.");
            return Err(conflict(why).at(EXPECTED));
        }
        _ => {}
    }
    let past = match &there {
        Some(t) => app.answers.past(key, &t.head)?,
        None => Ok(vec![]),
    };
    let past = past.map_err(|_| {
        conflict(format!("A part of the conversation \"{name}\" was deleted in the app. Begin another one.")).at(NAME)
    })?;
    let (old, said) = standing(&past);

    // Who declined to answer has said nothing, and nothing is kept of that.
    let says = |m: &Message| !m.parts.is_empty() || !m.tool_calls.is_empty() || m.role == Role::Tool;
    let mut rules: Vec<Message> = std::mem::take(&mut request.messages).into_iter().filter(says).collect();
    let mut new = rules.split_off(rules.iter().take_while(|m| m.role == Role::System).count());
    // What is kept has no keys of the app in it, so they must not make a difference. A key may also have come later.
    let plain = |all: &[Message]| -> Vec<Message> {
        let own = serde_json::to_value(all).map(|v| app.desk.redactor.own(&v));
        own.and_then(serde_json::from_value).unwrap_or_else(|_| all.to_vec())
    };
    if whole {
        if new.len() < said.len() || !alike(&plain(&said), &plain(&new[..said.len()])) {
            let why = "went on in another way than this request says. Give the other way a name of its own.";
            return Err(conflict(format!("The conversation \"{name}\" {why}")).at("messages"));
        }
        new.drain(..said.len());
    } else {
        let answers: Vec<Message> = new.iter().filter(|m| m.role == Role::Assistant).cloned().collect();
        let kept = if answers.is_empty() { vec![] } else { plain(&said) };
        if plain(&answers).iter().any(|m| kept.iter().any(|k| same(k, m))) {
            let why = format!(
                "An answer in this request is in the conversation \"{name}\" already. Send only what is new, or all of it with {MODE}: full."
            );
            return Err(conflict(why).at("messages"));
        }
    }
    if new.is_empty() {
        return Err(No::wrong("There is nothing new to answer in this request.").at("messages"));
    }
    let calls = said.last().map_or(&[][..], |m| &m.tool_calls);
    if let Some(open) = calls.iter().find(|c| !new.iter().any(|m| m.tool_call_id.as_ref() == Some(&c.id))) {
        return Err(No::wrong(format!("The result of the tool call \"{}\" is missing.", open.id)).at("messages"));
    }

    // Rules in the request take the place of the old ones. Whoever sends all of it and none among it wants none.
    let keeps = if rules.is_empty() { !whole || old.is_empty() } else { alike(&plain(&old), &plain(&rules)) };
    let (rules, first, about) = if keeps {
        (old, 0, Value::Null)
    } else {
        let n = rules.len();
        (rules, n, json!({ "rules": n }))
    };
    let told = first..rules.len() + said.len();
    let mut asked = rules[..first].to_vec();
    asked.extend_from_slice(&new);
    request.messages = [rules, said, new].concat();
    name_results(&mut request.messages);
    Ok(Some(GoesOn {
        named: Named { name: name.into(), revision, _alone },
        after: past.into_iter().last().map(|last| (last, told)),
        asked,
        about,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::End;
    use crate::app::{Plain, Start};
    use crate::keys::KeyInput;
    use crate::v1::reply::{Done, Keep, Reply, Shape};
    use domain::chat::Finish;
    use mock::folder::Folder;
    use store::MemorySecrets;

    #[tokio::test]
    async fn whoever_hears_the_end_can_go_on_at_once() {
        let folder = Folder::new(&domain::ids::new_id("savnamed"));
        let start = Start {
            data: folder.to_path_buf(),
            secrets: Arc::new(MemorySecrets::default()),
            shell: Arc::new(Plain),
            pace: Default::default(),
            stand_in: Default::default(),
            updates: Default::default(),
        };
        let app = App::start(start).await.unwrap();
        let made = app.keys.create(&KeyInput { name: "Editor".into(), ..Default::default() }).unwrap();
        let key = app.keys.find(made["secret"].as_str().unwrap()).unwrap().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(NAME, "tea".parse().unwrap());
        let ask = || {
            let mut request = ChatRequest { messages: vec![Message::user("Hi")], ..Default::default() };
            let on = go_on(&app, &key, &headers, &mut request)?.unwrap();
            let shape = Shape::Chat { with_usage: false };
            let mut reply = Reply::new(&app, &key, shape, "a-model", &request, &json!({ "stream": true }));
            reply.head.row.asked = on.asked;
            reply.keep = Keep::Step(on.named);
            Read::Ok(reply)
        };

        // The one before is still there each time, only its last piece has not gone out yet.
        let mut first = ask().unwrap();
        assert_eq!(ask().err().unwrap().wait, Some(1));
        let end = End { finish: Some(Finish::Stop), ..Default::default() };
        let last = first.end(Done { message: Message::assistant("Hello."), end, message_id: None });
        assert!(last.contains("[DONE]"), "{last}");
        let mut second = ask().unwrap();
        second.error(&No::broken("Something happened."));
        assert!(ask().is_ok());
        assert_eq!(app.answers.thread(&key, "tea").unwrap().unwrap().revision, 1);
        app.close();
    }
}
