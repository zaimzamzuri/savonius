//! OpenAI's Responses, as other programs send them and as they want to be answered. An answer is written down, so that the
//! next request only has to name it. After the published description of the interface, version 2.3.0, read on 2026-12-25.

use super::named::NAME;
use super::once::Once;
use super::openai::{DECLINED, call_of, choice, part, said, tools, wants};
use super::reply::{Keep, Reply, Shape, counted};
use super::work::{self, Work};
use super::{
    Chosen, No, Read, VIRTUAL, Way, by_hand, choose, given, model_of, name_results, neutral, number, parsed, plain,
    tell_ignored, tokens, without_effect, yes_or_no,
};
use crate::answers::{Gap, Kept};
use crate::app::{App, held};
use crate::keys::{Format, Key};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use domain::chat::{ChatRequest, Finish, Message, Part, Role, ToolCall, Usage};
use domain::task::{AnswerStatus, Mode};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// Fields that are used or refused, and those that say nothing about the answer itself. All others have no effect here, and
/// a program is told so.
const KNOWN: &[&str] = &[
    "background",
    "context_management",
    "conversation",
    "input",
    "instructions",
    "max_output_tokens",
    "metadata",
    "model",
    "moderation",
    "parallel_tool_calls",
    "previous_response_id",
    "prompt",
    "prompt_cache_key",
    "prompt_cache_options",
    "prompt_cache_retention",
    "reasoning",
    "safety_identifier",
    "service_tier",
    "store",
    "stream",
    "stream_options",
    "temperature",
    "text",
    "tool_choice",
    "tools",
    "top_logprobs",
    "top_p",
    "user",
];

/// What a program asks for although nobody here can do it.
fn cannot(body: &Value) -> Read<()> {
    let asks = |name: &str| given(body, name).is_some_and(|v| !neutral(v));
    let how_likely = "message.output_text.logprobs";
    let include = body["include"].as_array().is_some_and(|all| all.iter().any(|i| i == how_likely));
    let (name, why) = match () {
        _ if asks("conversation") => (
            "conversation",
            "There are no conversation objects here. Name the last answer in \"previous_response_id\" to go on from it.",
        ),
        _ if asks("prompt") => ("prompt", "No prompts are kept here. Send the text itself."),
        _ if asks("context_management") => {
            ("context_management", "Nobody shortens the conversation here. When it gets too long, the error says so.")
        }
        _ if asks("moderation") => ("moderation", "Nobody checks texts here before a model reads them."),
        _ if asks("top_logprobs") => ("top_logprobs", "Nobody here says how likely a word was."),
        _ if include => ("include", "Nobody here says how likely a word was."),
        _ => return Ok(()),
    };
    Err(No::unsupported(name, why))
}

/// What has no effect although the field around it has one.
fn more_without_effect(body: &Value, way: &Way) -> Vec<&'static str> {
    [
        ("reasoning.effort", matches!(way, Way::ByHand(_)) && !neutral(&body["reasoning"]["effort"])),
        ("reasoning.summary", !neutral(&body["reasoning"]["summary"])),
        ("text.verbosity", !neutral(&body["text"]["verbosity"])),
    ]
    .into_iter()
    .filter_map(|(name, asked)| asked.then_some(name))
    .collect()
}

// Reading ----------------------------------------------------------------------------------------

fn missing(id: &str) -> No {
    let why = format!("No answer \"{id}\" is kept for this key.");
    No::new(StatusCode::NOT_FOUND, "conversation_not_found", why)
}

/// In the words of OpenAI's own interface, because programs may look for them.
fn unanswered(call: &str) -> No {
    No::wrong(format!("No tool output found for function call {call}."))
}

/// Puts single items together to the messages they are here. What a model said and wanted in one step is one message, and
/// the results stand right behind it, in whatever order all of that comes: strict servers refuse everything else.
#[derive(Default)]
struct Steps {
    out: Vec<Message>,
    /// Calls that wait for their results.
    open: Vec<String>,
    /// What the tools of this step showed. Most services take only text from a tool, so it is shown after all results.
    shown: Vec<Part>,
    /// What was said before all results were there.
    later: Vec<Message>,
}

impl Steps {
    /// What the model says and wants in this step.
    fn mine(&mut self) -> Read<&mut Message> {
        let last = self.out.iter().rposition(|m| m.role == Role::Assistant);
        let at = match last {
            Some(at) if !self.open.is_empty() || at + 1 == self.out.len() => at,
            // They belong to the answer before this request, and nothing can be added to that one.
            None if !self.open.is_empty() => return Err(unanswered(&self.open[0])),
            _ => {
                self.out.push(Message::assistant(""));
                self.out.len() - 1
            }
        };
        Ok(&mut self.out[at])
    }

    fn say(&mut self, m: Message) -> Read<()> {
        match m.role {
            Role::Assistant => self.mine()?.parts.extend(m.parts),
            _ if m.parts.is_empty() => {}
            _ if self.open.is_empty() => self.out.push(m),
            _ => self.later.push(m),
        }
        Ok(())
    }

    fn call(&mut self, c: ToolCall) -> Read<()> {
        if c.id.is_empty() {
            return Err(No::wrong("A function call needs a \"call_id\"."));
        }
        if self.open.contains(&c.id) {
            return Err(No::wrong(format!("Two function calls have the call_id \"{}\".", c.id)));
        }
        let id = c.id.clone();
        self.mine()?.tool_calls.push(c);
        self.open.push(id);
        Ok(())
    }

    fn result(&mut self, id: &str, parts: Vec<Part>) -> Read<()> {
        let Some(at) = self.open.iter().position(|open| open == id) else {
            return Err(No::wrong(format!("No tool call found for function call output with call_id {id}.")));
        };
        self.open.remove(at);
        let (mut parts, shown): (Vec<_>, Vec<_>) = parts.into_iter().partition(|p| matches!(p, Part::Text { .. }));
        if !shown.is_empty() {
            parts.push(Part::Text { text: "What the tool shows is attached below.".into() });
        }
        self.shown.extend(shown);
        self.out.push(Message { role: Role::Tool, parts, tool_call_id: Some(id.into()), ..Message::user("") });
        if self.open.is_empty() {
            if !self.shown.is_empty() {
                self.out.push(Message { parts: std::mem::take(&mut self.shown), ..Message::user("") });
            }
            self.out.append(&mut self.later);
        }
        Ok(())
    }

    fn end(self) -> Read<Vec<Message>> {
        match self.open.first() {
            Some(call) => Err(unanswered(call)),
            // A model that said nothing at all is not worth a message.
            None => Ok(self
                .out
                .into_iter()
                .filter(|m| !m.parts.is_empty() || !m.tool_calls.is_empty() || m.role == Role::Tool)
                .collect()),
        }
    }
}

/// Looks for an answer that a program may go on from.
type Find<'a> = &'a dyn Fn(&str) -> Read<Option<Kept>>;

/// The answer that an item of its output belongs to, and which call it is. No call: its words.
fn owner(item: &str) -> Option<(String, Option<usize>)> {
    if let Some(rest) = item.strip_prefix("msg_") {
        return Some((format!("resp_{rest}"), None));
    }
    let (rest, nth) = item.strip_prefix("fc_")?.rsplit_once('_')?;
    Some((format!("resp_{rest}"), Some(nth.parse().ok()?)))
}

fn item(steps: &mut Steps, item: &Value, find: Find) -> Read<()> {
    let kind = item["type"].as_str().unwrap_or(match item["role"].is_string() {
        true => "message",
        false if item["id"].is_string() => "item_reference",
        false => "",
    });
    match kind {
        "message" => steps.say(said(item)?),
        "function_call" => steps.call(call_of(&item["call_id"], item)?),
        "function_call_output" => {
            let id = item["call_id"].as_str().ok_or("The output of a function call needs its \"call_id\".")?;
            let parts = match &item["output"] {
                Value::String(text) => vec![Part::Text { text: text.clone() }],
                Value::Array(parts) => parts.iter().map(part).collect::<Read<_>>()?,
                _ => return Err("The \"output\" of a function call is a text or a list of parts.".into()),
            };
            steps.result(id, parts)
        }
        // Only the model that wrote them can read them.
        "reasoning" => Ok(()),
        "item_reference" => {
            let id = item["id"].as_str().unwrap_or_default();
            let found = owner(id).map(|(whole, nth)| Ok::<_, No>((find(&whole)?, nth))).transpose()?;
            let Some((Some(kept), nth)) = found else { return Err(missing(id)) };
            let answer = kept.answer.ok_or_else(|| missing(id))?;
            match nth {
                None => steps.mine()?.parts.extend(answer.parts),
                Some(nth) => steps.call(answer.tool_calls.into_iter().nth(nth).ok_or_else(|| missing(id))?)?,
            }
            steps.mine()?.continuation = answer.continuation;
            Ok(())
        }
        other => {
            let why = format!("An item of the kind \"{other}\" is not supported.");
            Err(No { code: "unsupported_feature", ..No::wrong(why) })
        }
    }
}

/// What is new in this request. `told`: the conversation before it.
fn new_ones(body: &Value, told: &[Message], find: Find) -> Read<Vec<Message>> {
    let calls = told.last().map_or(&[][..], |m| &m.tool_calls);
    let mut steps = Steps { open: calls.iter().map(|c| c.id.clone()).collect(), ..Default::default() };
    match given(body, "input") {
        Some(Value::String(text)) if !text.is_empty() => steps.say(Message::user(text))?,
        Some(Value::Array(all)) => {
            for (i, one) in all.iter().enumerate() {
                item(&mut steps, one, find).map_err(|no| no.at(format!("input[{i}]")))?;
            }
        }
        Some(Value::String(_)) | None => {}
        Some(_) => return Err(No::wrong("\"input\" is a text or a list of items.").at("input")),
    }
    let new = steps.end().map_err(|no| no.at("input"))?;
    if new.is_empty() { Err(No::wrong("\"input\" is empty.").at("input")) } else { Ok(new) }
}

/// The conversation up to an answer, as models get it.
fn told(past: &[Kept]) -> Vec<Message> {
    past.iter().flat_map(|k| k.asked.iter().chain(k.spoken())).cloned().collect()
}

/// An answer in this format. Those of a conversation with a name are kept in the same place, and have their own way to go on.
fn find(app: &App, key: &Key, id: &str) -> store::Result<Option<Kept>> {
    if id.starts_with("resp_") { app.answers.get(key, id) } else { Ok(None) }
}

/// The conversation that this answer ends.
fn before(app: &App, key: &Key, id: &str) -> Read<Vec<Kept>> {
    // What is over in the app may not be written down yet.
    let there = find(app, key, id)?.map(|k| work::settle(app, k)).transpose()?;
    let stuck = |why: String| No::new(StatusCode::CONFLICT, "conversation_conflict", why);
    let no = match there.map_or(Ok(Err(Gap::Missing)), |k| app.answers.past(key, &k.id))? {
        Ok(past) => return Ok(past),
        Err(Gap::Missing) => {
            let no = missing(id);
            No { message: format!("{} Send the whole conversation instead.", no.message), ..no }
        }
        Err(Gap::Open) => stuck(format!("The answer \"{id}\" is not there yet. Wait until it is completed.")),
        Err(Gap::Empty) => stuck(format!("The answer \"{id}\" failed or was cancelled. Go on from the one before it.")),
    };
    Err(no.at("previous_response_id"))
}

fn text_of<'a>(body: &'a Value, name: &str) -> Read<Option<&'a str>> {
    let read = |v: &'a Value| v.as_str().ok_or_else(|| No::wrong(format!("\"{name}\" has to be a text.")).at(name));
    Ok(given(body, name).map(read).transpose()?.filter(|t| !t.is_empty()))
}

/// Everything but the messages.
fn request(body: &Value) -> Read<ChatRequest> {
    let format = &body["text"]["format"];
    Ok(ChatRequest {
        tools: tools(body, |t| t)?,
        tool_choice: choice(&body["tool_choice"], &body["tool_choice"]["name"])?,
        response_format: wants(format, format, "text.format")?,
        temperature: number(body, "temperature")?,
        top_p: number(body, "top_p")?,
        max_output_tokens: tokens(body, "max_output_tokens")?,
        reasoning_effort: body["reasoning"]["effort"].as_str().map(str::to_string),
        ..Default::default()
    })
}

/// What the answer repeats of the request.
fn about(body: &Value, model: &str) -> Value {
    let or = |v: &Value, usual: Value| if v.is_null() { usual } else { v.clone() };
    json!({
        "background": or(&body["background"], false.into()),
        "instructions": body["instructions"],
        "max_output_tokens": body["max_output_tokens"],
        "metadata": or(&body["metadata"], json!({})),
        "model": model,
        "parallel_tool_calls": or(&body["parallel_tool_calls"], true.into()),
        "previous_response_id": body["previous_response_id"],
        "reasoning": { "effort": body["reasoning"]["effort"], "summary": null },
        "store": or(&body["store"], true.into()),
        "temperature": body["temperature"],
        "text": { "format": or(&body["text"]["format"], json!({ "type": "text" })) },
        "tool_choice": or(&body["tool_choice"], "auto".into()),
        "tools": or(&body["tools"], json!([])),
        "top_p": body["top_p"],
        "truncation": "disabled",
        "user": body["user"],
    })
}

// Writing ----------------------------------------------------------------------------------------

/// How far a stream has got.
#[derive(Default)]
pub struct Pieces {
    /// Every event has a number.
    n: u64,
    /// The message has begun.
    open: bool,
}

impl Pieces {
    fn event(&mut self, kind: &str, data: Value) -> String {
        let mut all = json!({ "type": kind, "sequence_number": self.n });
        self.n += 1;
        if let (Some(all), Value::Object(data)) = (all.as_object_mut(), data) {
            all.extend(data);
        }
        format!("event: {kind}\ndata: {all}\n\n")
    }
}

fn message_id(k: &Kept) -> String {
    format!("msg_{}", k.id.trim_start_matches("resp_"))
}

fn words(text: &str) -> Value {
    json!({ "type": "output_text", "text": text, "annotations": [], "logprobs": [] })
}

fn message(k: &Kept, status: &str, content: Value) -> Value {
    json!({ "id": message_id(k), "type": "message", "status": status, "role": "assistant", "content": content })
}

/// What the model said comes first, then the calls.
fn output(k: &Kept) -> Vec<Value> {
    let mut out = Vec::new();
    let text = k.text();
    let whole = if k.status == AnswerStatus::Incomplete { "incomplete" } else { "completed" };
    if !text.is_empty() {
        out.push(message(k, whole, json!([words(&text)])));
    } else if k.end.finish == Some(Finish::Refused) {
        out.push(message(k, whole, json!([{ "type": "refusal", "refusal": DECLINED }])));
    }
    let id = k.id.trim_start_matches("resp_");
    out.extend(k.calls().iter().enumerate().map(|(i, c)| {
        json!({ "id": format!("fc_{id}_{i}"), "type": "function_call", "status": "completed", "call_id": c.id, "name": c.name, "arguments": c.arguments })
    }));
    out
}

/// This format has no way to leave out single numbers. What a provider does not report is 0 there.
fn count(u: &Usage) -> Option<Value> {
    let (input, output) = counted(u)?;
    Some(json!({
        "input_tokens": input, "input_tokens_details": { "cached_tokens": u.cached_tokens.unwrap_or(0), "cache_write_tokens": 0 },
        "output_tokens": output, "output_tokens_details": { "reasoning_tokens": u.reasoning_tokens.unwrap_or(0) },
        "total_tokens": input + output,
    }))
}

/// An answer as this format shows it, at whatever point it is.
pub fn object(k: &Kept) -> Value {
    let done = k.status == AnswerStatus::Completed;
    let why = match k.end.finish {
        _ if k.status != AnswerStatus::Incomplete => Value::Null,
        Some(Finish::Refused) => json!({ "reason": "content_filter" }),
        _ => json!({ "reason": "max_output_tokens" }),
    };
    let mut out = json!({
        "id": k.id,
        "object": "response",
        "created_at": k.created_at / 1_000,
        "status": k.status.as_str().to_ascii_lowercase(),
        "completed_at": k.ended_at.filter(|_| done).map(|at| at / 1_000),
        "error": k.end.error,
        "incomplete_details": why,
        "output": output(k),
        "usage": count(&k.end.usage),
        "access_programs": null,
    });
    if let (Some(out), Some(about)) = (out.as_object_mut(), k.about.as_object()) {
        out.extend(about.clone());
        if !k.end.routing.is_null() {
            out.insert("routing".into(), k.end.routing.clone());
        }
    }
    out
}

pub fn begin(k: &Kept, pieces: &mut Pieces) -> String {
    let whole = json!({ "response": object(k) });
    let first = pieces.event("response.created", whole.clone());
    first + &pieces.event("response.in_progress", whole)
}

/// Where the words of an answer are.
fn place(k: &Kept, name: &str, value: Value) -> Value {
    let mut out = json!({ "item_id": message_id(k), "output_index": 0, "content_index": 0 });
    out[name] = value;
    out
}

fn open(k: &Kept, pieces: &mut Pieces, part: Value) -> String {
    let item = message(k, "in_progress", json!([]));
    let first = pieces.event("response.output_item.added", json!({ "output_index": 0, "item": item }));
    first + &pieces.event("response.content_part.added", place(k, "part", part))
}

pub fn text(k: &Kept, pieces: &mut Pieces, text: &str) -> String {
    let mut out = String::new();
    if !std::mem::replace(&mut pieces.open, true) {
        out.push_str(&open(k, pieces, words("")));
    }
    let mut piece = place(k, "delta", text.into());
    piece["logprobs"] = json!([]);
    out.push_str(&pieces.event("response.output_text.delta", piece));
    out
}

pub fn end(k: &Kept, pieces: &mut Pieces) -> String {
    let mut out = String::new();
    for (at, item) in output(k).into_iter().enumerate() {
        if item["type"] == "function_call" {
            let mut empty = item.clone();
            (empty["status"], empty["arguments"]) = ("in_progress".into(), "".into());
            let of = |name: &str| {
                let mut place = json!({ "item_id": item["id"], "output_index": at });
                place[name] = item["arguments"].clone();
                place
            };
            out.push_str(&pieces.event("response.output_item.added", json!({ "output_index": at, "item": empty })));
            out.push_str(&pieces.event("response.function_call_arguments.delta", of("delta")));
            out.push_str(&pieces.event("response.function_call_arguments.done", of("arguments")));
        } else {
            let part = item["content"][0].clone();
            if part["type"] == "refusal" {
                out.push_str(&open(k, pieces, json!({ "type": "refusal", "refusal": "" })));
                out.push_str(&pieces.event("response.refusal.delta", place(k, "delta", part["refusal"].clone())));
                out.push_str(&pieces.event("response.refusal.done", place(k, "refusal", part["refusal"].clone())));
            } else {
                let mut all = place(k, "text", part["text"].clone());
                all["logprobs"] = json!([]);
                out.push_str(&pieces.event("response.output_text.done", all));
            }
            out.push_str(&pieces.event("response.content_part.done", place(k, "part", part)));
        }
        out.push_str(&pieces.event("response.output_item.done", json!({ "output_index": at, "item": item })));
    }
    let last = if k.status == AnswerStatus::Incomplete { "response.incomplete" } else { "response.completed" };
    out.push_str(&pieces.event(last, json!({ "response": object(k) })));
    out
}

pub fn failed(k: &Kept, pieces: &mut Pieces) -> String {
    pieces.event("response.failed", json!({ "response": object(k) }))
}

/// The name that this format has for an error. Some programs ask again when they read it.
pub fn code(code: &'static str) -> &'static str {
    if matches!(code, "provider_unavailable" | "internal") { "server_error" } else { code }
}

// The address ------------------------------------------------------------------------------------

fn told_or_refused(result: Read<Response>) -> Response {
    result.unwrap_or_else(|no| Format::OpenAi.no(no))
}

pub async fn respond(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    Extension(once): Extension<Option<Arc<Once>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    told_or_refused(answer(app, key, once, &headers, &body).await)
}

async fn answer(app: Arc<App>, key: Key, once: Option<Arc<Once>>, headers: &HeaderMap, body: &[u8]) -> Read<Response> {
    let body = parsed(headers, body)?;
    if headers.contains_key(NAME) {
        let why =
            "This format has a way of its own. Name the last answer in \"previous_response_id\" to go on from it.";
        return Err(No::unsupported(NAME, why));
    }
    cannot(&body)?;
    yes_or_no(&body, "parallel_tool_calls", true)?;
    if given(&body, "metadata").is_some_and(|m| !m.is_object()) {
        return Err(No::wrong("\"metadata\" is an object with texts.").at("metadata"));
    }
    let stream = yes_or_no(&body, "stream", false)?;
    let background = yes_or_no(&body, "background", false)?;
    let store = yes_or_no(&body, "store", true)?;
    let name = model_of(&key, &body);
    let mut request = request(&body)?;
    let chosen = choose(&app, &key, &name, &request);
    let more = chosen.as_ref().map_or(vec![], |c| more_without_effect(&body, &c.way));
    let ignored = chosen.as_ref().ok().and_then(|c| without_effect(&body, KNOWN, &c.way, &more));
    // The answer is there, so nothing has to be possible any more that was needed for it.
    if let Some(kept) = once.as_ref().and_then(|o| o.answer.clone()) {
        let reply = Reply::new(&app, &key, Shape::Responses(Pieces::default()), &name, &request, &body);
        return Ok(tell_ignored(reply.again(kept).await, ignored));
    }
    let Chosen { way, project } = chosen?;
    let previous = text_of(&body, "previous_response_id")?;
    let past = previous.map_or(Ok(vec![]), |id| before(&app, &key, id))?;
    let find = |id: &str| Ok(find(&app, &key, id)?);
    let mut messages = told(&past);
    let new = new_ones(&body, &messages, &find)?;
    let n = new.len();
    messages.extend(new);
    name_results(&mut messages);
    // They count for this answer only, and the next request brings its own.
    let rules = text_of(&body, "instructions")?.map(Message::system);
    let told = usize::from(rules.is_some());
    messages.splice(0..0, rules);
    let told = told..messages.len() - n;
    request.messages = messages;

    let mut reply = Reply::new(&app, &key, Shape::Responses(Pieces::default()), &name, &request, &body);
    reply.once = once;
    let row = &mut reply.head.row;
    row.previous_id = previous.map(str::to_string);
    (row.asked, row.about) = (request.messages[told.end..].to_vec(), about(&body, &name));
    reply.keep = if store { Keep::Alone } else { Keep::Nothing };
    let (mode, site) = match way {
        Way::Model { mode, only } => {
            if background {
                let why = format!(
                    "One model answers at once, so nothing is left for the background. Only the app's own work (\"{VIRTUAL}deep-work\", \"{VIRTUAL}consensus\", or a key with a project) and questions that the user takes to a website can wait there."
                );
                return Err(No::unsupported("background", why));
            }
            let response = plain(project, request, mode, only, reply).await;
            return Ok(tell_ignored(response, ignored));
        }
        Way::App(mode) => (mode, None),
        Way::ByHand(site) if !background => return Err(by_hand(site)),
        Way::ByHand(site) => (Mode::Smart, Some(site)),
    };
    if background && stream {
        let why =
            "An answer in the background cannot be read along. Leave out \"stream\", and ask for it later with its id.";
        return Err(No::unsupported("background", why));
    }
    if background && !store {
        let why =
            "An answer in the background has to be kept, or nobody could ask for it later. Leave out \"store\": false.";
        return Err(No::wrong(why).at("store"));
    }
    if let Some(site) = site {
        let may_not = |why: String| No::new(StatusCode::FORBIDDEN, "permission_required", why).at("model");
        if !key.scopes.by_hand {
            let why = "This key may not hand in questions for a website. The user can allow it in the app under Settings > Other programs.";
            return Err(may_not(why.into()));
        }
        app.desk.website(&site.id, mode, project.as_ref(), "").map_err(|e| may_not(e.to_string()))?;
    }
    let work = Work { mode, site, request, after: past.into_iter().last().map(|last| (last, told)) };
    work.check("input", "text.format")?;
    let response = if background { work::later(work, reply)? } else { work::run(work, reply).await? };
    Ok(tell_ignored(response, ignored))
}

/// An answer that was asked for with this key, as it is now.
fn look(app: &App, key: &Key, id: &str) -> Read<Kept> {
    Ok(work::settle(app, find(app, key, id)?.ok_or_else(|| missing(id))?)?)
}

pub async fn show(
    State(app): State<Arc<App>>,
    Extension(key): Extension<Key>,
    Path(id): Path<String>,
    Query(more): Query<HashMap<String, String>>,
) -> Response {
    if more.get("stream").is_some_and(|s| s == "true") {
        let why = "An answer that is asked for with its id comes in one piece. Leave out \"stream\".";
        return Format::OpenAi.no(No::unsupported("stream", why));
    }
    told_or_refused(look(&app, &key, &id).map(|k| Json(object(&k)).into_response()))
}

/// Nobody needs it any more. What is still at work for it stops.
pub async fn delete(State(app): State<Arc<App>>, Extension(key): Extension<Key>, Path(id): Path<String>) -> Response {
    let delete = || {
        let k = look(&app, &key, &id)?;
        stop(&app, &k);
        app.answers.forget(&key, &id)?;
        held(&app.answered).forget(|_, answer| answer == Some(id.as_str()));
        Ok(Json(json!({ "id": id, "object": "response.deleted", "deleted": true })).into_response())
    };
    told_or_refused(delete())
}

pub async fn cancel(State(app): State<Arc<App>>, Extension(key): Extension<Key>, Path(id): Path<String>) -> Response {
    let cancel = || {
        let mut k = look(&app, &key, &id)?;
        if !k.background {
            let why = "Only an answer in the background can be cancelled. Close the connection to stop another one.";
            return Err(No::wrong(why));
        }
        if k.status == AnswerStatus::InProgress {
            stop(&app, &k);
            k.cancel(app.desk.clock.now());
            if !app.answers.end(&k, None)? {
                // It ended at the same moment.
                k = look(&app, &key, &id)?;
            }
        }
        Ok(Json(object(&k)).into_response())
    };
    told_or_refused(cancel())
}

fn stop(app: &App, k: &Kept) {
    if k.background
        && k.status == AnswerStatus::InProgress
        && let Some(run) = &k.run_id
        && let Err(e) = app.runs.stop(run)
    {
        tracing::debug!("a run could not be stopped: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What becomes of the items: who, what they say, and which calls they make or answer.
    fn told(input: Value, before: &[Message]) -> Result<Vec<String>, String> {
        let all = new_ones(&json!({ "input": input }), before, &|_| Ok(None));
        let one = |m: &Message| {
            let calls = m.tool_calls.iter().map(|c| c.id.as_str()).chain(m.tool_call_id.as_deref());
            let shown = m.parts.iter().filter(|p| matches!(p, Part::Image { .. })).map(|_| "picture");
            let words = [m.text()].into_iter().filter(|t| !t.is_empty());
            let all: Vec<String> = words.chain(calls.chain(shown).map(str::to_string)).collect();
            format!("{}: {}", json!(m.role).as_str().unwrap(), all.join(" + "))
        };
        all.map(|all| all.iter().map(one).collect()).map_err(|no| no.message)
    }
    fn says(role: &str, text: &str) -> Value {
        json!({ "role": role, "content": text })
    }
    fn call(id: &str) -> Value {
        json!({ "type": "function_call", "call_id": id, "name": "look", "arguments": "{}" })
    }
    fn result(id: &str) -> Value {
        json!({ "type": "function_call_output", "call_id": id, "output": "seen" })
    }

    #[test]
    fn the_steps_of_a_model_are_put_together_in_the_only_order_that_everybody_accepts() {
        // What was said and wanted in one step is one message, and what comes too early waits for the results.
        let mixed = json!([
            says("user", "Hi"), { "type": "reasoning", "summary": [] }, says("assistant", "I look."), call("a"), says("user", "Quick!"),
            call("b"), result("b"), says("developer", "Be kind."), result("a"), says("assistant", "Two.")
        ]);
        let all = told(mixed, &[]).unwrap();
        let there = [
            "user: Hi",
            "assistant: I look. + a + b",
            "tool: seen + b",
            "tool: seen + a",
            "user: Quick!",
            "system: Be kind.",
            "assistant: Two.",
        ];
        assert_eq!(all, there);
        // One step after the other stays that way.
        let steps = json!([says("user", "Hi"), call("a"), result("a"), call("b"), result("b"), says("assistant", "")]);
        let all = told(steps, &[]).unwrap();
        assert_eq!(all, ["user: Hi", "assistant: a", "tool: seen + a", "assistant: b", "tool: seen + b"]);
        // The same name may come again later, but not twice at the same time.
        let again = json!([call("a"), result("a"), call("a"), result("a")]);
        assert_eq!(told(again, &[]).unwrap().len(), 4);
        assert!(told(json!([call("a"), call("a"), result("a")]), &[]).unwrap_err().contains("Two function calls"));

        // Pictures are shown when all results are there, because most services take only text from a tool.
        let picture = json!([{ "type": "input_image", "image_url": "data:image/png;base64,iVBORw0KGgo=" }]);
        let shown = json!({ "type": "function_call_output", "call_id": "a", "output": picture });
        let all = told(json!([call("a"), call("b"), shown, result("b")]), &[]).unwrap();
        assert_eq!(all[1..], ["tool: What the tool shows is attached below. + a", "tool: seen + b", "user: picture"]);
    }

    #[test]
    fn no_call_stays_without_its_result() {
        let wants = Message {
            tool_calls: vec![call_of(&json!("a"), &json!({ "name": "look", "arguments": "{}" })).unwrap()],
            ..Message::assistant("I look.")
        };
        let before = [Message::user("Hi"), wants];
        assert_eq!(told(json!([result("a")]), &before).unwrap(), ["tool: seen + a"]);
        let both = json!([says("user", "Quick!"), result("a")]);
        assert_eq!(told(both, &before).unwrap(), ["tool: seen + a", "user: Quick!"]);
        for (input, before) in [
            (json!("Never mind."), &before[..]),
            (json!([says("assistant", "I looked.")]), &before[..]),
            (json!([call("b"), result("b")]), &before[..]),
            (json!([says("user", "Hi"), call("a")]), &[]),
        ] {
            let why = told(input.clone(), before).unwrap_err();
            assert_eq!(why, "No tool output found for function call a.", "{input}");
        }
        assert!(told(json!([result("a")]), &before[..1]).unwrap_err().starts_with("No tool call found"));
        assert!(told(json!([call("")]), &[]).unwrap_err().contains("call_id"));
        assert!(told(json!([]), &before[..1]).unwrap_err().contains("empty"));
    }

    #[test]
    fn an_item_leads_back_to_its_answer() {
        assert_eq!(owner("msg_01ab"), Some(("resp_01ab".into(), None)));
        assert_eq!(owner("fc_01ab_2"), Some(("resp_01ab".into(), Some(2))));
        assert_eq!((owner("fc_01ab"), owner("fc_01ab_x"), owner("rs_1"), owner("")), (None, None, None, None));
    }
}
