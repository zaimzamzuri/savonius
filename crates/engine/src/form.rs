//! How the steps of a job are written down for a server that cannot read them as they are. Every model reads a
//! conversation through a template of its own. What the known ones insist on is in the `providers` crate. This is for all
//! others: a server that refuses the steps another model made gets them again in another form, so that a change of model
//! never ends a job.

use domain::chat::{ChatRequest, Continuation, Message, Role};
use domain::error::{ErrorKind, ProviderError};
use domain::route::ModelRoute;
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Some servers want to see thoughts with every step of a thinking model. Steps of other models have none.
    WithThoughts,
    /// Every step in plain words, as a part of the question. There is no model that cannot read this.
    Words,
}

/// Whether the server says that it could not read the conversation. One that runs the model's own template may call that
/// a fault of its own, and llama.cpp always does.
pub fn unreadable(request: &ChatRequest, error: &ProviderError, at_home: bool) -> bool {
    const WORDS: [&str; 7] =
        ["template", "jinja", "must alternate", "tool-calls", "tool call id", "tool_call_id", "reasoning_content"];
    let about_it = || {
        let text = error.message.to_lowercase();
        at_home || WORDS.iter().any(|w| text.contains(w))
    };
    let has_steps = request.messages.iter().any(|m| !m.tool_calls.is_empty());
    has_steps && error.reached && (error.kind == ErrorKind::InvalidRequest || error.status == Some(500) && about_it())
}

impl Form {
    /// What to try after this one was refused. None: it is not about the form.
    pub fn after(now: Option<Self>, error: &ProviderError) -> Option<Self> {
        match now {
            None if error.message.to_lowercase().contains("reasoning") => Some(Self::WithThoughts),
            None | Some(Self::WithThoughts) => Some(Self::Words),
            Some(Self::Words) => None,
        }
    }

    pub fn write(self, messages: &mut [Message], route: &ModelRoute) {
        match self {
            Self::WithThoughts => {
                let own = |c: &Continuation| c.provider == route.provider_id && c.model == route.upstream_id;
                for m in messages.iter_mut().filter(|m| m.role == Role::Assistant) {
                    if !m.continuation.as_ref().is_some_and(own) {
                        let data = json!({ "reasoning_content": " " });
                        let (provider, model) = (route.provider_id.clone(), route.upstream_id.clone());
                        m.continuation = Some(Continuation { provider, model, data });
                    }
                }
            }
            Self::Words => messages.iter_mut().for_each(in_words),
        }
    }
}

fn in_words(m: &mut Message) {
    if m.role == Role::Tool {
        *m = Message::user(format!("[{} returned:]\n{}", m.tool_name.as_deref().unwrap_or("The tool"), m.text()));
    } else if !m.tool_calls.is_empty() {
        let said = m.text();
        let said = if said.trim().is_empty() { String::new() } else { format!("[You said: {}]\n", said.trim()) };
        let used: Vec<String> = m.tool_calls.iter().map(|c| format!("[You used {} {}]", c.name, c.arguments)).collect();
        *m = Message::user(format!("{said}{}", used.join("\n")));
    }
}
