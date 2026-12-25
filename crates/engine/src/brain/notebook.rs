//! The Brain as two tools for a model: write something down, and look something up.

use super::{AGENT, KINDS, Note, State, Want, a_kind};
use crate::desk::Desk;
use crate::toolbox::{Helper, Offer, Scope, Work};
use serde_json::{Value, json};
use std::sync::Arc;
use store::Error;
use tools::{Access, Category, Failure, Output, Plan, SideEffect};

pub struct Notebook(pub Arc<Desk>);

/// Tokens of notes that one look brings back.
const FOUND: u32 = 1_500;

pub fn offers() -> Vec<Offer> {
    let object = |required: &[&str], properties: Value| json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false });
    let remember = Offer {
        name: "remember".into(),
        title: "Keep a note".into(),
        description: "Keeps a short note for later conversations, such as a decision and its reason, or what the user asks you to remember. Only for things that stay true. Never for passwords and keys.".into(),
        category: Category::Utilities,
        access: Access::Free,
        side_effect: SideEffect::ChangesFiles,
        timeout_ms: 5_000,
        idempotent: true,
        needs_project: false,
        returns: "A confirmation.".into(),
        source: "built in".into(),
        input: object(
            &["kind", "text"],
            json!({ "kind": { "type": "string", "enum": KINDS, "description": "What it is." },
                    "text": { "type": "string", "maxLength": 1_000, "description": "The note in one or two sentences that make sense on their own." },
                    "everywhere": { "type": "boolean", "description": "True: it holds in every project, such as something about the user. Otherwise it belongs to the project of this conversation." } }),
        ),
    };
    let search = Offer {
        name: "search_notes".into(),
        title: "Look into the notes".into(),
        description: "Finds notes from earlier conversations: facts, decisions and lessons. Those that fit the question best are in your instructions already, so use it when you need more than that.".into(),
        side_effect: SideEffect::None,
        returns: "Notes, the best first.".into(),
        input: object(&["query"], json!({ "query": { "type": "string", "description": "What you want to know, with the words that probably stand there." } })),
        ..remember.clone()
    };
    vec![remember, search]
}

impl Helper for Notebook {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        offers()
    }

    fn plan(&self, name: &str, args: &Value, _: &Scope) -> tools::Result<Plan> {
        let text = |name: &str| args[name].as_str().unwrap_or("").to_string();
        let mut plan = match name {
            "remember" => Plan::new(Access::Free, format!("Keep a note: {}", text("text"))),
            _ => Plan::new(Access::Free, format!("Look for \"{}\" in the notes", text("query"))),
        };
        plan.details = args.clone();
        Ok(plan)
    }

    fn run<'a>(&'a self, name: &'a str, args: &'a Value, _: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            let desk = &self.0;
            let own = |e: Error| Failure::failed(e.to_string());
            let project = scope.project.as_ref().map(|p| p.id.as_str());
            if name == "remember" {
                let talk = scope.conversation_id.as_ref().map(|id| desk.chats.get(id)).transpose().map_err(own)?;
                let everywhere = args["everywhere"] == true;
                let why = talk.as_ref().and_then(|c| desk.why_it_waits(c, everywhere));
                let new = Note {
                    project_id: project.filter(|_| !everywhere).map(str::to_string),
                    kind: a_kind(args["kind"].as_str()).unwrap_or("note").into(),
                    text: args["text"].as_str().unwrap_or("").into(),
                    source: AGENT.into(),
                    private: scope.at_home,
                    state: if why.is_some() { State::Waiting } else { State::On },
                    why,
                    conversation_id: scope.conversation_id.clone(),
                    run_id: scope.run_id.clone(),
                    ..Default::default()
                };
                let note = desk.brain.add(new).map_err(own)?;
                desk.hub.changed("notes");
                return Ok(match note.state {
                    State::On => Output::new("Kept a note", "The note is kept."),
                    State::Waiting => Output::new(
                        "Wrote a note that waits for your yes",
                        "The note is written down. It counts as soon as the user has said yes to it, which they can do below your answer or on the page Brain.",
                    ),
                    State::Off => {
                        Output::new("Kept nothing", "The user has switched this note off, so it is not used.")
                    }
                });
            }
            let query = args["query"].as_str().unwrap_or("");
            // Private notes come along by themselves where they may, and never through a tool.
            let want = Want { project_id: project, text: query, tokens: FOUND, ..Default::default() };
            let notes = desk.notes_that_fit(&want).await.map_err(own)?;
            let list: Vec<String> = notes.iter().map(|n| format!("- ({}) {}", n.kind, n.text)).collect();
            let text = if list.is_empty() { "No note fits these words.".into() } else { list.join("\n") };
            Ok(Output { untrusted: true, ..Output::new(format!("{} notes found", list.len()), text) })
        })
    }
}
