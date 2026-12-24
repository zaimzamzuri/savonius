//! Reads what people copy from the page of a tool server: the settings of another program, a command or an address.

use crate::servers::{Config, Secrets};
use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Draft {
    pub name: String,
    pub config: Config,
    pub secrets: Secrets,
}

/// Something with the shape or the name of a secret goes to the credential manager.
fn is_secret(name: &str, value: &str) -> bool {
    let name = name.to_lowercase();
    ["key", "token", "secret", "password", "passwd", "auth", "credential", "cookie"].iter().any(|w| name.contains(w))
        || domain::redact::mask(value) != value
}

/// "${env:NAME}", "${NAME}" and "$NAME" stand for a variable of this computer. Everything else in "${…}" is a question
/// of another program, so the value is still missing.
enum Given {
    Text(String),
    FromHere(String),
    Missing,
}
fn given(value: &str) -> Given {
    let inside = value.strip_prefix("${").and_then(|v| v.strip_suffix('}')).or_else(|| value.strip_prefix('$'));
    match inside {
        Some(name) => {
            let name = name.strip_prefix("env:").unwrap_or(name);
            let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if plain { Given::FromHere(name.into()) } else { Given::Missing }
        }
        None if value.contains("${input:") || (value.starts_with('<') && value.ends_with('>')) => Given::Missing,
        None => Given::Text(value.into()),
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(_) | Value::Bool(_) => v.to_string(),
        _ => String::new(),
    }
}

fn one(name: &str, v: &Map<String, Value>) -> Draft {
    let mut d = Draft { name: name.chars().take(40).collect(), ..Default::default() };
    let first = |names: &[&str]| names.iter().filter_map(|n| v.get(*n)).map(text).find(|t| !t.is_empty());
    d.config.url = first(&["url", "serverUrl", "httpUrl"]).unwrap_or_default();
    d.config.folder = first(&["cwd"]).unwrap_or_default();
    d.config.about = first(&["description"]).unwrap_or_default();
    if d.config.url.is_empty() {
        let mut line = vec![first(&["command"]).unwrap_or_default()];
        line.extend(v.get("args").and_then(Value::as_array).into_iter().flatten().map(text));
        command(&mut d.config, line);
    }
    for (name, value) in v.get("env").and_then(Value::as_object).into_iter().flatten() {
        match given(&text(value)) {
            Given::FromHere(from) if from == *name => d.config.pass_env.push(from),
            Given::Text(t) if !is_secret(name, &t) => drop(d.config.env.insert(name.clone(), t)),
            Given::Text(t) => {
                d.config.secret_env.push(name.clone());
                d.secrets.env.insert(name.clone(), t);
            }
            _ => {
                d.config.secret_env.push(name.clone());
                d.secrets.env.insert(name.clone(), String::new());
            }
        }
    }
    for (name, value) in v.get("headers").and_then(Value::as_object).into_iter().flatten() {
        let t = text(value);
        if t.contains("${") || is_secret(name, &t) {
            d.config.secret_headers.push(name.clone());
            d.secrets.headers.insert(name.clone(), if t.contains("${") { String::new() } else { t });
        } else {
            d.config.headers.insert(name.clone(), t);
        }
    }
    d
}

/// "cmd /c npx x" is only a way to write "npx x" on Windows.
fn command(c: &mut Config, mut line: Vec<String>) {
    let shell = line[0].to_lowercase();
    if ["cmd", "cmd.exe"].contains(&shell.as_str()) && line.get(1).is_some_and(|a| a.eq_ignore_ascii_case("/c")) {
        line.drain(..2);
    }
    if line.is_empty() {
        return;
    }
    c.command = line.remove(0);
    c.args = line;
}

/// Splits a command as a shell would, without doing anything else a shell does.
pub fn split(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let (mut quote, mut open) = (None, false);
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                open = true;
            }
            (None, c) if c.is_whitespace() => {
                if open || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                open = false;
            }
            (None, c) => word.push(c),
        }
    }
    if open || !word.is_empty() {
        out.push(word);
    }
    out
}

fn name_from(words: &[String]) -> String {
    let package = words.iter().skip(1).find(|w| !w.starts_with('-') && *w != "run" && *w != "dlx");
    let word = package.or(words.first()).map(String::as_str).unwrap_or("");
    let word = word.rsplit(['/', '\\']).next().unwrap_or("");
    let word = word.split('@').find(|p| !p.is_empty()).unwrap_or(word);
    let word = word.trim_start_matches("mcp-server-").trim_start_matches("server-").trim_end_matches("-mcp");
    word.trim_end_matches("-server").trim_end_matches("-mcp").chars().take(40).collect()
}

fn from_line(line: &str) -> Result<Vec<Draft>, String> {
    let line = line.trim().trim_start_matches("$ ");
    let mut words = split(line);
    let mut name = String::new();
    // "claude mcp add name -- npx …" and "claude mcp add --transport http name https://…"
    if let Some(at) = words.windows(2).position(|w| w[0] == "mcp" && w[1] == "add") {
        let rest = words.split_off(at + 2);
        let (before, after) = match rest.iter().position(|w| w == "--") {
            Some(cut) => (rest[..cut].to_vec(), rest[cut + 1..].to_vec()),
            None => (rest, vec![]),
        };
        let takes_value = ["--transport", "-t", "--scope", "-s", "--env", "-e", "--header", "-H"];
        let mut plain = Vec::new();
        let mut skip = false;
        for w in &before {
            if std::mem::take(&mut skip) {
                continue;
            }
            if w.starts_with('-') {
                skip = takes_value.contains(&w.as_str());
            } else {
                plain.push(w.clone());
            }
        }
        name = plain.first().cloned().unwrap_or_default();
        words = if after.is_empty() { plain.into_iter().skip(1).collect() } else { after };
    }
    let Some(first) = words.first() else { return Err("There is nothing to read.".into()) };
    let mut d = Draft::default();
    if first.starts_with("http://") || first.starts_with("https://") {
        d.config.url.clone_from(first);
        let host = first.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("");
        let host = host.trim_start_matches("mcp.").trim_start_matches("www.").trim_start_matches("api.");
        d.name = if name.is_empty() { host.split('.').next().unwrap_or("").into() } else { name };
    } else {
        d.name = if name.is_empty() { name_from(&words) } else { name };
        command(&mut d.config, words);
    }
    Ok(vec![d])
}

pub fn read(given: &str) -> Result<Vec<Draft>, String> {
    let given = given.trim();
    if !given.starts_with('{') {
        // Many pages show only the inner part: "name": { … }
        if given.starts_with('"') && given.contains('{') {
            return read(&format!("{{{}}}", given.trim_end_matches(',')));
        }
        return from_line(given);
    }
    let v: Value = serde_json::from_str(given).map_err(|e| format!("This is not valid JSON: {e}"))?;
    let inner = ["mcpServers", "servers", "mcp_servers"].iter().find_map(|k| v.get(*k)).unwrap_or(&v);
    let inner = inner.get("servers").unwrap_or(inner);
    let Some(map) = inner.as_object() else { return Err("There are no servers in this text.".into()) };
    if map.contains_key("command") || map.contains_key("url") {
        let mut d = one("", map);
        d.name = if d.config.url.is_empty() {
            let mut words = vec![d.config.command.clone()];
            words.extend(d.config.args.clone());
            name_from(&words)
        } else {
            from_line(&d.config.url)?.remove(0).name
        };
        return Ok(vec![d]);
    }
    let found: Vec<Draft> = map
        .iter()
        .filter_map(|(name, v)| v.as_object().map(|v| one(name, v)))
        .filter(|d| !d.config.command.is_empty() || !d.config.url.is_empty())
        .collect();
    if found.is_empty() { Err("There are no servers in this text.".into()) } else { Ok(found) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(text: &str) -> Draft {
        read(text).unwrap_or_else(|e| panic!("{text}: {e}")).remove(0)
    }

    #[test]
    fn settings_of_other_programs_are_understood() {
        let d = first(
            r#"{ "mcpServers": { "github": { "command": "cmd", "args": ["/c", "npx", "-y", "@modelcontextprotocol/server-github"],
                "env": { "GITHUB_PERSONAL_ACCESS_TOKEN": "ghp_abcdefghijklmnopqrstuvwxyz0123456789", "LOG_LEVEL": "info", "HTTP_PROXY": "${env:HTTP_PROXY}" } } } }"#,
        );
        assert_eq!((d.name.as_str(), d.config.command.as_str()), ("github", "npx"));
        assert_eq!(d.config.args, ["-y", "@modelcontextprotocol/server-github"]);
        assert_eq!(d.config.secret_env, ["GITHUB_PERSONAL_ACCESS_TOKEN"]);
        assert!(d.secrets.env["GITHUB_PERSONAL_ACCESS_TOKEN"].starts_with("ghp_"));
        assert_eq!(
            (d.config.env["LOG_LEVEL"].as_str(), d.config.pass_env.as_slice()),
            ("info", &["HTTP_PROXY".to_string()][..])
        );
        assert!(!serde_json::to_string(&d.config).unwrap().contains("ghp_"), "no secret in what is stored");

        let d = first(
            r#"{ "servers": { "Docs": { "type": "http", "url": "https://mcp.example.com/v1", "headers": { "Authorization": "Bearer ${input:key}", "X-Team": "blue" } } }, "inputs": [] }"#,
        );
        assert_eq!(
            (d.config.url.as_str(), d.config.secret_headers.as_slice()),
            ("https://mcp.example.com/v1", &["Authorization".to_string()][..])
        );
        assert_eq!((d.secrets.headers["Authorization"].as_str(), d.config.headers["X-Team"].as_str()), ("", "blue"));

        assert_eq!(first(r#""time": { "command": "uvx", "args": ["mcp-server-time"] },"#).name, "time");
        assert_eq!(first(r#"{ "command": "npx", "args": ["-y", "@acme/files-mcp@1.2.0"] }"#).name, "files");
        assert_eq!(read(r#"{ "a": { "command": "x" }, "b": { "url": "https://b.example" } }"#).unwrap().len(), 2);
    }

    #[test]
    fn commands_and_addresses_are_understood() {
        let d = first(r#"npx -y @modelcontextprotocol/server-filesystem "C:\My files""#);
        assert_eq!(d.name, "filesystem");
        assert_eq!(d.config.args, ["-y", "@modelcontextprotocol/server-filesystem", "C:\\My files"]);
        let d = first("https://mcp.linear.app/mcp");
        assert_eq!((d.name.as_str(), d.config.command.as_str()), ("linear", ""));
        let d = first("claude mcp add --transport http notion https://mcp.notion.com/mcp");
        assert_eq!((d.name.as_str(), d.config.url.as_str()), ("notion", "https://mcp.notion.com/mcp"));
        let d = first("claude mcp add files --env A=b -- npx -y pkg");
        assert_eq!((d.name.as_str(), d.config.command.as_str(), d.config.args.len()), ("files", "npx", 2));
        for bad in ["", "{", "{}", r#"{ "mcpServers": 3 }"#, r#"{ "a": { "b": 1 } }"#] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
