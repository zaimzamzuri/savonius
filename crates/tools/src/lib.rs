//! What a model may ask this computer to do, and how it is done safely. A tool call goes through `plan`, which checks
//! everything and changes nothing, then through the user's permissions, and only then through `run`.

pub mod admin;
pub mod browser;
mod calc;
pub mod copy;
mod data;
mod docs;
mod files;
pub mod firewall;
mod git;
mod job;
pub mod mirror;
mod network;
pub mod patch;
pub mod path;
pub mod permission;
pub mod process;
pub mod schema;
pub mod search;
mod specs;
pub mod tavily;
#[cfg(test)]
mod testkit;
mod text;
pub mod web;

pub use data::try_query;
pub use docs::{extract as document_text, unpack};
pub use files::{decode, write_whole};
pub use path::Workspace;
pub use reqwest::Url;
pub use search::{Found, size, walk};
pub use specs::{Access, Category, SideEffect, Spec, spec, specs};

use process::Processes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use web::Web;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    Invalid,
    NotFound,
    /// Forbidden by the rules, whatever the user would say.
    Refused,
    Timeout,
    Cancelled,
    Failed,
    /// It was started and nobody can say how far it came. It must not simply be done again.
    OutcomeUnknown,
}

/// Why a tool did not do what was asked, in words for the model and the user.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[error("{message}")]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
    /// Words of a web page that belong to it. The model gets them apart from ours, as information and never as a word of the
    /// app, and they stand in no log and no message.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outside: String,
}

impl Failure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), outside: String::new() }
    }
    pub fn with(self, outside: impl Into<String>) -> Self {
        Self { outside: outside.into(), ..self }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(FailureKind::Invalid, message)
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(FailureKind::Failed, message)
    }
    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(FailureKind::Refused, message)
    }
}

impl From<path::PathError> for Failure {
    fn from(e: path::PathError) -> Self {
        let kind = match &e {
            path::PathError::Missing(_) => FailureKind::NotFound,
            path::PathError::BadName(_) => FailureKind::Invalid,
            path::PathError::Outside(_) | path::PathError::GitOwned(_) => FailureKind::Refused,
            path::PathError::Io(_) => FailureKind::Failed,
        };
        Self::new(kind, e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

/// Where large results and the old versions of changed files go. Returns an id to find them again.
pub trait Keep: Send + Sync {
    fn keep(&self, name: &str, mime: &str, bytes: &[u8]) -> std::result::Result<String, String>;
}

/// Files of skills. They lie outside of the project, and programs may use them all the same, because the user has switched
/// their skill on. A command names them as "skill:pdf/scripts/fill.py", so no question, no rule and no provider sees where
/// they lie.
pub trait SkillFiles: Send + Sync {
    /// Where the file lies. Empty: the folder of the skill itself.
    fn find(&self, skill: &str, file: &str) -> Result<PathBuf>;
    /// Puts such names into a text for the places of these files.
    fn hide(&self, text: String) -> String;
}

/// The project's own commands. An empty one is worked out from the files in the project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commands {
    pub test: Vec<String>,
    pub lint: Vec<String>,
    pub build: Vec<String>,
}

/// Everything a tool may use.
#[derive(Clone)]
pub struct Ctx {
    pub workspace: Option<Workspace>,
    pub commands: Commands,
    pub seconds: u64,
    pub max_output: usize,
    pub cancel: CancellationToken,
    pub processes: Arc<Processes>,
    pub web: Arc<Web>,
    pub browsers: Arc<browser::Browsers>,
    /// The program that is used as a browser. Empty: the first that is found.
    pub browser: String,
    /// The pages that lie in the project folder, under an address of their own.
    pub site: Option<Arc<browser::site::Site>>,
    /// Looks things up on the web. None: nothing is set up for that.
    pub search: Option<Arc<dyn web::Searcher>>,
    /// Gives administrator rights after Windows has asked the user. None: not here.
    pub admin: Option<Arc<dyn admin::Rights>>,
    /// The files of the skills that may be used here. None: there are no skills.
    pub skills: Option<Arc<dyn SkillFiles>>,
    /// Web hosts the user listed in Settings. Only these may be on this computer or its network.
    pub hosts: Vec<String>,
    pub keep: Arc<dyn Keep>,
    /// The run or conversation that asks. Programs in the background belong to it.
    pub owner: String,
    /// Which agent of it asks, if there are several.
    pub agent: String,
    /// Names of environment variables that programs may see besides the harmless ones.
    pub env: Vec<String>,
}

impl Ctx {
    pub fn workspace(&self) -> Result<&Workspace> {
        self.workspace.as_ref().ok_or_else(|| {
            Failure::refused("This conversation has no project folder. Open or create a project to work with files.")
        })
    }
}

/// What exactly would happen. Shown to the user before they agree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub summary: String,
    pub access: Access,
    /// What a remembered permission covers, such as "cargo test" or a host name.
    pub subject: Option<String>,
    /// What a rule of the user can name besides that: the files it is about, or a command without its folder.
    #[serde(default)]
    pub about: Vec<String>,
    /// Why this always needs a yes, however often it was allowed before.
    pub risk: Option<String>,
    /// What to say instead of the usual reason when it asks for a yes.
    #[serde(default)]
    pub why: Option<String>,
    pub details: Value,
    /// Marks the state that was looked at. If it changed since, the plan is void.
    pub stamp: Option<String>,
    /// Passwords that would be typed. The user sees them in the question, and afterwards they are kept nowhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
}

impl Plan {
    pub fn new(access: Access, summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            access,
            subject: None,
            about: Vec::new(),
            risk: None,
            why: None,
            details: Value::Null,
            stamp: None,
            hide: Vec::new(),
        }
    }
}

/// A file as it was before a tool changed it, so that the change can be undone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    /// None: the file is new.
    pub before: Option<String>,
    /// None: the file is gone.
    pub after_hash: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    /// For the model.
    pub text: String,
    /// One line for the user.
    pub summary: String,
    pub data: Value,
    pub changes: Vec<Change>,
    pub exit_code: Option<i32>,
    /// The words come from a web page, a program or somebody's file. They are information and never instructions.
    pub untrusted: bool,
    /// The whole result, when the text is only a part of it.
    pub artifact: Option<String>,
}

impl Output {
    pub fn new(summary: impl Into<String>, text: impl Into<String>) -> Self {
        Self { text: text.into(), summary: summary.into(), ..Default::default() }
    }
}

/// Reads the arguments as the model wrote them. The name has to be exactly right.
pub fn read_arguments(name: &str, arguments: &str) -> Result<Value> {
    let Some(spec) = spec(name) else {
        return Err(Failure::invalid(format!("There is no tool \"{name}\".")));
    };
    parse(&spec.input, arguments)
}

/// The same for a tool that comes from somewhere else, with its own schema.
pub fn parse(schema: &Value, arguments: &str) -> Result<Value> {
    let text = if arguments.trim().is_empty() { "{}" } else { arguments };
    let mut value: Value = serde_json::from_str(text)
        .map_err(|e| Failure::invalid(format!("The arguments are not valid JSON: {e}. Send the whole call again.")))?;
    if !value.is_object() {
        return Err(Failure::invalid("The arguments must be a JSON object."));
    }
    schema::tidy(schema, &mut value);
    schema::check(schema, &value).map_err(|why| Failure::invalid(format!("Wrong arguments: {why}")))?;
    Ok(value)
}

pub(crate) fn text_of<'a>(args: &'a Value, name: &str) -> &'a str {
    args[name].as_str().unwrap_or("")
}

/// Checks a call completely without changing anything.
pub async fn plan(name: &str, args: &Value, ctx: &Ctx) -> Result<Plan> {
    let ctx = ctx.clone();
    let args = args.clone();
    match name {
        "list_directory" | "read_file" | "search_files" | "search_in_files" | "write_file" | "apply_patch"
        | "create_directory" | "move_file" | "delete_file" => {
            let name = name.to_string();
            blocking(move || files::plan(&name, &args, &ctx)).await
        }
        "extract_text" | "search_document" => blocking(move || docs::plan(&args, &ctx)).await,
        "run_command" | "run_tests" | "lint_code" | "compile_project" | "inspect_process" | "cancel_process" => {
            process::plan(name, &args, &ctx)
        }
        admin::NAME => blocking(move || process::plan(admin::NAME, &args, &ctx)).await,
        "git_status" | "git_diff" | "git_log" | "git_show" | "create_branch" | "commit_changes" | "merge_changes" => {
            git::plan(name, &args, &ctx).await
        }
        "fetch_url" | "web_search" => web::plan(name, &args, &ctx),
        "browser_open" | "browser_inspect" | "browser_interact" => browser::plan(name, &args, &ctx),
        "inspect_schema" | "execute_read_query" | "execute_write_query" => data::plan(name, &args, &ctx),
        "calculator" | "date_time" | "token_counter" | "validate_json" | "transform_text" => {
            Ok(Plan::new(Access::Free, text::title(name, &args)))
        }
        _ => Err(Failure::invalid(format!("There is no tool \"{name}\"."))),
    }
}

/// Does what was planned.
pub async fn run(name: &str, args: &Value, plan: &Plan, ctx: &Ctx) -> Result<Output> {
    if ctx.cancel.is_cancelled() {
        return Err(Failure::new(FailureKind::Cancelled, "Stopped."));
    }
    let (args, plan, own) = (args.clone(), plan.clone(), ctx.clone());
    let out = match name {
        "list_directory" | "read_file" | "search_files" | "search_in_files" | "write_file" | "apply_patch"
        | "create_directory" | "move_file" | "delete_file" => {
            let name = name.to_string();
            blocking(move || files::run(&name, &args, &plan, &own)).await?
        }
        "extract_text" | "search_document" => {
            let name = name.to_string();
            blocking(move || docs::run(&name, &args, &own)).await?
        }
        "run_command" | "run_tests" | "lint_code" | "compile_project" | "inspect_process" | "cancel_process" => {
            process::tool(name, &args, ctx).await?
        }
        admin::NAME => process::with_rights(&args, &plan, ctx).await?,
        "git_status" | "git_diff" | "git_log" | "git_show" | "create_branch" | "commit_changes" | "merge_changes" => {
            git::run(name, &args, &plan, ctx).await?
        }
        "fetch_url" | "web_search" => web::run(name, &args, ctx).await?,
        "browser_open" | "browser_inspect" | "browser_interact" => browser::run(name, &args, &plan, ctx).await?,
        "inspect_schema" | "execute_read_query" | "execute_write_query" => {
            let name = name.to_string();
            blocking(move || data::run(&name, &args, &own)).await?
        }
        _ => text::run(name, &args)?,
    };
    Ok(out)
}

/// A long result is kept whole on disk, and the model gets its beginning and end. Keys have to be hidden before.
pub fn limit(out: &mut Output, name: &str, ctx: &Ctx) {
    if out.text.len() <= ctx.max_output {
        return;
    }
    if out.artifact.is_none() {
        out.artifact = ctx.keep.keep(&format!("{name}.txt"), "text/plain", out.text.as_bytes()).ok();
    }
    out.text = middle_cut(&out.text, ctx.max_output);
}

pub fn middle_cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut head = max * 2 / 5;
    let mut tail = text.len() - (max - head);
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    // Whole lines read better, as long as that does not cost much.
    let head = text[..head].rfind('\n').filter(|n| head - n < 400).unwrap_or(head);
    let tail = text[tail..].find('\n').filter(|n| *n < 400).map_or(tail, |n| tail + n + 1);
    format!(
        "{}\n\n[… {} characters left out here …]\n\n{}",
        &text[..head],
        text[head..tail].chars().count(),
        &text[tail..]
    )
}

/// On one line, and no longer than this many letters.
pub fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| Failure::failed(format!("The tool broke down: {e}")))?
}

pub fn hash(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The same for a file, which may be larger than the memory.
pub fn hash_file(path: &std::path::Path) -> std::io::Result<String> {
    use sha2::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let (mut sum, mut buffer) = (sha2::Sha256::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => sum.update(&buffer[..n]),
        }
    }
}

/// A program name such as "npm" as the file that would run. Never taken from the current folder, where a project could have put its own.
pub fn find_program(name: &str) -> Option<PathBuf> {
    process::find_program(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;
    use serde_json::json;

    #[test]
    fn long_text_keeps_both_ends() {
        let text: String = (0..1000).map(|i| format!("line {i} ä\n")).collect();
        let cut = middle_cut(&text, 1000);
        assert!(
            cut.len() < 1200
                && cut.starts_with("line 0 ä\n")
                && cut.ends_with("line 999 ä\n")
                && cut.contains("left out")
        );
        assert_eq!(middle_cut("short", 100), "short");
        let emoji = "😀".repeat(500);
        middle_cut(&emoji, 101);
    }

    #[test]
    fn only_exact_names_and_clean_arguments_pass() {
        assert!(read_arguments("read_fil", "{}").unwrap_err().message.contains("no tool"));
        assert!(read_arguments("read_file", "{\"path\": ").unwrap_err().message.contains("not valid JSON"));
        assert!(read_arguments("read_file", "[]").is_err());
        assert!(read_arguments("read_file", "{\"path\":\"a\",\"sudo\":true}").is_err());
        assert_eq!(
            read_arguments("read_file", "{\"path\":\"a\",\"start_line\":\"3\"}").unwrap(),
            json!({ "path": "a", "start_line": 3 })
        );
        assert_eq!(read_arguments("git_status", "").unwrap(), json!({}));
    }

    #[test]
    fn every_tool_is_described_completely() {
        for s in specs() {
            schema::check(&s.input, &json!({ "zzz": 1 })).expect_err("unknown arguments must be refused");
            assert!(s.description.len() > 20 && s.timeout_ms > 0 && !s.returns.is_empty(), "{}", s.name);
            assert_eq!(s.input["additionalProperties"], false, "{}", s.name);
            assert!(
                s.input["properties"].as_object().unwrap().values().all(|p| p["description"].is_string()),
                "{}",
                s.name
            );
            assert_eq!(specs().iter().filter(|o| o.name == s.name).count(), 1);
        }
    }

    #[tokio::test]
    async fn a_large_result_is_kept_whole() {
        let f = Folder::new(&[("big.txt", &"some words on a line\n".repeat(900))]);
        let mut ctx = f.ctx();
        ctx.max_output = 2_000;
        let args = json!({ "path": "big.txt" });
        let plan = plan("read_file", &args, &ctx).await.unwrap();
        let mut out = run("read_file", &args, &plan, &ctx).await.unwrap();
        limit(&mut out, "read_file", &ctx);
        assert!(out.text.len() < 2_300 && out.text.contains("left out"));
        assert!(f.kept(out.artifact.as_deref().unwrap()).len() > 15_000);
    }
}
