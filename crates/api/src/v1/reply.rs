//! One answer on its way out, in the format it was asked for, and what is written down of it.

use super::named::Named;
use super::once::Once;
use super::{No, Read, anthropic, openai, responses};
use crate::answers::{End, Kept};
use crate::app::App;
use crate::events::{ALIVE, Lines};
use crate::keys::{Format, Key};
use axum::Json;
use axum::http::{HeaderName, HeaderValue};
use axum::response::{IntoResponse, Response};
use domain::chat::{ChatRequest, Finish, Message, Part, Usage};
use domain::error::{ErrorKind, ProviderError};
use domain::ids::new_id;
use domain::task::AnswerStatus;
use domain::tokens::estimate_request;
use engine::gateway::Answer;
use serde_json::{Value, json};
use std::sync::Arc;

/// What is known of an answer, also before there is one.
pub struct Head {
    /// In the form in which it is written down, whether that happens or not.
    pub row: Kept,
    pub model: String,
    /// Our own count of the question.
    pub asked: u32,
}

impl Head {
    /// In seconds, as OpenAI has it.
    pub fn created(&self) -> i64 {
        self.row.created_at / 1_000
    }
    pub fn finish(&self) -> Finish {
        self.row.end.finish.unwrap_or(Finish::Unknown)
    }
    /// The model wanted to say nothing about it.
    pub fn declined(&self) -> bool {
        self.finish() == Finish::Refused && self.row.text().is_empty()
    }
}

/// The format, and how far a stream has got in it.
pub enum Shape {
    /// The count of a stream goes only to those who want it.
    Chat {
        with_usage: bool,
    },
    Messages(anthropic::Blocks),
    Responses(responses::Pieces),
}

/// What came out.
pub struct Done {
    pub message: Message,
    pub end: End,
    /// Where it stands in the app.
    pub message_id: Option<String>,
}

impl Done {
    /// A model that wants to say nothing about it has still answered, and every format has a place for that. As an error,
    /// some libraries would ask again and again.
    pub fn declined(e: &ProviderError) -> Option<Self> {
        let end = End { finish: Some(Finish::Refused), routing: json!({ "why": e.message }), ..Default::default() };
        (e.kind == ErrorKind::Refused).then(|| Self { message: Message::assistant(""), end, message_id: None })
    }
}

impl From<Answer> for Done {
    fn from(a: Answer) -> Self {
        let (to, r) = (&a.route, a.response);
        let routing = json!({ "provider": to.provider_id, "model": to.upstream_id, "why": a.why["why"], "attempts": a.attempts, "simulated": to.simulated });
        Self {
            message: r.message,
            end: End { finish: Some(r.finish), usage: r.usage, routing, error: None },
            message_id: None,
        }
    }
}

/// What is written down of an answer, because the program may want to go on from it.
pub enum Keep {
    Nothing,
    /// Under its own id, from its beginning on.
    Alone,
    /// As the next step of a conversation with a name. Only an answer that ended well is one.
    Step(Named),
}

pub struct Reply {
    pub app: Arc<App>,
    pub key: Key,
    pub head: Head,
    shape: Shape,
    pub stream: bool,
    /// The program wants one call of a tool at a time. A model that wrote more gets its next turn after the first.
    one_call: bool,
    pub keep: Keep,
    /// The program may ask for the same answer again.
    pub once: Option<Arc<Once>>,
    /// It is written down, and has not ended yet.
    open: bool,
    /// What a program that reads along has got.
    said: String,
}

impl Reply {
    pub fn new(app: &Arc<App>, key: &Key, shape: Shape, model: &str, request: &ChatRequest, body: &Value) -> Self {
        let id = new_id(match shape {
            Shape::Chat { .. } => "chatcmpl",
            Shape::Messages(_) => "msg",
            Shape::Responses(_) => "resp",
        });
        let row = Kept::new(id, app.desk.clock.now());
        Self {
            app: app.clone(),
            key: key.clone(),
            head: Head { row, model: model.into(), asked: estimate_request(request) },
            shape,
            stream: body["stream"] == true,
            one_call: body["parallel_tool_calls"] == false || body["tool_choice"]["disable_parallel_tool_use"] == true,
            keep: Keep::Nothing,
            once: None,
            open: false,
            said: String::new(),
        }
    }

    /// The format of an error.
    pub fn format(&self) -> Format {
        if matches!(self.shape, Shape::Messages(_)) { Format::Anthropic } else { Format::OpenAi }
    }

    /// Writes down how far it is. If that fails, the program hears that nobody can go on from this answer.
    fn write(&mut self) {
        let (answers, row) = (&self.app.answers, &mut self.head.row);
        if !matches!(self.keep, Keep::Alone) {
            return;
        }
        let mark = self.once.as_ref().map(|o| &o.mark);
        // Somebody waits for it. Until it has words, the same request has led to nothing.
        let written = match self.open {
            true => answers.end(row, mark).map(|_| ()),
            false => answers.begin(&self.key, row, mark.filter(|_| row.status.has_words())),
        };
        match written {
            Ok(()) => self.open = row.status == AnswerStatus::InProgress,
            Err(e) => {
                tracing::warn!("an answer could not be written down: {e}");
                self.keep = Keep::Nothing;
                if let Some(about) = row.about.as_object_mut() {
                    about.insert("store".into(), false.into());
                }
            }
        }
    }

    pub fn begin(&mut self) -> String {
        self.write();
        self.first()
    }

    fn first(&mut self) -> String {
        let Self { head, shape, .. } = self;
        match shape {
            Shape::Chat { .. } => openai::begin(head),
            Shape::Messages(_) => anthropic::begin(head),
            Shape::Responses(pieces) => responses::begin(&head.row, pieces),
        }
    }

    pub fn text(&mut self, text: &str) -> String {
        self.said.push_str(text);
        let Self { head, shape, .. } = self;
        match shape {
            Shape::Chat { .. } => openai::text(head, text),
            Shape::Messages(blocks) => anthropic::text(blocks, text),
            Shape::Responses(pieces) => responses::text(&head.row, pieces, text),
        }
    }

    /// A sign of life while there is nothing to say.
    pub fn alive(&self) -> String {
        if matches!(self.shape, Shape::Messages(_)) { anthropic::alive() } else { ALIVE.into() }
    }

    fn finish(&mut self, mut done: Done) -> Read<()> {
        if self.one_call {
            done.message.tool_calls.truncate(1);
        }
        // Words that somebody has read cannot become others any more.
        if !self.said.is_empty() {
            done.message.parts = vec![Part::Text { text: std::mem::take(&mut self.said) }];
        }
        self.head.row.complete(done.message, done.end, done.message_id, self.app.desk.clock.now());
        self.write();
        // The conversation is free before the last piece goes out, because the next request may come right after that.
        let mark = self.once.as_ref().map(|o| &o.mark);
        if let Keep::Step(named) = std::mem::replace(&mut self.keep, Keep::Nothing) {
            named.add(&self.app, &self.key, &self.head.row, mark)?;
        }
        if let Some(once) = &self.once {
            once.good(&self.head.row.id);
        }
        Ok(())
    }

    /// The last pieces of a stream. Calls of tools go out only here, when they are whole: another route may have begun
    /// one and failed.
    pub fn end(&mut self, done: Done) -> String {
        let text = done.message.text();
        let all_at_once = if self.said.is_empty() && !text.is_empty() { self.text(&text) } else { String::new() };
        if let Err(no) = self.finish(done) {
            return all_at_once + &self.error(&no);
        }
        all_at_once + &self.rest()
    }

    fn rest(&mut self) -> String {
        let Self { head, shape, .. } = self;
        match shape {
            Shape::Chat { with_usage } => openai::end(head, *with_usage),
            Shape::Messages(blocks) => anthropic::end(head, blocks),
            Shape::Responses(pieces) => responses::end(&head.row, pieces),
        }
    }

    /// The end of a stream that went wrong.
    pub fn error(&mut self, no: &No) -> String {
        let code = if matches!(self.shape, Shape::Responses(_)) { responses::code(no.code) } else { no.code };
        self.head.row.fail(End::failed(code, &no.message), self.app.desk.clock.now());
        self.write();
        self.keep = Keep::Nothing;
        if let Some(once) = &self.once {
            once.bad();
        }
        match &mut self.shape {
            Shape::Chat { .. } => openai::error(no),
            Shape::Messages(_) => anthropic::error(no),
            Shape::Responses(pieces) => responses::failed(&self.head.row, pieces),
        }
    }

    /// How a stream ends, whatever came out of it.
    pub fn last(&mut self, result: Result<Answer, ProviderError>) -> String {
        match result {
            Ok(a) => match &a.cut {
                Some(cut) => self.error(&No::of(cut)),
                None => self.end(a.into()),
            },
            Err(e) => match Done::declined(&e) {
                Some(done) => self.end(done),
                None => self.error(&self.format().explained(&e)),
            },
        }
    }

    /// All of it in one piece.
    pub fn whole(&mut self, done: Done) -> Response {
        if let Err(no) = self.finish(done) {
            return self.format().no(no);
        }
        self.body()
    }

    fn body(&self) -> Response {
        let routing = &self.head.row.end.routing;
        let with_routing = |mut body: Value| {
            body["routing"] = routing.clone();
            body
        };
        let body = match &self.shape {
            Shape::Chat { .. } => with_routing(openai::whole(&self.head)),
            Shape::Messages(_) => with_routing(anthropic::whole(&self.head)),
            Shape::Responses(_) => responses::object(&self.head.row),
        };
        let mut response = Json(body).into_response();
        for (name, from) in [("x-route-provider", "provider"), ("x-route-model", "model")] {
            if let Some(Ok(value)) = routing[from].as_str().map(HeaderValue::from_str) {
                response.headers_mut().insert(HeaderName::from_static(name), value);
            }
        }
        response
    }
}

impl Reply {
    /// An answer that is there already, in the way in which this request wants it.
    pub async fn again(mut self, kept: Kept) -> Response {
        if !self.stream {
            self.head.row = kept;
            return self.body();
        }
        let begun = Kept {
            status: AnswerStatus::InProgress,
            answer: None,
            end: End::default(),
            ended_at: None,
            ..kept.clone()
        };
        self.head.row = begun;
        let mut all = self.first();
        if !kept.text().is_empty() {
            all.push_str(&self.text(&kept.text()));
        }
        self.head.row = kept;
        all.push_str(&self.rest());
        let (lines, response) = Lines::new();
        lines.send(all).await;
        response
    }
}

/// Whoever asked has gone before the end.
impl Drop for Reply {
    fn drop(&mut self) {
        if self.open {
            self.head.row.cancel(self.app.desk.clock.now());
            if let Err(e) = self.app.answers.end(&self.head.row, None) {
                tracing::warn!("the end of an answer could not be written down: {e}");
            }
        }
    }
}

/// What a provider said it used, or nothing: a made-up zero would be a lie.
pub fn counted(u: &Usage) -> Option<(u64, u64)> {
    u.input_tokens.zip(u.output_tokens)
}
