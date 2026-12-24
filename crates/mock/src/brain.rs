//! What the practice provider says when no answer was prepared. Simple rules, no language model.

use crate::Reply;
use serde_json::{Map, Value, json};

/// The practice models. Their names belong to no real model.
pub fn models() -> Value {
    let model = |id: &str, name: &str, context: u32, output: u32, price: &str, abilities: &[&str]| {
        json!({
            "id": id, "name": name, "context_length": context,
            "architecture": { "input_modalities": ["text"], "output_modalities": ["text"] },
            "pricing": { "prompt": price, "completion": price },
            "top_provider": { "context_length": context, "max_completion_tokens": output },
            "supported_parameters": abilities, "expiration_date": null
        })
    };
    json!({ "data": [
        model("practice/swift", "Practice Swift", 32_000, 4_096, "0", &["response_format"]),
        model("practice/builder", "Practice Builder", 200_000, 16_384, "0", &["tools", "response_format", "structured_outputs"]),
        model("practice/thinker", "Practice Thinker", 1_000_000, 32_768, "0", &["tools", "response_format", "structured_outputs", "reasoning"]),
        model("practice/priced", "Practice Priced", 1_000_000, 32_768, "0.000003", &["tools", "response_format", "structured_outputs"]),
    ] })
}

fn text_of(message: &Value) -> String {
    match &message["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// The smallest value that fits a JSON schema.
pub fn fill(schema: &Value, hint: &str) -> Value {
    if let Some(first) = schema["enum"].as_array().and_then(|e| e.first()) {
        return first.clone();
    }
    let kind = match &schema["type"] {
        Value::String(s) => s.as_str(),
        Value::Array(list) => list.iter().filter_map(Value::as_str).find(|t| *t != "null").unwrap_or("string"),
        _ if schema["properties"].is_object() => "object",
        _ => "string",
    };
    match kind {
        "object" => {
            let required: Vec<&str> =
                schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let mut out = Map::new();
            for (name, inner) in schema["properties"].as_object().into_iter().flatten() {
                if required.contains(&name.as_str()) {
                    out.insert(name.clone(), fill(inner, name));
                }
            }
            Value::Object(out)
        }
        "array" => {
            let n = schema["minItems"].as_u64().unwrap_or(1).max(1);
            (0..n).map(|_| fill(&schema["items"], hint)).collect()
        }
        "integer" => schema["minimum"].as_i64().unwrap_or(1).max(1).into(),
        "number" => schema["maximum"].as_f64().unwrap_or(1.0).into(),
        "boolean" => true.into(),
        _ => format!("practice {hint}").trim().into(),
    }
}

fn has_word(text: &str, words: &[&str]) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w))
}

/// Picks a tool that fits the words of the request, if one was offered.
fn tool_for(text: &str, tools: &[&str]) -> Option<(String, Value)> {
    let offered = |name: &str| tools.contains(&name);
    let lower = text.to_lowercase();
    let quoted = text.split(['"', '`', '“', '”']).nth(1).filter(|q| !q.is_empty());
    let file = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '\\' | '_' | '-')))
        .find(|w| {
            w.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && (1..=5).contains(&ext.len())
                    && ext.chars().all(|c| c.is_ascii_alphanumeric())
                    && ext.chars().any(|c| c.is_alphabetic())
            })
        });
    if offered("calculator") && lower.chars().any(|c| c.is_ascii_digit()) && lower.contains(['+', '*', '×']) {
        let sum: String = text
            .chars()
            .filter(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '(' | ')' | '.' | ' '))
            .collect();
        let sum = sum.trim().trim_end_matches('.').to_string();
        return Some(("calculator".into(), json!({ "expression": sum })));
    }
    if offered("write_file") && has_word(&lower, &["write", "create", "save"]) && file.is_some() {
        return Some((
            "write_file".into(),
            json!({ "path": file, "content": format!("Written in practice mode.\n\n{}\n", quoted.unwrap_or(text)) }),
        ));
    }
    if offered("read_file") && file.is_some() {
        return Some(("read_file".into(), json!({ "path": file })));
    }
    if offered("search_in_files") && has_word(&lower, &["search", "find"]) && quoted.is_some() {
        return Some(("search_in_files".into(), json!({ "query": quoted })));
    }
    if offered("list_directory") && has_word(&lower, &["files", "folder", "folders", "list"]) {
        return Some(("list_directory".into(), json!({ "path": "." })));
    }
    if offered("date_time") && has_word(&lower, &["time", "date", "today"]) {
        return Some(("date_time".into(), json!({})));
    }
    None
}

/// A small plan that shows how a team works, and a check that finds nothing.
fn handover(tool: &str, tools: &[&str]) -> Value {
    if tool != "submit_plan" {
        return json!({ "ok": true, "problems": [] });
    }
    let step = |key: &str, title: &str, role: &str, objective: &str, on: &[&str], files: &[&str], done: &str| json!({ "key": key, "title": title, "role": role, "objective": objective, "depends_on": on, "files": files, "done_when": [done] });
    let tasks = if tools.contains(&"list_directory") {
        json!([
            step(
                "look",
                "Look at the project",
                "researcher",
                "List the files of the project.",
                &[],
                &[],
                "The files are listed."
            ),
            step(
                "think",
                "Think it over",
                "thinker",
                "Say in one sentence what a plan is good for.",
                &[],
                &[],
                "There is one sentence."
            ),
            step(
                "write",
                "Write a note",
                "writer",
                "Create practice-note.md with \"This note was written in practice mode.\"",
                &["look", "think"],
                &["practice-note.md"],
                "The file exists."
            ),
        ])
    } else {
        json!([
            step(
                "for",
                "What speaks for it",
                "thinker",
                "Say what speaks for the idea.",
                &[],
                &[],
                "There is an answer."
            ),
            step(
                "against",
                "What speaks against it",
                "thinker",
                "Say what speaks against the idea.",
                &[],
                &[],
                "There is an answer."
            ),
        ])
    };
    json!({ "summary": "A practice plan: two agents at the same time, then the result.", "tasks": tasks })
}

pub fn answer(body: &Value) -> Reply {
    let empty = vec![];
    let messages = body["messages"].as_array().unwrap_or(&empty);
    let last = messages.last().cloned().unwrap_or(Value::Null);
    let asked = messages.iter().rev().find(|m| m["role"] == "user").map(text_of).unwrap_or_default();
    let schema = &body["response_format"]["json_schema"]["schema"];
    if schema.is_object() {
        return Reply::Text(fill(schema, "").to_string());
    }
    if body["response_format"]["type"] == "json_object" {
        return Reply::Text(json!({ "practice": true }).to_string());
    }
    if last["role"] == "tool" {
        let result = text_of(&last);
        let lines: Vec<&str> = result.lines().take(12).collect();
        return Reply::Text(format!(
            "The tool answered. This is what came back:\n\n```\n{}\n```\n\n*Practice mode: a rule wrote this, not a language model. Connect a provider to get real answers.*",
            lines.join("\n")
        ));
    }
    let tools: Vec<&str> =
        body["tools"].as_array().into_iter().flatten().filter_map(|t| t["function"]["name"].as_str()).collect();
    if body["tool_choice"] != "none"
        && let Some((name, arguments)) = tool_for(&asked, &tools)
    {
        return Reply::Tools(vec![(name, arguments.to_string())]);
    }
    if let Some(tool) = tools.iter().find(|t| t.starts_with("submit_")) {
        return Reply::Tools(vec![(tool.to_string(), handover(tool, &tools).to_string())]);
    }
    let words = asked.split_whitespace().count();
    let short: String = asked.chars().take(160).collect();
    let text = format!(
        "This is **practice mode**. It shows how the app works before you connect a provider, and nothing leaves your computer.\n\n\
         You wrote {words} words: “{short}”.\n\n\
         What you can try here:\n\n\
         - Ask me to `list the files` of a project, or to read one of them by name.\n\
         - Ask for a sum such as `12 * (3 + 4)`.\n\
         - Press Stop while I am still writing.\n\n\
         ```js\n// Code looks like this\nconst free = routes.filter((r) => r.price === 0);\n```\n\n\
         *A rule wrote this, not a language model. Connect a provider on the Providers page to get real answers.*"
    );
    if body["model"].as_str().is_some_and(|m| m.ends_with("thinker")) {
        return Reply::Thinking {
            thought: "Reading the request, checking which rule fits, choosing the words.".repeat(3),
            text,
        };
    }
    Reply::Text(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(text: &str) -> Option<(String, Value)> {
        tool_for(text, &["calculator", "read_file", "write_file", "list_directory", "date_time", "search_in_files"])
    }

    #[test]
    fn picks_the_tool_that_fits_the_words() {
        assert_eq!(
            tool("what is 12 * (3 + 4)?").unwrap(),
            ("calculator".into(), json!({ "expression": "12 * (3 + 4)" }))
        );
        assert_eq!(tool("Please read src/main.rs.").unwrap(), ("read_file".into(), json!({ "path": "src/main.rs" })));
        assert_eq!(tool("list the files").unwrap().0, "list_directory");
        assert_eq!(tool("create notes.md with \"hello\"").unwrap().0, "write_file");
        assert_eq!(tool("tell me a story"), None);
        assert_eq!(tool_for("read a.txt", &[]), None);
    }

    #[test]
    fn fills_a_schema() {
        let schema = json!({ "type": "object", "required": ["a", "b", "c"], "properties": {
            "a": { "type": "string" }, "b": { "enum": ["x", "y"] }, "c": { "type": "array", "items": { "type": "integer" } }, "d": { "type": "string" } } });
        assert_eq!(fill(&schema, ""), json!({ "a": "practice a", "b": "x", "c": [1] }));
    }
}
