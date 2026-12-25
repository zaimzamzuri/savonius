//! What tools have said before, to read on in it. A result can be longer than a model gets to see, and later it is cut once
//! more, to make room. The whole of it is kept all the same, so nobody has to do the same thing again to see the rest.

use crate::crew::Crew;
use crate::toolbox::{FROM_OUTSIDE, Offer, Scope};
use domain::chat::{Message, Role};
use serde_json::{Value, json};
use std::collections::HashMap;
use store::{Result, optional, params};
use tools::{Access, Category, Failure, SideEffect};

/// The tool that reads on. It goes along with every tool whose results can be long.
pub const READ_ON: &str = "read_result";

/// So many letters come at once.
const PAGE: usize = 12_000;
/// Longer lines are broken up, or a page without line breaks could only be read whole or not at all.
const ROW: usize = 800;
const PLACES: usize = 40;

/// The name under which the result of a call is found again. It is short, because models have to write it.
pub fn name_of(execution_id: &str) -> &str {
    execution_id.get(execution_id.len().saturating_sub(8)..).unwrap_or(execution_id)
}

/// What stands below a result when some of it is missing.
pub fn only_a_part(kept_as: Option<&str>) -> String {
    let how = match kept_as {
        Some(name) => format!("{READ_ON} with the id {name} shows the rest."),
        None => "Use the tool again if you need more of it.".into(),
    };
    format!("\n[This is only a part. {how}]")
}

/// How the words begin that stand in for a result for which there was no room at all.
const WAITS: &str = "[Not shown yet, ";

/// Says that a result has to wait until there is room for it, and how to get it then.
pub fn not_shown(tool: &str, kept_as: Option<&str>) -> String {
    let how = match kept_as {
        Some(name) => format!("Then read this one: {READ_ON} with the id {name}."),
        None => format!("Then use {tool} for this one once more."),
    };
    format!(
        "{WAITS}because there was no room for it beside the other results. Write down now what you need from those, because they go when the next ones come. {how}]"
    )
}

pub fn has_to_wait(m: &Message) -> bool {
    m.role == Role::Tool && m.text().starts_with(WAITS)
}

/// The calls among these for whose results there was no room, with the names under which some of them are kept.
pub fn waiting(steps: &[Message]) -> HashMap<&str, Option<&str>> {
    let waits = steps.iter().filter(|m| has_to_wait(m));
    waits.filter_map(|m| Some((m.tool_call_id.as_deref()?, m.kept_as.as_deref()))).collect()
}

pub fn offer() -> Offer {
    Offer {
        name: READ_ON.into(),
        title: "Read on in a long result".into(),
        description: "Reads on in what a tool said before, when you only got a part of it. Better than using that tool again. Give the id that stands below the result, and a line to start from or words to look for.".into(),
        category: Category::Documents,
        access: Access::Free,
        side_effect: SideEffect::ReadOnly,
        timeout_ms: 10_000,
        idempotent: true,
        needs_project: false,
        returns: "Lines of the result.".into(),
        source: "built in".into(),
        input: json!({ "type": "object", "required": ["id"], "additionalProperties": false, "properties": {
            "id": { "type": "string", "description": "The id that stands below the result." },
            "start_line": { "type": "integer", "minimum": 1, "description": "The first line to read." },
            "find": { "type": "string", "description": "Only the lines with these words." } } }),
    }
}

/// Whether there can be anything to read on in when these are the tools.
pub fn has_long(offers: &[Offer]) -> bool {
    let short = |o: &Offer| matches!(o.category, Category::Agents | Category::Utilities);
    offers.iter().any(|o| !short(o) && o.name != READ_ON && o.name != "read_attachment")
}

/// A part of a long text, and one line about it for the user: from the line `start_line` on, or the lines with the words
/// `find`.
pub fn part(text: &str, args: &Value) -> tools::Result<(String, String)> {
    let rows: Vec<&str> = text.lines().flat_map(broken_up).collect();
    let (all, start) = (rows.len(), args["start_line"].as_u64().unwrap_or(1).max(1) as usize);
    if start > all.max(1) {
        return Err(Failure::invalid(format!("It has only {all} lines.")));
    }
    let words = args["find"].as_str().unwrap_or("").trim();
    let mut left = PAGE;
    let mut fits = |row: &str| {
        let first = left == PAGE;
        let fits = first || row.len() < left;
        left = left.saturating_sub(row.len() + 1);
        fits
    };
    if words.is_empty() {
        let shown: Vec<&str> = rows[start - 1..].iter().copied().take_while(|r| fits(r)).collect();
        let end = start - 1 + shown.len();
        let more = if end < all { format!("\n[Go on with start_line {}.]", end + 1) } else { String::new() };
        let what = format!("Lines {start} to {end} of {all}");
        return Ok((what.clone(), format!("{what}:\n{}{more}", shown.join("\n"))));
    }
    let lower = words.to_lowercase();
    let found = rows.iter().enumerate().skip(start - 1).filter(|(_, r)| r.to_lowercase().contains(&lower));
    let found: Vec<String> = found.map(|(i, r)| format!("{}: {r}", i + 1)).collect();
    let shown: Vec<&String> = found.iter().take(PLACES).take_while(|r| fits(r)).collect();
    let what = format!("{} of {all} lines with \"{words}\"", found.len());
    let text = match shown.last().and_then(|r| r.split_once(':')) {
        None => format!("None of its {all} lines has these words."),
        Some((last, _)) if shown.len() < found.len() => {
            let on = last.parse().unwrap_or(0) + 1;
            let shown = shown.iter().map(|r| r.as_str()).collect::<Vec<_>>().join("\n");
            format!("{what}:\n{shown}\n[There are more. Go on with start_line {on}.]")
        }
        _ => format!("{what}:\n{}", shown.iter().map(|r| r.as_str()).collect::<Vec<_>>().join("\n")),
    };
    Ok((what, text))
}

fn broken_up(line: &str) -> Vec<&str> {
    let (mut out, mut rest) = (Vec::new(), line);
    while rest.len() > ROW {
        let (row, more) = rest.split_at(rest.floor_char_boundary(ROW));
        out.push(row);
        rest = more;
    }
    out.push(rest);
    out
}

/// The whole result of one call.
pub struct Said {
    /// What was done, in one line.
    pub what: String,
    pub text: String,
    pub untrusted: bool,
}

struct Row {
    conversation_id: Option<String>,
    run_id: Option<String>,
    task_id: Option<String>,
    call_id: String,
    artifact_id: Option<String>,
    result: Value,
}

impl Crew {
    /// What a tool said in this conversation, also before the last question. None: nothing has this name here.
    pub fn said(&self, name: &str, scope: &Scope) -> Result<Option<Said>> {
        let sql = "SELECT conversation_id, run_id, task_id, call_id, artifact_id, result_json FROM tool_executions
             WHERE (run_id = ?1 OR conversation_id = ?2) AND substr(id, -8) = ?3 AND status = 'SUCCEEDED' LIMIT 1";
        let row = self.desk.db.read(|c| {
            optional(c.prepare_cached(sql)?.query_row(params![scope.run_id, scope.conversation_id, name], |r| {
                let result: Option<String> = r.get(5)?;
                Ok(Row {
                    conversation_id: r.get(0)?,
                    run_id: r.get(1)?,
                    task_id: r.get(2)?,
                    call_id: r.get(3)?,
                    artifact_id: r.get(4)?,
                    result: result.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(),
                })
            }))
        })?;
        let Some(row) = row else { return Ok(None) };
        let whole = row.artifact_id.as_ref().and_then(|id| self.desk.shelf.bytes(id).ok());
        let text = match whole {
            Some(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            // It was short enough to be told whole, so it stands in the conversation, or in the notes of an agent's task.
            None => match self.told_before(&row)? {
                Some(text) => text.strip_prefix(FROM_OUTSIDE).unwrap_or(&text).to_string(),
                None => row.result["text"].as_str().unwrap_or_default().to_string(),
            },
        };
        let what = row.result["what"].as_str().unwrap_or("an earlier result").to_string();
        // Unless it is certain that the words are ours, they are not.
        Ok(Some(Said { what, text, untrusted: row.result["untrusted"] != false }))
    }

    fn told_before(&self, row: &Row) -> Result<Option<String>> {
        let Some(run_id) = &row.run_id else { return Ok(None) };
        let its = |m: &Message| m.role == Role::Tool && m.tool_call_id.as_ref() == Some(&row.call_id);
        if let Some(task_id) = &row.task_id {
            let kept = self.tasks.last_checkpoint(run_id, task_id)?;
            let turn: Vec<Message> =
                kept.and_then(|k| serde_json::from_value(k["turn"].clone()).ok()).unwrap_or_default();
            return Ok(turn.iter().find(|m| its(m)).map(Message::text));
        }
        let texts: Vec<String> = self.desk.db.read(|c| {
            let sql = "SELECT content_json FROM messages WHERE conversation_id = ?1 AND run_id = ?2 AND role = 'tool'";
            let mut s = c.prepare_cached(sql)?;
            Ok(s.query_map(params![row.conversation_id, run_id], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?)
        })?;
        let messages = texts.iter().filter_map(|t| serde_json::from_str::<Message>(t).ok());
        Ok(messages.into_iter().find(its).map(|m| m.text()))
    }
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
