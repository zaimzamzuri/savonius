//! ComfyUI, which the user installs and runs themselves. The app is a remote control for it: it reads a workflow, fills in what
//! the user has written, has it made there and fetches what has come out. Nothing of ComfyUI is brought along or changed.
//! Its interface: https://docs.comfy.org/development/comfyui-server/comms_routes, and server.py of ComfyUI, read on 2026-12-28.

use crate::media::{Dial, Kind, Makes, PREVIEW, Stand};
use futures_util::StreamExt;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::Path;
use std::time::Duration;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::{client::generate_key, derive_accept_key};
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// Where it listens unless somebody has changed that.
pub const USUAL: &str = "http://127.0.0.1:8188";
/// More than any workflow that a person has put together.
const MOST_NODES: usize = 2_000;
const MOST_WORDS: usize = 64 << 20;
const MOST_FILE: usize = 1 << 30;
/// Runs of the past that are offered.
const RUNS: usize = 30;
/// How often it is asked whether it is done. How far it is comes over the open line.
const LOOKS: Duration = Duration::from_millis(1_000);
/// So often in a row it may be silent before it counts as closed.
const SILENT: u32 = 15;
const ON: &str = "on";
const OFF: &str = "off";

/// A workflow that the user has taken over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub name: String,
    pub makes: Makes,
    /// In the form in which ComfyUI takes it: nodes by their number.
    pub graph: Map<String, Value>,
    /// Where the words go, as "node/input".
    pub words: String,
    /// Every place with a seed. All of them get the same one.
    pub seeds: Vec<String>,
    /// Where the picture goes that it begins with.
    pub first: Option<String>,
    /// How the file ends that comes out.
    pub ending: String,
    pub dials: Vec<Dial>,
}

/// A value of the workflow that could be shown in the form.
#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub dial: Dial,
    /// Most people want to change this one.
    pub likely: bool,
}

/// What stands in a workflow.
#[derive(Debug, Clone, Serialize)]
pub struct Reading {
    pub makes: Makes,
    pub ending: String,
    /// Every place that takes a text, the likeliest first, with a name for the user.
    pub words: Vec<(String, String)>,
    pub seeds: Vec<String>,
    /// Every place that takes a picture.
    pub firsts: Vec<(String, String)>,
    pub values: Vec<Found>,
}

/// Something that ComfyUI has made before, with the workflow that made it.
#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub id: String,
    pub words: String,
    pub makes: Makes,
    pub at: Option<i64>,
    pub nodes: usize,
}

/// A file that has come out.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Out {
    pub filename: String,
    #[serde(default)]
    pub subfolder: String,
    #[serde(default, rename = "type")]
    pub kind: String,
}

impl Out {
    pub fn ending(&self) -> String {
        self.filename.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
    }
    fn makes(&self) -> Option<Makes> {
        match self.ending().as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" => Some(Makes::Picture),
            "mp4" | "webm" | "mov" | "mkv" => Some(Makes::Video),
            "wav" | "mp3" | "flac" | "ogg" | "opus" => Some(Makes::Music),
            _ => None,
        }
    }
}

// Reading a workflow --------------------------------------------------------------------------------

fn spot(node: &str, input: &str) -> String {
    format!("{node}/{input}")
}

fn title(node: &Value) -> &str {
    let named = node["_meta"]["title"].as_str().filter(|t| !t.trim().is_empty());
    named.or_else(|| node["class_type"].as_str()).unwrap_or_default()
}

/// "sampler_name" becomes "Sampler". What only people who know ComfyUI understand gets a name for everybody.
fn readable(input: &str) -> String {
    let input = short(input);
    let known = match input {
        "ckpt_name" | "unet_name" => "Model",
        "lora_name" => "LoRA",
        "strength_model" => "LoRA strength",
        "cfg" | "guidance" => "Guidance",
        "fps" => "Frames per second",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    let text = input.trim_end_matches("_name").replace(['_', '-'], " ");
    let mut letters = text.trim().chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_else(|| input.to_string())
}

/// A place that the user can choose. Two of the same kind often have the same title, so what stands there now comes along.
fn place_name(node: &Value, input: &str, value: &Value) -> String {
    let title = match input {
        "text" | "image" => title(node).to_string(),
        _ => format!("{}, {}", title(node), readable(input)),
    };
    match tools::short(value.as_str().unwrap_or_default(), 48) {
        now if now.is_empty() => format!("{title}: empty"),
        now => format!("{title}: {now}"),
    }
}

/// Some nodes have inputs that depend on a choice. Those are written behind it: "resize_type.width".
fn short(input: &str) -> &str {
    input.rsplit('.').next().unwrap_or(input)
}

/// The node that a wire comes from.
fn source(value: &Value) -> Option<&str> {
    match value.as_array()?.as_slice() {
        [Value::String(node), Value::Number(_)] => Some(node),
        _ => None,
    }
}

/// A workflow as ComfyUI takes it. The file for its own window looks different, and people mix the two up.
pub fn graph(given: &Value) -> Result<Map<String, Value>> {
    let given = if given["prompt"].is_object() { &given["prompt"] } else { given };
    let nodes = given.as_object().ok_or_else(|| Failure::invalid("This is not a workflow of ComfyUI."))?;
    if nodes.get("nodes").is_some_and(Value::is_array) {
        return Err(Failure::invalid(
            "This is the file for ComfyUI's own window. Open it there and take File > Export Workflow (API), or run it once there and choose it from the list here.",
        ));
    }
    let nodes: Map<String, Value> =
        nodes.iter().filter(|(_, n)| n["class_type"].is_string()).map(|(id, n)| (id.clone(), n.clone())).collect();
    if nodes.is_empty() || !nodes.values().all(|n| n["inputs"].is_object()) {
        return Err(Failure::invalid("This is not a workflow of ComfyUI."));
    }
    if nodes.len() > MOST_NODES {
        return Err(Failure::invalid(format!("A workflow may have up to {MOST_NODES} nodes.")));
    }
    Ok(nodes)
}

/// The classes of nodes in it, each once.
pub fn classes(graph: &Map<String, Value>) -> Vec<String> {
    let all: std::collections::BTreeSet<&str> = graph.values().filter_map(|n| n["class_type"].as_str()).collect();
    all.into_iter().map(str::to_string).collect()
}

/// A node that has its work done by a paid service. ComfyUI marks them itself.
pub fn paid(info: &BTreeMap<String, Value>) -> Option<&str> {
    info.iter().find(|(_, i)| i["api_node"] == true).map(|(class, _)| class.as_str())
}

/// The first place with a text on the way back from this input, such as "positive".
fn text_behind(graph: &Map<String, Value>, input: &str) -> Option<String> {
    let mut next: VecDeque<&str> = graph.values().filter_map(|n| source(&n["inputs"][input])).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    while let Some(id) = next.pop_front() {
        let Some(node) = graph.get(id).filter(|_| seen.insert(id)) else { continue };
        let inputs = node["inputs"].as_object()?;
        if let Some((name, _)) = inputs.iter().find(|(name, v)| v.is_string() && is_text(name)) {
            return Some(spot(id, name));
        }
        next.extend(inputs.values().filter_map(source));
    }
    None
}

fn is_text(input: &str) -> bool {
    ["text", "prompt", "caption", "tags", "lyrics", "string", "value"].iter().any(|t| input.contains(t))
}

fn is_seed(input: &str) -> bool {
    input == "seed" || input == "noise_seed"
}

/// What most people change. Everything else is offered too, but not ticked.
fn is_likely(input: &str) -> bool {
    const LIKELY: [&str; 13] = [
        "width",
        "height",
        "steps",
        "cfg",
        "guidance",
        "denoise",
        "length",
        "seconds",
        "fps",
        "ckpt_name",
        "unet_name",
        "lora_name",
        "strength_model",
    ];
    LIKELY.contains(&input)
}

/// What ComfyUI says about an input: its kind or its choices, and its limits.
fn known<'a>(info: &'a BTreeMap<String, Value>, node: &Value, input: &str) -> (&'a Value, &'a Value) {
    const NOTHING: (&Value, &Value) = (&Value::Null, &Value::Null);
    let class = node["class_type"].as_str().unwrap_or_default();
    let mut all = info.get(class).map_or(&Value::Null, |i| &i["input"]);
    let of = |all: &'a Value, name: &str| {
        ["required", "optional"].iter().map(|part| &all[part][name]).find(|v| v.is_array()).map(|v| (&v[0], &v[1]))
    };
    let mut place = String::new();
    for part in input.split('.') {
        let Some(found) = of(all, part) else { return NOTHING };
        place = if place.is_empty() { part.into() } else { format!("{place}.{part}") };
        if place == input {
            return found;
        }
        // What was chosen there says which inputs come behind it.
        let chosen = &node["inputs"][&place];
        let options = found.1["options"].as_array().into_iter().flatten();
        all = options.into_iter().find(|o| o["key"] == *chosen).map_or(&Value::Null, |o| &o["inputs"]);
    }
    NOTHING
}

/// Kinds of ComfyUI's own, such as a choice that brings other inputs along. Changing one of them alone would break the workflow.
fn is_special(kind: &Value) -> bool {
    kind.as_str().is_some_and(|k| k.starts_with("COMFY_"))
}

/// Only choices of the same sort as the value: a list may hold "auto" beside 8 and 10, and ComfyUI tells 8 from "8".
fn choices(kind: &Value, more: &Value, value: &Value) -> Vec<String> {
    // Newer versions write "COMBO" and keep the choices beside it.
    let all = kind.as_array().or_else(|| more["options"].as_array());
    let word = |v: &Value| match v {
        Value::String(text) => value.is_string().then(|| text.clone()),
        Value::Number(number) => value.is_number().then(|| number.to_string()),
        _ => None,
    };
    all.into_iter().flatten().filter_map(word).collect()
}

fn dial(name: &str, spot: String, value: &Value, kind: &Value, more: &Value) -> Option<Dial> {
    if is_special(kind) {
        return None;
    }
    let choices = choices(kind, more, value);
    let mut out = Dial {
        id: String::new(),
        name: name.to_string(),
        note: String::new(),
        kind: Kind::Text,
        usual: value.clone(),
        least: None,
        most: None,
        step: None,
        choices: vec![],
        none: String::new(),
        goes: spot,
        adds: BTreeMap::new(),
        first: false,
    };
    match value {
        Value::Bool(on) => {
            out.kind = Kind::Choice;
            out.choices = vec![ON.into(), OFF.into()];
            out.usual = json!(if *on { ON } else { OFF });
        }
        Value::String(text) if !choices.is_empty() => {
            out.kind = Kind::Choice;
            out.choices = choices;
            // The file may be gone since then. ComfyUI says so itself when it is asked for.
            if !out.choices.contains(text) {
                out.choices.insert(0, text.clone());
            }
        }
        Value::String(text) => {
            let long = more["multiline"].as_bool().unwrap_or(false) || text.contains('\n');
            out.kind = if long { Kind::Lines } else { Kind::Text };
        }
        Value::Number(number) if !choices.is_empty() => {
            out.kind = Kind::Choice;
            out.choices = choices;
            out.usual = json!(number.to_string());
        }
        Value::Number(number) => {
            let whole = kind == "INT" || kind != "FLOAT" && number.is_i64();
            out.kind = if whole { Kind::Whole } else { Kind::Number };
            (out.least, out.most) = (more["min"].as_f64(), more["max"].as_f64());
            // A step of 8 for a width is meant. One of 0 or below is not.
            out.step = more["step"].as_f64().filter(|s| *s > 0.0);
        }
        _ => return None,
    }
    Some(out)
}

/// Names for the values that a program can use as well: "width", and "width_2" for the second one.
fn name_them(all: &mut [Found]) {
    let mut taken: HashSet<String> = ["words", "path", "seed", "first"].map(String::from).into();
    for found in all {
        let input = found.dial.goes.rsplit(['/', '.']).next().unwrap_or_default();
        let plain: String =
            input.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
        let plain = if plain.trim_matches('_').is_empty() { "value".to_string() } else { plain };
        let mut id = plain.clone();
        let mut n = 2;
        while !taken.insert(id.clone()) {
            id = format!("{plain}_{n}");
            n += 1;
        }
        found.dial.id = id;
    }
}

/// Finds out what can be set in a workflow. `info`: what ComfyUI says about each class of nodes. `out`: what it made before.
pub fn read(graph: &Map<String, Value>, info: &BTreeMap<String, Value>, out: &[Out]) -> Result<Reading> {
    let (mut words, mut seeds, mut firsts, mut values) = (vec![], vec![], vec![], vec![]);
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for node in graph.values() {
        for (input, value) in node["inputs"].as_object().into_iter().flatten() {
            if !value.is_array() && !value.is_object() {
                *names.entry(readable(input)).or_default() += 1;
            }
        }
    }
    let unwanted = text_behind(graph, "negative");
    for (id, node) in graph {
        let class = node["class_type"].as_str().unwrap_or_default();
        for (whole, value) in node["inputs"].as_object().into_iter().flatten() {
            let (place, (kind, more), input) = (spot(id, whole), known(info, node, whole), short(whole));
            if is_seed(input) && value.is_number() {
                seeds.push(place);
                continue;
            }
            // Whether the seed changes after a run is a matter of ComfyUI's window.
            if input == "control_after_generate" {
                continue;
            }
            if value.is_string()
                && (more["image_upload"].as_bool() == Some(true) || class == "LoadImage" && input == "image")
            {
                firsts.push((place, place_name(node, input, value)));
                continue;
            }
            let plain = readable(input);
            let several = names.get(&plain).is_some_and(|n| *n > 1);
            let mut name = if several { format!("{plain} ({})", title(node)) } else { plain };
            if unwanted.as_ref() == Some(&place) {
                name = "What it should not show".into();
            }
            if value.is_string() && choices(kind, more, value).is_empty() && is_text(input) && !is_special(kind) {
                words.push((place.clone(), place_name(node, input, value)));
            }
            let Some(mut dial) = dial(&name, place.clone(), value, kind, more) else { continue };
            // At 1 it begins from nothing, and there is no reason to change that.
            let likely = is_likely(input) && !(input == "denoise" && value.as_f64() == Some(1.0))
                || unwanted.as_ref() == Some(&place);
            dial.first = matches!(input, "width" | "height" | "length" | "seconds");
            values.push(Found { dial, likely });
        }
    }
    let wanted = text_behind(graph, "positive");
    // The likeliest place first: what the "positive" wire leads to, and never the one for what is not wanted.
    words.sort_by_key(|(place, _)| (wanted.as_ref() != Some(place), unwanted.as_ref() == Some(place)));
    if words.is_empty() {
        return Err(Failure::invalid(
            "There is no place for words in this workflow. It needs a node with a text, such as CLIP Text Encode.",
        ));
    }
    values.sort_by_key(|f| (!f.likely, !f.dial.first));
    name_them(&mut values);
    let (makes, ending) = kind_of(graph, out);
    Ok(Reading { makes, ending, words, seeds, firsts, values })
}

/// What it makes: seen from what has come out, or else from the nodes that save something.
fn kind_of(graph: &Map<String, Value>, out: &[Out]) -> (Makes, String) {
    if let Some((makes, file)) = best(out).first().and_then(|o| Some((o.makes()?, o))) {
        return (makes, file.ending());
    }
    let any = |parts: &[&str]| {
        graph.values().filter_map(|n| n["class_type"].as_str()).any(|c| parts.iter().any(|p| c.contains(p)))
    };
    if any(&["SaveVideo", "VideoCombine"]) {
        (Makes::Video, "mp4".into())
    } else if any(&["SaveWEBM"]) {
        (Makes::Video, "webm".into())
    } else if any(&["SaveAudioMP3"]) {
        (Makes::Music, "mp3".into())
    } else if any(&["SaveAudio"]) {
        (Makes::Music, "flac".into())
    } else {
        (Makes::Picture, "png".into())
    }
}

/// The files that count: what was saved, and only if there is nothing of that, what was only shown.
fn best(out: &[Out]) -> Vec<Out> {
    let known: Vec<&Out> = out.iter().filter(|o| o.makes().is_some()).collect();
    let saved: Vec<Out> = known.iter().filter(|o| o.kind == "output").map(|o| (*o).clone()).collect();
    if saved.is_empty() { known.into_iter().cloned().collect() } else { saved }
}

/// Every file in what the nodes say about their results, whatever they call the list: "images", "gifs", "audio".
fn files(outputs: &Value) -> Vec<Out> {
    let lists = outputs.as_object().into_iter().flat_map(|o| o.values()).filter_map(Value::as_object);
    let all = lists.flat_map(|node| node.values()).filter_map(Value::as_array).flatten();
    all.filter_map(|f| serde_json::from_value(f.clone()).ok()).collect()
}

// Filling it in -------------------------------------------------------------------------------------

/// A value of the form, in the kind that stood there before.
fn like(old: &Value, new: Value) -> Value {
    match (old, &new) {
        (Value::Bool(_), Value::String(text)) => json!(text == ON),
        (Value::Number(_), Value::String(text)) => {
            serde_json::from_str::<Value>(text).ok().filter(Value::is_number).unwrap_or(new)
        }
        _ => new,
    }
}

fn put(graph: &mut Map<String, Value>, place: &str, value: Value) -> Result<()> {
    let slot = place.split_once('/').and_then(|(node, input)| graph.get_mut(node)?.get_mut("inputs")?.get_mut(input));
    let slot =
        slot.ok_or_else(|| Failure::invalid("This workflow has changed. Take it over from ComfyUI once more."))?;
    *slot = like(slot, value);
    Ok(())
}

impl Flow {
    /// Every place that is named has to be there.
    pub fn check(&self) -> Result<()> {
        let mut trial = self.graph.clone();
        let places = [&self.words].into_iter().chain(&self.seeds).chain(&self.first);
        places.chain(self.dials.iter().map(|d| &d.goes)).try_for_each(|p| put(&mut trial, p, Value::Null))
    }

    pub fn filled(&self, words: &str, values: &Map<String, Value>, seed: u32, first: Option<&str>) -> Result<Value> {
        let mut graph = self.graph.clone();
        put(&mut graph, &self.words, json!(words))?;
        for dial in &self.dials {
            if let Some(value) = values.get(&dial.id) {
                put(&mut graph, &dial.goes, value.clone())?;
            }
        }
        for place in &self.seeds {
            put(&mut graph, place, json!(seed))?;
        }
        if let (Some(place), Some(name)) = (&self.first, first) {
            put(&mut graph, place, json!(name))?;
        }
        Ok(Value::Object(graph))
    }
}

// Talking to it -------------------------------------------------------------------------------------

pub struct Comfy {
    client: Client,
    /// For the open line, which only works with the older kind of HTTP.
    line: Client,
    base: String,
}

type Line = WebSocketStream<reqwest::Upgraded>;

fn stopped() -> Failure {
    Failure::new(FailureKind::Cancelled, "Stopped.")
}

/// What a "no" of ComfyUI says, in one line.
fn reason(said: &Value) -> String {
    let nodes = said["node_errors"].as_object().into_iter().flat_map(|n| n.values());
    let all = nodes.flat_map(|n| {
        let class = n["class_type"].as_str().unwrap_or_default().to_string();
        n["errors"].as_array().into_iter().flatten().map(move |e| {
            let (what, more) = (e["message"].as_str().unwrap_or_default(), e["details"].as_str().unwrap_or_default());
            format!("{class}: {what} {more}").trim().to_string()
        })
    });
    let all: Vec<String> = all.take(3).collect();
    let text =
        if all.is_empty() { said["error"]["message"].as_str().unwrap_or_default().into() } else { all.join(". ") };
    tools::short(&text, 600)
}

impl Comfy {
    pub fn new(user_agent: &str, address: &str) -> Result<Self> {
        let usual = || {
            let client =
                Client::builder().user_agent(user_agent).redirect(reqwest::redirect::Policy::none()).no_proxy();
            client.connect_timeout(Duration::from_secs(4))
        };
        let own = |e: reqwest::Error| Failure::failed(e.to_string());
        Ok(Self {
            client: usual().build().map_err(own)?,
            line: usual().http1_only().build().map_err(own)?,
            base: address.trim().trim_end_matches('/').to_string(),
        })
    }

    pub fn address(&self) -> &str {
        &self.base
    }

    fn silent(&self) -> Failure {
        Failure::new(
            FailureKind::NotFound,
            format!("ComfyUI does not answer at {}. Start it, then try again.", self.base),
        )
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response> {
        request.send().await.map_err(|e| {
            tracing::debug!("ComfyUI: {e}");
            self.silent()
        })
    }

    /// Reads an answer, but never more than there is room for.
    async fn whole(&self, answer: Response, most: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut parts = answer.bytes_stream();
        while let Some(part) = parts.next().await {
            let part = part.map_err(|_| self.silent())?;
            if out.len() + part.len() > most {
                return Err(Failure::failed("What ComfyUI sent is too large."));
            }
            out.extend_from_slice(&part);
        }
        Ok(out)
    }

    async fn ask(&self, path: &str) -> Result<Value> {
        let answer =
            self.send(self.client.get(format!("{}{path}", self.base)).timeout(Duration::from_secs(30))).await?;
        let status = answer.status();
        let bytes = self.whole(answer, MOST_WORDS).await?;
        let said = serde_json::from_slice(&bytes).ok().filter(|_| status.is_success());
        said.ok_or_else(|| {
            Failure::failed(format!("What answers at {} does not seem to be ComfyUI ({}).", self.base, status.as_u16()))
        })
    }

    async fn tell(&self, path: &str, what: &Value) -> Result<Response> {
        self.send(self.client.post(format!("{}{path}", self.base)).json(what).timeout(Duration::from_secs(60))).await
    }

    /// Its version, and the card that it uses.
    pub async fn about(&self) -> Result<(String, String)> {
        let said = self.ask("/system_stats").await?;
        let version = said["system"]["comfyui_version"].as_str();
        let version = version.ok_or_else(|| {
            Failure::failed(format!("What answers at {} is another program, not ComfyUI.", self.base))
        })?;
        Ok((version.to_string(), said["devices"][0]["name"].as_str().unwrap_or_default().to_string()))
    }

    /// What it has made since it was started, the newest first.
    pub async fn runs(&self) -> Result<Vec<Run>> {
        let said = self.ask(&format!("/history?max_items={RUNS}")).await?;
        let all = said.as_object().into_iter().flatten().filter_map(|(id, run)| {
            let graph = graph(&run["prompt"][2]).ok()?;
            let out = files(&run["outputs"]);
            let words = text_behind(&graph, "positive").and_then(|p| {
                let (node, input) = p.split_once('/')?;
                Some(graph.get(node)?["inputs"][input].as_str()?.to_string())
            });
            Some(Run {
                id: id.clone(),
                words: tools::short(&words.unwrap_or_default(), 200),
                makes: kind_of(&graph, &out).0,
                at: run["prompt"][3]["create_time"].as_i64(),
                nodes: graph.len(),
            })
        });
        let mut all: Vec<Run> = all.collect();
        all.sort_by_key(|r| std::cmp::Reverse(r.at));
        Ok(all)
    }

    async fn past(&self, id: &str) -> Result<Option<Value>> {
        let mut said = self.ask(&format!("/history/{id}")).await?;
        Ok(said.get_mut(id).map(Value::take))
    }

    /// The workflow of a run, and what came out of it.
    pub async fn run(&self, id: &str) -> Result<(Map<String, Value>, Vec<Out>)> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(Failure::invalid("There is no such run."));
        }
        let gone = || {
            Failure::new(FailureKind::NotFound, "ComfyUI no longer knows this run. It forgets them when it is closed.")
        };
        let run = self.past(id).await?.ok_or_else(gone)?;
        Ok((graph(&run["prompt"][2])?, files(&run["outputs"])))
    }

    /// What it knows about these classes of nodes. One that is not installed is missing in the answer.
    pub async fn info(&self, classes: &[String]) -> Result<BTreeMap<String, Value>> {
        let all = self.ask("/object_info").await?;
        Ok(classes.iter().filter_map(|c| Some((c.clone(), all.get(c)?.clone()))).collect())
    }

    /// Gives it a picture, and comes back with the name under which it knows it.
    async fn upload(&self, name: &str, bytes: &[u8]) -> Result<String> {
        let line = format!("----{}", tools::hash(name.as_bytes()));
        let mut body = format!(
            "--{line}\r\ncontent-disposition: form-data; name=\"image\"; filename=\"{name}\"\r\ncontent-type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{line}--\r\n").as_bytes());
        let request = self.client.post(format!("{}/upload/image", self.base)).timeout(Duration::from_secs(120));
        let answer = self
            .send(request.header("content-type", format!("multipart/form-data; boundary={line}")).body(body))
            .await?;
        let said: Value = serde_json::from_slice(&self.whole(answer, MOST_WORDS).await?).unwrap_or_default();
        let name = said["name"].as_str().ok_or_else(|| Failure::failed("ComfyUI did not take the picture."))?;
        Ok(match said["subfolder"].as_str().filter(|s| !s.is_empty()) {
            Some(folder) => format!("{folder}/{name}"),
            None => name.to_string(),
        })
    }

    /// The line over which it says how far it is. It also works without, only not as nicely.
    async fn listen(&self, client: &str) -> Option<Line> {
        let key = generate_key();
        let request = self.line.get(format!("{}/ws?clientId={client}", self.base)).timeout(Duration::from_secs(8));
        let request = request.header("connection", "Upgrade").header("upgrade", "websocket");
        let request = request.header("sec-websocket-version", "13").header("sec-websocket-key", &key);
        let answer = request.send().await.ok()?;
        let right =
            answer.headers().get("sec-websocket-accept").is_some_and(|a| a == &derive_accept_key(key.as_bytes()));
        if answer.status() != StatusCode::SWITCHING_PROTOCOLS || !right {
            return None;
        }
        let config = WebSocketConfig::default().max_message_size(Some(64 << 20)).max_frame_size(Some(64 << 20));
        Some(WebSocketStream::from_raw_socket(answer.upgrade().await.ok()?, Role::Client, Some(config)).await)
    }

    /// Takes one job back, and leaves everything alone that the user has started there.
    async fn take_back(&self, id: &str) {
        let _ = self.tell("/queue", &json!({ "delete": [id] })).await;
        // Older versions stop whatever is running, so it is only said when that is ours.
        let queue = self.ask("/queue").await.unwrap_or_default();
        let ours = queue["queue_running"].as_array().is_some_and(|all| all.iter().any(|job| job[1] == id));
        if ours {
            let _ = self.tell("/interrupt", &json!({ "prompt_id": id })).await;
        }
    }

    /// Asks it to give the memory of the card back, unless the user is having something made there.
    pub async fn leave(&self) {
        let queue = self.ask("/queue").await.unwrap_or_default();
        let busy =
            ["queue_running", "queue_pending"].iter().any(|q| queue[*q].as_array().is_none_or(|all| !all.is_empty()));
        if busy {
            return;
        }
        let _ = self.tell("/free", &json!({ "unload_models": true, "free_memory": true })).await;
    }

    async fn fetch(&self, file: &Out) -> Result<Vec<u8>> {
        let query = [("filename", &file.filename), ("subfolder", &file.subfolder), ("type", &file.kind)];
        let url = reqwest::Url::parse_with_params(&format!("{}/view", self.base), query).map_err(|_| self.silent())?;
        let answer = self.send(self.client.get(url)).await?;
        if !answer.status().is_success() {
            return Err(Failure::failed("ComfyUI made it, but the file could not be fetched."));
        }
        self.whole(answer, MOST_FILE).await
    }

    /// Has a workflow made, from the order to the files. `client`: a name for this job. `work`: a folder for the preview.
    pub async fn make(
        &self,
        flow: &Flow,
        words: &str,
        values: &Map<String, Value>,
        seed: u32,
        first: Option<(&str, &[u8])>,
        client: &str,
        work: &Path,
        cancel: &CancellationToken,
        told: &(dyn Fn(Stand) + Send + Sync),
    ) -> Result<Vec<(String, Vec<u8>)>> {
        let start = async {
            let first = match first {
                Some((name, bytes)) => Some(self.upload(name, bytes).await?),
                None => None,
            };
            let graph = flow.filled(words, values, seed, first.as_deref())?;
            let line = self.listen(client).await;
            Ok::<_, Failure>((graph, line))
        };
        let (graph, mut line) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(stopped()),
            out = start => out?,
        };
        // From here on it may be working on it, so a stop has to be told.
        // Without being asked it shows no picture so far, unless the user has started it with an option for that.
        let order = json!({ "prompt": graph, "client_id": client, "extra_data": { "preview_method": "auto" } });
        let answer = self.tell("/prompt", &order).await?;
        let good = answer.status().is_success();
        let said: Value = serde_json::from_slice(&self.whole(answer, MOST_WORDS).await?).unwrap_or_default();
        let Some(id) = said["prompt_id"].as_str().filter(|_| good) else {
            let why = reason(&said);
            return Err(Failure::failed(format!("ComfyUI did not take the workflow. {why}").trim().to_string()));
        };
        told(Stand { what: "loading", share: 0.0 });
        let done = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            done = self.follow(id, &mut line, work, told) => Some(done),
        };
        let Some(done) = done else {
            self.take_back(id).await;
            return Err(stopped());
        };
        let files = best(&done?);
        if files.is_empty() {
            return Err(Failure::failed("The workflow ended without a file. It needs a node that saves its result."));
        }
        told(Stand { what: "finishing", share: 1.0 });
        let mut out = Vec::new();
        for file in &files {
            let bytes = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(stopped()),
                bytes = self.fetch(file) => bytes?,
            };
            out.push((file.ending(), bytes));
        }
        Ok(out)
    }

    /// Waits until it is done. What counts is ComfyUI's own list; the line only says how far it is.
    async fn follow(
        &self,
        id: &str,
        line: &mut Option<Line>,
        work: &Path,
        told: &(dyn Fn(Stand) + Send + Sync),
    ) -> Result<Vec<Out>> {
        let mut looks = tokio::time::interval(LOOKS);
        looks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut silent = 0;
        loop {
            let heard = async {
                match line.as_mut() {
                    Some(line) => line.next().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = looks.tick() => match self.past(id).await {
                    Ok(Some(run)) => return ended(&run),
                    Ok(None) => silent = 0,
                    Err(e) => {
                        silent += 1;
                        if silent >= SILENT {
                            return Err(Failure::failed(format!("ComfyUI was closed, or it hangs. {}", e.message)));
                        }
                    }
                },
                heard = heard => match heard {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(stand) = serde_json::from_str(&text).ok().and_then(|v| progress(&v, id)) {
                            told(stand);
                        }
                    }
                    Some(Ok(Message::Binary(bytes))) => {
                        if let Some(picture) = preview(&bytes) {
                            let _ = std::fs::write(work.join(PREVIEW), picture);
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => *line = None,
                },
            }
        }
    }
}

fn progress(said: &Value, id: &str) -> Option<Stand> {
    let data = &said["data"];
    if data["prompt_id"] != id {
        return None;
    }
    match said["type"].as_str()? {
        "progress" => {
            let (value, most) = (data["value"].as_f64()?, data["max"].as_f64()?);
            // Many small nodes count to one. That says nothing about the whole.
            (most > 1.0).then(|| Stand { what: "making", share: (value / most).clamp(0.0, 1.0) })
        }
        _ => None,
    }
}

/// The picture so far: four bytes say what kind of message it is, four more what kind of picture.
fn preview(bytes: &[u8]) -> Option<&[u8]> {
    let (kind, rest) = bytes.split_first_chunk::<4>()?;
    let (_, picture) = rest.split_first_chunk::<4>()?;
    (u32::from_be_bytes(*kind) == 1 && !picture.is_empty()).then_some(picture)
}

fn ended(run: &Value) -> Result<Vec<Out>> {
    if run["status"]["status_str"] != "error" {
        return Ok(files(&run["outputs"]));
    }
    let messages = run["status"]["messages"].as_array().into_iter().flatten();
    let mut last = Failure::failed("ComfyUI could not make it. Its own window says more.");
    for message in messages {
        match message[0].as_str() {
            Some("execution_interrupted") => {
                return Err(Failure::new(FailureKind::Cancelled, "It was stopped in ComfyUI."));
            }
            Some("execution_error") => {
                let (node, why) = (&message[1]["node_type"], &message[1]["exception_message"]);
                let (node, why) = (node.as_str().unwrap_or("A node"), why.as_str().unwrap_or_default().trim());
                last = Failure::failed(tools::short(&format!("ComfyUI could not make it. {node}: {why}"), 600));
            }
            _ => {}
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The workflow that ComfyUI starts with, in the form for other programs.
    fn usual() -> Value {
        json!({
            "3": { "class_type": "KSampler", "_meta": { "title": "KSampler" }, "inputs": {
                "seed": 5, "steps": 20, "cfg": 8.0, "sampler_name": "euler", "denoise": 1,
                "model": ["4", 0], "positive": ["6", 0], "negative": ["7", 0], "latent_image": ["5", 0] } },
            "4": { "class_type": "CheckpointLoaderSimple", "inputs": { "ckpt_name": "small.safetensors" } },
            "5": { "class_type": "EmptyLatentImage", "inputs": { "width": 512, "height": 512, "batch_size": 1 } },
            "7": { "class_type": "CLIPTextEncode", "inputs": { "text": "watermark", "clip": ["4", 1] } },
            "6": { "class_type": "CLIPTextEncode", "inputs": { "text": "a bottle", "clip": ["4", 1] } },
            "9": { "class_type": "SaveImage", "inputs": { "filename_prefix": "ComfyUI", "images": ["8", 0] } },
            "8": { "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["4", 2] } },
        })
    }

    fn info() -> BTreeMap<String, Value> {
        let all = json!({
            "KSampler": { "input": { "required": {
                "steps": ["INT", { "min": 1, "max": 10000 }],
                "cfg": ["FLOAT", { "min": 0.0, "max": 100.0, "step": 0.1 }],
                "denoise": ["FLOAT", { "min": 0.0, "max": 1.0, "step": 0.01 }],
                "sampler_name": [["euler", "heun"]] } } },
            "CheckpointLoaderSimple": { "input": { "required": { "ckpt_name": ["COMBO", { "options": ["large.safetensors"] }] } } },
            "EmptyLatentImage": { "input": { "required": { "width": ["INT", { "min": 16, "max": 16384, "step": 8 }] } } },
        });
        serde_json::from_value(all).unwrap()
    }

    #[test]
    fn a_workflow_says_what_can_be_set() {
        let graph = graph(&usual()).unwrap();
        let found = read(&graph, &info(), &[]).unwrap();
        assert_eq!((found.makes, found.ending.as_str()), (Makes::Picture, "png"));
        assert_eq!(found.words.iter().map(|w| w.0.as_str()).collect::<Vec<_>>(), ["6/text", "7/text"]);
        // Both nodes have the same title there.
        assert_eq!((&*found.words[0].1, &*found.words[1].1), ("CLIPTextEncode: a bottle", "CLIPTextEncode: watermark"));
        assert_eq!((found.seeds, found.firsts.len()), (vec!["3/seed".to_string()], 0));
        let of = |place: &str| found.values.iter().find(|f| f.dial.goes == place).unwrap();
        let width = of("5/width");
        assert_eq!((width.dial.id.as_str(), width.dial.kind, width.dial.step), ("width", Kind::Whole, Some(8.0)));
        assert!(width.likely && width.dial.first && !of("9/filename_prefix").likely);
        assert_eq!(of("3/denoise").dial.kind, Kind::Number, "ComfyUI knows better than the 1 that stands there");
        assert!(!of("3/denoise").likely && of("3/cfg").likely);
        assert_eq!(
            (of("4/ckpt_name").dial.name.as_str(), of("3/sampler_name").dial.name.as_str()),
            ("Model", "Sampler")
        );
        assert_eq!(of("3/sampler_name").dial.choices, ["euler", "heun"]);
        assert_eq!(of("4/ckpt_name").dial.choices, ["small.safetensors", "large.safetensors"]);
        assert_eq!((of("7/text").dial.name.as_str(), of("7/text").likely), ("What it should not show", true));
    }

    #[test]
    fn choices_of_newer_nodes_keep_the_workflow_whole() {
        let mut given = usual();
        given["10"] =
            json!({ "class_type": "SaveVideo", "inputs": { "video": ["11", 0], "format": "mp4", "format.crf": 18.0 } });
        given["11"] =
            json!({ "class_type": "CreateVideo", "inputs": { "images": ["8", 0], "bit_depth": "auto", "tiles": 8 } });
        let mut info = info();
        let own = json!([{ "key": "auto", "inputs": {} }, { "key": "mp4", "inputs": { "optional": { "crf": ["FLOAT", { "min": 0, "max": 51 }] } } }]);
        info.insert(
            "SaveVideo".into(),
            json!({ "input": { "required": { "format": ["COMFY_DYNAMICCOMBO_V3", { "options": own }] } } }),
        );
        let mixed = json!({ "bit_depth": ["COMBO", { "options": ["auto", 8, 10] }], "tiles": ["COMBO", { "options": ["none", 4, 8] }] });
        info.insert("CreateVideo".into(), json!({ "input": { "optional": mixed } }));
        let found = read(&graph(&given).unwrap(), &info, &[]).unwrap();
        let of = |place: &str| found.values.iter().find(|f| f.dial.goes == place).map(|f| &f.dial);
        assert!(of("10/format").is_none(), "another choice there needs other inputs");
        let crf = of("10/format.crf").unwrap();
        assert_eq!((crf.id.as_str(), crf.name.as_str(), crf.most), ("crf", "Crf", Some(51.0)));
        assert_eq!(of("11/bit_depth").unwrap().choices, ["auto"], "a \"8\" would be refused");
        let tiles = of("11/tiles").unwrap();
        assert_eq!((tiles.kind, tiles.choices.join(" "), &tiles.usual), (Kind::Choice, "4 8".into(), &json!("8")));
        assert_eq!(like(&json!(8), json!("4")), json!(4));
    }

    #[test]
    fn words_values_and_seed_go_where_they_belong() {
        let graph = graph(&usual()).unwrap();
        let found = read(&graph, &info(), &[]).unwrap();
        let dials = found.values.into_iter().map(|f| f.dial).filter(|d| d.id == "width" || d.id == "cfg").collect();
        let (words, seeds) = (found.words[0].0.clone(), found.seeds);
        let flow = Flow {
            id: "flow_1".into(),
            name: "Usual".into(),
            makes: found.makes,
            graph,
            words,
            seeds,
            first: None,
            ending: found.ending,
            dials,
        };
        flow.check().unwrap();
        let values = json!({ "width": 768, "cfg": 2.5 });
        let out = flow.filled("A \"red\" fox", values.as_object().unwrap(), 7, None).unwrap();
        assert_eq!(
            (&out["6"]["inputs"]["text"], &out["7"]["inputs"]["text"]),
            (&json!("A \"red\" fox"), &json!("watermark"))
        );
        assert_eq!((&out["5"]["inputs"]["width"], &out["5"]["inputs"]["height"]), (&json!(768), &json!(512)));
        assert_eq!((&out["3"]["inputs"]["seed"], &out["3"]["inputs"]["cfg"]), (&json!(7), &json!(2.5)));
        let lost = Flow { words: "66/text".into(), ..flow };
        assert!(lost.check().unwrap_err().message.contains("once more"));
    }

    #[test]
    fn other_files_are_told_apart() {
        let why = |v: Value| graph(&v).unwrap_err().message;
        assert!(why(json!({ "nodes": [], "links": [] })).contains("Export Workflow (API)"));
        assert!(why(json!([1, 2])).contains("not a workflow") && why(json!({ "a": 1 })).contains("not a workflow"));
        assert_eq!(graph(&json!({ "prompt": usual() })).unwrap().len(), 7);
        let mute = json!({ "1": { "class_type": "SaveImage", "inputs": { "images": ["2", 0] } } });
        assert!(
            read(&graph(&mute).unwrap(), &BTreeMap::new(), &[]).unwrap_err().message.contains("no place for words")
        );
    }

    #[test]
    fn what_was_saved_counts_more_than_what_was_shown() {
        let outputs = json!({
            "8": { "images": [{ "filename": "a.png", "subfolder": "", "type": "temp" }] },
            "9": { "gifs": [{ "filename": "b.mp4", "subfolder": "video", "type": "output" }], "text": ["done"] },
        });
        let all = files(&outputs);
        assert_eq!((all.len(), best(&all).len(), best(&all)[0].filename.as_str()), (2, 1, "b.mp4"));
        assert_eq!(kind_of(&graph(&usual()).unwrap(), &all), (Makes::Video, "mp4".to_string()));
        assert_eq!(best(&all[..1])[0].filename, "a.png");
    }

    #[test]
    fn a_no_is_told_in_plain_words() {
        let said = json!({ "error": { "message": "Prompt outputs failed validation" }, "node_errors": { "4": {
            "class_type": "CheckpointLoaderSimple", "errors": [{ "message": "Value not in list", "details": "ckpt_name: 'x' not in []" }] } } });
        assert_eq!(reason(&said), "CheckpointLoaderSimple: Value not in list ckpt_name: 'x' not in []");
        let run = json!({ "status": { "status_str": "error", "messages": [["execution_error", { "node_type": "KSampler", "exception_message": "out of memory\n" }]] } });
        assert!(ended(&run).unwrap_err().message.ends_with("KSampler: out of memory"));
        let run = json!({ "status": { "status_str": "error", "messages": [["execution_interrupted", {}]] } });
        assert_eq!(ended(&run).unwrap_err().kind, FailureKind::Cancelled);
    }

    #[test]
    fn progress_is_only_that_of_our_own_job() {
        let said =
            |id: &str, max: u32| json!({ "type": "progress", "data": { "prompt_id": id, "value": 5, "max": max } });
        assert_eq!(progress(&said("a", 20), "a").map(|s| s.share), Some(0.25));
        assert!(progress(&said("b", 20), "a").is_none() && progress(&said("a", 1), "a").is_none());
        assert_eq!(preview(&[0, 0, 0, 1, 0, 0, 0, 2, 9, 9]), Some(&[9, 9][..]));
        assert_eq!((preview(&[0, 0, 0, 3, 0, 0, 0, 2, 9]), preview(&[0, 0])), (None, None));
    }
}
