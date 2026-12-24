//! Tool servers the user has added (Model Context Protocol). Nothing of a server is started or reached before the user has
//! seen exactly what it is and said yes. When it changes, or a tool of it does, it needs a new yes. What a server says about
//! its tools is information: it is shown, and it decides nothing.

use crate::hub::Hub;
use crate::settings::Shared;
use crate::shelf::Shelf;
use crate::toolbox::{Helper, Offer, Scope, Work};
use domain::clock::SharedClock;
use domain::ids::new_id;
use domain::redact::Redactor;
use mcp::{Block, Fault, Hello, Me, Peer, Reply, Target, Tool, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;
use store::{Db, Error, Result, SecretStore, params};
use tools::permission::PermissionMode;
use tools::process::{Launch, find_program, runnable};
use tools::{Access, Category, Failure, FailureKind, Output, Plan, SideEffect};

/// A program may have to download itself first.
const START: Duration = Duration::from_secs(120);
const REACH: Duration = Duration::from_secs(30);
const LIST: Duration = Duration::from_secs(40);
/// A server nobody uses is ended after this time. The next call starts it again.
const IDLE: i64 = 10 * 60_000;
/// How often a server behind an address is tried again after it could not be reached.
const TRY_AGAIN: i64 = 15 * 60_000;
/// How often the list of tools of a running server is read again when it does not say itself that it has changed.
const LOOK_AGAIN: i64 = 24 * 60 * 60_000;
const LONGEST_ABOUT: usize = 1_200;
/// A tool whose description is longer than this would cost too much of every request.
const LONGEST_SCHEMA: usize = 24_000;
/// The longest name of a tool that every provider takes.
const LONGEST_NAME: usize = 64;
const SHELLS: [&str; 14] = [
    "cmd",
    "powershell",
    "pwsh",
    "sh",
    "bash",
    "zsh",
    "fish",
    "wsl",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
    "regsvr32",
    "explorer",
];

/// When a tool of a server asks for a yes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// As the project's rules say.
    #[default]
    Usual,
    Always,
    Never,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    // What runs. Every change of these needs a new yes.
    /// A program of this computer: its name or its whole path.
    pub command: String,
    pub args: Vec<String>,
    /// Where it runs. Empty: in the folder of its project, or in one of its own.
    pub folder: String,
    pub env: BTreeMap<String, String>,
    /// Variables of this computer it may see besides the harmless ones.
    pub pass_env: Vec<String>,
    /// Names only. The values are in the credential manager.
    pub secret_env: Vec<String>,
    /// Instead of a program: a web address.
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub secret_headers: Vec<String>,

    // How it is used.
    /// What it is good for, in the user's words.
    pub about: String,
    /// Its tools go along with every request. Otherwise a model gets them when its name is said or when it asks for them.
    pub always: bool,
    /// The user says that using it cannot cost anything.
    pub free: bool,
    /// The user believes the server when it says that a tool only reads.
    pub trust: bool,
    /// How long one call may take. 0: a minute.
    pub seconds: u32,
    pub ask: BTreeMap<String, Ask>,
}

/// Values for the credential manager by the name of the variable or header.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets {
    pub env: BTreeMap<String, String>,
    pub headers: BTreeMap<String, String>,
}

/// What the user fills in. A missing field stays as it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ServerInput {
    pub name: Option<String>,
    /// Only for one project. "" is for all of them.
    pub project_id: Option<String>,
    pub config: Option<Config>,
    pub secrets: Secrets,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// It was never reached.
    Off,
    Ready,
    Failed,
}

/// A tool as it was when the user agreed to it, or a new one they have not seen yet.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Known {
    #[serde(flatten)]
    pub tool: Tool,
    pub seen: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub hello: Hello,
    pub tools: Vec<Known>,
    pub left_out: Vec<String>,
    /// When the list was read. 0: never.
    pub at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Server {
    pub id: String,
    pub project_id: Option<String>,
    pub name: String,
    pub config: Config,
    pub enabled: bool,
    pub approved_at: Option<i64>,
    #[serde(skip)]
    approved_hash: Option<String>,
    pub found: Found,
    pub status: Status,
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Server {
    /// The beginning of the names of its tools.
    pub fn slug(&self) -> String {
        slug(&self.name)
    }

    /// Its tools with the names they have for models.
    fn named(&self) -> Vec<(String, &Known)> {
        let start = self.slug();
        let mut out: Vec<(String, &Known)> = Vec::new();
        for known in &self.found.tools {
            let plain: String =
                known.tool.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
            let mut name = format!("{start}__{plain}");
            if name.len() > LONGEST_NAME || out.iter().any(|(n, _)| *n == name) {
                name.truncate(LONGEST_NAME - 9);
                name.push_str(&format!("_{}", &tools::hash(known.tool.name.as_bytes())[..8]));
            }
            out.push((name, known));
        }
        out
    }

    fn reads(&self, tool: &Tool) -> bool {
        tool.read_only && self.config.trust
    }

    /// Where the arguments go, for the question to the user.
    fn place(&self) -> String {
        match self.config.url.parse::<Url>() {
            Ok(url) => url.host_str().unwrap_or("").to_string(),
            Err(_) => format!("the program {} on this computer", self.config.command),
        }
    }
}

fn slug(name: &str) -> String {
    let plain: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let short: String = plain.trim_matches('_').chars().take(24).collect();
    if short.is_empty() { format!("s{}", &tools::hash(name.as_bytes())[..8]) } else { short }
}

/// The connection to one server. The lock is held while it is started, so that it is started once.
#[derive(Default)]
struct Line {
    peer: tokio::sync::Mutex<Option<Arc<Peer>>>,
    used: AtomicI64,
}

pub struct Servers {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    secrets: Arc<dyn SecretStore>,
    redactor: Arc<Redactor>,
    hub: Arc<Hub>,
    shelf: Shelf,
    data: PathBuf,
    me: Me,
    list: RwLock<Vec<Server>>,
    lines: Mutex<HashMap<String, Arc<Line>>>,
    tidying: tokio::sync::Mutex<()>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn read(row: &store::rusqlite::Row) -> store::rusqlite::Result<Server> {
    let text = |name: &str| row.get::<_, String>(name);
    Ok(Server {
        id: text("id")?,
        project_id: row.get("project_id")?,
        name: text("name")?,
        config: serde_json::from_str(&text("config_json")?).unwrap_or_default(),
        enabled: row.get("enabled")?,
        approved_at: row.get("approved_at")?,
        approved_hash: row.get("approved_hash")?,
        found: serde_json::from_str(&text("found_json")?).unwrap_or_default(),
        status: match text("status")?.as_str() {
            "READY" => Status::Ready,
            "FAILED" => Status::Failed,
            _ => Status::Off,
        },
        note: row.get::<_, Option<String>>("status_note")?.unwrap_or_default(),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn known_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "node" | "npm" | "npx" => "It comes with Node.js (nodejs.org).",
        "uv" | "uvx" => "It comes with uv (docs.astral.sh/uv).",
        "python" | "python3" | "py" | "pip" | "pipx" => "It comes with Python (python.org).",
        "docker" => "It comes with Docker (docker.com).",
        "bun" | "bunx" => "It comes with Bun (bun.sh).",
        "deno" => "It comes with Deno (deno.com).",
        _ => return None,
    })
}

/// The file that would run. Never one from the current folder, and never a shell, which could run anything.
fn resolve(command: &str) -> std::result::Result<PathBuf, String> {
    let name = command.trim();
    let stem = Path::new(name).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    if SHELLS.contains(&stem.as_str()) {
        return Err(format!("Give the program itself, such as npx, and not a shell such as {stem}."));
    }
    if name.starts_with("\\\\") || name.starts_with("//") {
        return Err("A program from another computer on the network is not started.".into());
    }
    if name.contains(['/', '\\']) {
        let path = PathBuf::from(name);
        if !path.is_absolute() {
            return Err("Give the whole path of the program, or only its name.".into());
        }
        return runnable(&path).ok_or_else(|| format!("There is no program at {name}."));
    }
    find_program(name).ok_or_else(|| {
        let hint = known_name(&stem).map(|h| format!(" {h} Install that first.")).unwrap_or_default();
        format!("The program \"{name}\" was not found on this computer.{hint}")
    })
}

fn address(text: &str) -> std::result::Result<Url, String> {
    let url: Url = text.trim().parse().map_err(|_| "This is not a complete web address. It starts with https://.")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("An address with a password in it is not used. Give the password as a header.".into());
    }
    match url.scheme() {
        "https" => Ok(url),
        // A token would travel in plain sight.
        "http" if tools::web::is_local(&url) => Ok(url),
        "http" => Err("Only https:// is used for servers on the internet.".into()),
        _ => Err("The address starts with https://.".into()),
    }
}

/// Everything that is wrong with it, in words for the user.
fn check(name: &str, c: &Config) -> std::result::Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > 40 {
        return Err("Give it a name of up to 40 characters.".into());
    }
    let variable = |n: &String| !n.is_empty() && !n.contains(['=', '\0']) && n.trim() == n.as_str();
    if let Some(bad) = c.env.keys().chain(&c.pass_env).chain(&c.secret_env).find(|n| !variable(n)) {
        return Err(format!("\"{bad}\" cannot be the name of a variable."));
    }
    match (c.command.trim().is_empty(), c.url.trim().is_empty()) {
        (true, true) => Err("Give it a program or a web address.".into()),
        (false, false) => Err("It is either a program or a web address, not both.".into()),
        (true, false) => address(&c.url).map(|_| ()),
        (false, true) => resolve(&c.command).map(|_| ()),
    }
}

/// Stands for everything that decides what runs and where data goes.
fn fingerprint(c: &Config) -> String {
    let program = if c.command.is_empty() { None } else { resolve(&c.command).ok() };
    let what = json!([
        program,
        c.command,
        c.args,
        c.folder,
        c.env,
        c.pass_env,
        c.secret_env,
        c.url,
        c.headers,
        c.secret_headers
    ]);
    tools::hash(what.to_string().as_bytes())
}

/// Things worth knowing before a yes.
fn warnings(c: &Config) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(url) = address(&c.url) {
        if tools::web::is_local(&url) {
            out.push("This address is on your own computer or network.".into());
        }
        return out;
    }
    let stem = Path::new(&c.command).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    if ["npx", "bunx", "uvx", "pipx"].contains(&stem.as_str()) {
        let package = c.args.iter().find(|a| !a.starts_with('-') && *a != "run" && *a != "dlx");
        let pinned = package.is_some_and(|p| {
            let version = p.rsplit_once("@").filter(|(before, _)| !before.is_empty()).map(|(_, v)| v);
            version.is_some_and(|v| v != "latest" && v.starts_with(|c: char| c.is_ascii_digit())) || p.contains("==")
        });
        if !pinned {
            let example =
                package.map_or("package@1.2.3".into(), |p| format!("{}@1.2.3", p.trim_end_matches("@latest")));
            out.push(format!(
                "{stem} downloads the newest version by itself, so what runs can change without a new question. To pin a version, write it behind the name: {example}"
            ));
        }
    }
    if let Ok(path) = resolve(&c.command) {
        let lower = path.to_string_lossy().to_lowercase();
        if ["\\downloads\\", "/downloads/", "\\temp\\", "/tmp/"].iter().any(|p| lower.contains(p)) {
            out.push("This program lies in a folder for downloads or temporary files.".into());
        }
    }
    out
}

fn plain(text: &str, most: usize) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
    let clean = clean.trim();
    if clean.chars().count() <= most {
        return clean.to_string();
    }
    let mut short: String = clean.chars().take(most).collect();
    short.push('…');
    short
}

impl Servers {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        settings: Shared,
        secrets: Arc<dyn SecretStore>,
        redactor: Arc<Redactor>,
        hub: Arc<Hub>,
        shelf: Shelf,
        data: &Path,
        me: Me,
    ) -> Result<Self> {
        let this = Self {
            db,
            clock,
            settings,
            secrets,
            redactor,
            hub,
            shelf,
            data: data.join("servers"),
            me,
            list: RwLock::default(),
            lines: Mutex::default(),
            tidying: Default::default(),
        };
        this.reload()?;
        Ok(this)
    }

    fn reload(&self) -> Result<()> {
        let list = self.db.read(|c| {
            let mut s = c.prepare("SELECT * FROM mcp_servers ORDER BY name COLLATE NOCASE")?;
            Ok(s.query_map([], read)?.collect::<std::result::Result<Vec<_>, _>>()?)
        })?;
        *self.list.write().unwrap_or_else(|e| e.into_inner()) = list;
        Ok(())
    }

    /// Writes one server and tells everybody.
    fn store(&self, s: &Server) -> Result<()> {
        let status = match s.status {
            Status::Off => "OFF",
            Status::Ready => "READY",
            Status::Failed => "FAILED",
        };
        let (config, found) = (serde_json::to_string(&s.config)?, serde_json::to_string(&s.found)?);
        self.db.write(|t| {
            t.execute(
                "INSERT INTO mcp_servers (id, project_id, name, config_json, enabled, approved_at, approved_hash, found_json, status, status_note, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET project_id = ?2, name = ?3, config_json = ?4, enabled = ?5, approved_at = ?6,
                 approved_hash = ?7, found_json = ?8, status = ?9, status_note = ?10, updated_at = ?12",
                params![
                    s.id, s.project_id, s.name, config, s.enabled, s.approved_at, s.approved_hash, found, status,
                    Some(&s.note).filter(|n| !n.is_empty()), s.created_at, self.clock.now()
                ],
            )?;
            Ok(())
        })?;
        self.reload()?;
        self.hub.changed("servers");
        self.hub.changed("tools");
        Ok(())
    }

    fn all(&self) -> Vec<Server> {
        self.list.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn get(&self, id: &str) -> Result<Server> {
        let list = self.list.read().unwrap_or_else(|e| e.into_inner());
        list.iter().find(|s| s.id == id).cloned().ok_or_else(|| Error::other("This tool server is no longer there."))
    }

    /// What has to happen before it can be used.
    fn needs(&self, s: &Server) -> Option<&'static str> {
        if s.approved_hash.as_deref() != Some(&fingerprint(&s.config)) {
            Some("approval")
        } else if self.settings.get().cost.strict_free && !s.config.free {
            Some("free")
        } else {
            None
        }
    }

    fn may(&self, s: &Server) -> std::result::Result<(), String> {
        match self.needs(s) {
            Some("approval") => Err(format!("The tool server \"{}\" waits for the user's yes.", s.name)),
            _ if !s.enabled => Err(format!("The tool server \"{}\" is switched off.", s.name)),
            Some(_) => Err(format!(
                "Strict free mode is on, and nobody has said that the tool server \"{}\" costs nothing.",
                s.name
            )),
            None => Ok(()),
        }
    }

    /// A server as the window shows it.
    pub fn look(&self, s: &Server) -> Value {
        let mut v = json!(s);
        let program = if s.config.command.is_empty() { Ok(None) } else { resolve(&s.config.command).map(Some) };
        v["needs"] = json!(self.needs(s));
        v["hash"] = json!(fingerprint(&s.config));
        v["program"] = json!(program.as_ref().ok().and_then(|p| p.as_ref().map(|p| p.to_string_lossy())));
        v["problem"] = json!(program.err());
        v["warnings"] = json!(warnings(&s.config));
        let line = held(&self.lines).get(&s.id).cloned();
        let peer = line.as_ref().map(|l| l.peer.try_lock());
        // Somebody holds the line: it is being started, or ended.
        v["busy"] = json!(matches!(peer, Some(Err(_))));
        v["running"] = json!(peer.is_some_and(|p| p.is_ok_and(|p| p.as_ref().is_some_and(|p| p.alive()))));
        for ((name, _), one) in s.named().iter().zip(v["found"]["tools"].as_array_mut().into_iter().flatten()) {
            one["offered_as"] = json!(name);
        }
        v
    }

    /// What a running server wrote besides its answers. It often says there why something does not work.
    pub fn log(&self, id: &str) -> String {
        let line = self.line(id);
        let text = line.peer.try_lock().ok().and_then(|p| p.as_ref().map(|p| p.log())).unwrap_or_default();
        self.redactor.clean(&text)
    }

    pub fn names(&self) -> Vec<String> {
        self.all().into_iter().map(|s| s.name).collect()
    }

    /// All tools that could be offered somewhere, for lists in the window.
    pub fn known(&self) -> Vec<Offer> {
        let good = self.all().into_iter().filter(|s| s.enabled && s.status == Status::Ready && self.needs(s).is_none());
        good.flat_map(|s| Self::seen(&s)).collect()
    }

    /// The titles of all tools by their names for models.
    pub fn titles(&self) -> Vec<(String, String)> {
        let of = |s: &Server| s.named().into_iter().map(|(n, k)| (n, plain(&k.tool.title, 80))).collect::<Vec<_>>();
        self.all().iter().flat_map(of).collect()
    }

    pub fn looks(&self) -> Vec<Value> {
        self.all().iter().map(|s| self.look(s)).collect()
    }

    // Changing the list ---------------------------------------------------------------------------

    fn secret_name(id: &str, kind: &str, name: &str) -> String {
        format!("mcp.{id}.{kind}.{name}")
    }

    fn keep_secrets(&self, s: &Server, before: Option<&Config>, given: &Secrets) -> Result<()> {
        let empty = Config::default();
        let before = before.unwrap_or(&empty);
        let sets = [
            ("env", &s.config.secret_env, &before.secret_env, &given.env),
            ("header", &s.config.secret_headers, &before.secret_headers, &given.headers),
        ];
        for (kind, now, old, values) in sets {
            for gone in old.iter().filter(|n| !now.contains(n)) {
                self.secrets.delete(&Self::secret_name(&s.id, kind, gone))?;
            }
            for (name, value) in values.iter().filter(|(n, v)| now.contains(n) && !v.is_empty()) {
                self.redactor.learn(value);
                self.secrets.set(&Self::secret_name(&s.id, kind, name), value)?;
            }
        }
        Ok(())
    }

    /// A yes was given to the tools of one server. Another one that gets the same name later must not have it.
    fn forget_rules(&self, slug: &str, only_yes: bool) -> Result<()> {
        self.db.write(|tx| {
            tx.execute(
                "DELETE FROM permissions WHERE substr(tool, 1, length(?1)) = ?1 AND (decision = 'allow' OR NOT ?2)",
                store::params![format!("{slug}__"), only_yes],
            )?;
            Ok(())
        })?;
        self.hub.changed("permissions");
        Ok(())
    }

    /// The folder the app makes for a server that names none.
    fn own_folder(&self, id: &str) -> Option<PathBuf> {
        domain::ids::is_plain(id).then(|| self.data.join(id))
    }

    fn check_name(&self, id: &str, name: &str) -> Result<()> {
        let slug = slug(name);
        if let Some(other) = self.all().iter().find(|s| s.id != id && s.slug() == slug) {
            return Err(Error::other(format!("There is already a tool server with this name: \"{}\".", other.name)));
        }
        Ok(())
    }

    pub fn add(&self, input: ServerInput) -> Result<Server> {
        let now = self.clock.now();
        let server = Server {
            id: new_id("srv"),
            project_id: input.project_id.filter(|p| !p.is_empty()),
            name: input.name.unwrap_or_default().trim().to_string(),
            config: input.config.unwrap_or_default(),
            enabled: false,
            approved_at: None,
            approved_hash: None,
            found: Found::default(),
            status: Status::Off,
            note: String::new(),
            created_at: now,
            updated_at: now,
        };
        check(&server.name, &server.config).map_err(Error::Other)?;
        self.check_name(&server.id, &server.name)?;
        self.forget_rules(&server.slug(), true)?;
        self.keep_secrets(&server, None, &input.secrets)?;
        self.store(&server)?;
        self.get(&server.id)
    }

    pub async fn change(&self, id: &str, input: ServerInput) -> Result<Server> {
        let old = self.get(id)?;
        let mut new = old.clone();
        if let Some(name) = input.name {
            new.name = name.trim().to_string();
        }
        if let Some(project) = input.project_id {
            new.project_id = Some(project).filter(|p| !p.is_empty());
        }
        if let Some(config) = input.config {
            new.config = config;
        }
        if let Some(enabled) = input.enabled {
            new.enabled = enabled;
        }
        // One that was good before may be switched off or renamed even when its program has gone.
        if new.config != old.config || new.name != old.name {
            check(&new.name, &new.config).map_err(Error::Other)?;
            self.check_name(id, &new.name)?;
        }
        self.keep_secrets(&new, Some(&old.config), &input.secrets)?;
        let another = fingerprint(&new.config) != fingerprint(&old.config);
        if another || new.slug() != old.slug() {
            self.forget_rules(&old.slug(), true)?;
            self.forget_rules(&new.slug(), true)?;
        }
        if another {
            // The tools belong to what ran before.
            new.found = Found::default();
            new.status = Status::Off;
            new.note.clear();
        }
        self.store(&new)?;
        let values = !input.secrets.env.is_empty() || !input.secrets.headers.is_empty();
        if another || values || !new.enabled || new.project_id != old.project_id {
            self.hang_up(id).await;
        }
        self.get(id)
    }

    pub async fn remove(&self, id: &str) -> Result<()> {
        let server = self.get(id)?;
        self.hang_up(id).await;
        for (kind, names) in [("env", &server.config.secret_env), ("header", &server.config.secret_headers)] {
            for name in names {
                self.secrets.delete(&Self::secret_name(id, kind, name))?;
            }
        }
        self.db.write(|t| Ok(t.execute("DELETE FROM mcp_servers WHERE id = ?1", [id]).map(|_| ())?))?;
        self.forget_rules(&server.slug(), false)?;
        if let Some(own) = self.own_folder(id).filter(|f| f.is_dir())
            && let Err(e) = std::fs::remove_dir_all(&own)
        {
            tracing::warn!("the folder of a tool server could not be deleted: {e}");
        }
        held(&self.lines).remove(id);
        self.reload()?;
        self.hub.changed("servers");
        self.hub.changed("tools");
        Ok(())
    }

    /// The user's yes to exactly this. `hash` is what they looked at.
    pub async fn approve(&self, id: &str, hash: &str) -> Result<Server> {
        let mut server = self.get(id)?;
        check(&server.name, &server.config).map_err(Error::Other)?;
        if fingerprint(&server.config) != hash {
            return Err(Error::other("It has changed in the meantime. Look at it once more."));
        }
        server.approved_at = Some(self.clock.now());
        server.approved_hash = Some(hash.into());
        server.enabled = true;
        server.found = Found::default();
        self.store(&server)?;
        self.refresh(id).await
    }

    /// The user has looked at the new and changed tools.
    pub fn accept(&self, id: &str) -> Result<Server> {
        let mut server = self.get(id)?;
        for known in &mut server.found.tools {
            known.seen = true;
        }
        self.store(&server)?;
        self.get(id)
    }

    // The connection ------------------------------------------------------------------------------

    fn line(&self, id: &str) -> Arc<Line> {
        held(&self.lines).entry(id.to_string()).or_default().clone()
    }

    async fn hang_up(&self, id: &str) {
        let line = self.line(id);
        let peer = line.peer.lock().await.take();
        if let Some(peer) = peer {
            peer.close().await;
        }
    }

    pub async fn stop(&self, id: &str) {
        self.hang_up(id).await;
        self.hub.changed("servers");
    }

    /// Ends all of them, when the app closes.
    pub async fn stop_all(&self) {
        let lines: Vec<Arc<Line>> = held(&self.lines).values().cloned().collect();
        for line in lines {
            if let Some(peer) = line.peer.lock().await.take() {
                peer.close().await;
            }
        }
    }

    fn folder(&self, s: &Server) -> std::result::Result<PathBuf, String> {
        if !s.config.folder.trim().is_empty() {
            let path = PathBuf::from(s.config.folder.trim());
            return if path.is_absolute() && path.is_dir() {
                Ok(path)
            } else {
                Err(format!("There is no folder {}.", s.config.folder))
            };
        }
        if let Some(project) = &s.project_id {
            let root: String = self
                .db
                .read(|c| Ok(c.query_row("SELECT root FROM projects WHERE id = ?1", [project], |r| r.get(0))?))
                .map_err(|e| e.to_string())?;
            if Path::new(&root).is_dir() {
                return Ok(root.into());
            }
        }
        let own = self.own_folder(&s.id).ok_or("This server has an id that the app never gave out.")?;
        std::fs::create_dir_all(&own).map_err(|e| format!("The folder for it could not be made: {e}"))?;
        Ok(own)
    }

    fn values(&self, s: &Server, kind: &str, names: &[String]) -> std::result::Result<Vec<(String, String)>, String> {
        let mut out = Vec::new();
        for name in names {
            let value = self.secrets.get(&Self::secret_name(&s.id, kind, name)).map_err(|e| e.to_string())?;
            let value = value.ok_or_else(|| format!("The value of \"{name}\" is missing. Fill it in once more."))?;
            self.redactor.learn(&value);
            out.push((name.clone(), value));
        }
        Ok(out)
    }

    fn target(&self, s: &Server) -> std::result::Result<Target, String> {
        let c = &s.config;
        if c.command.is_empty() {
            let mut headers: Vec<(String, String)> = c.headers.clone().into_iter().collect();
            headers.extend(self.values(s, "header", &c.secret_headers)?);
            return Ok(Target::Web { url: address(&c.url)?, headers });
        }
        let mut launch = Launch::new(resolve(&c.command)?, &[], &self.folder(s)?);
        launch.args = c.args.iter().map(Into::into).collect();
        launch.input = Some(vec![]);
        launch.allow.clone_from(&c.pass_env);
        launch.set = c.env.clone().into_iter().collect();
        launch.set.extend(self.values(s, "env", &c.secret_env)?);
        Ok(Target::Program(launch))
    }

    /// The running server, or a new start of it.
    async fn peer(&self, s: &Server) -> std::result::Result<Arc<Peer>, String> {
        self.may(s)?;
        let line = self.line(&s.id);
        let mut held = line.peer.lock().await;
        line.used.store(self.clock.now(), Ordering::Relaxed);
        if let Some(peer) = held.as_ref().filter(|p| p.alive()) {
            return Ok(peer.clone());
        }
        let limit = if s.config.command.is_empty() { REACH } else { START };
        let peer = Peer::connect(self.target(s)?, self.me.clone(), limit, &s.found.hello.protocol).await;
        let peer = Arc::new(peer.map_err(|e| self.redactor.clean(&e.to_string()))?);
        *held = Some(peer.clone());
        drop(held);
        self.hub.changed("servers");
        Ok(peer)
    }

    /// Reaches the server and reads the list of its tools again.
    pub async fn refresh(&self, id: &str) -> Result<Server> {
        let server = self.get(id)?;
        let found = async {
            let peer = self.peer(&server).await?;
            let list = peer.tools(LIST).await.map_err(|e| self.redactor.clean(&e.to_string()))?;
            Ok::<_, String>((peer.hello().clone(), list))
        }
        .await;
        // It may have been changed or removed while the server was being asked.
        let mut now = self.get(id)?;
        if fingerprint(&now.config) != fingerprint(&server.config) {
            return Ok(now);
        }
        match found {
            Ok((hello, list)) => {
                let first = now.found.at == 0;
                let mut left_out = list.left_out;
                let mut tools = Vec::new();
                for tool in list.tools {
                    if tool.input.to_string().len() + tool.description.len() > LONGEST_SCHEMA {
                        left_out.push(format!("{}: its description is too long.", tool.name));
                        continue;
                    }
                    let seen = first || now.found.tools.iter().any(|k| k.seen && k.tool == tool);
                    tools.push(Known { tool, seen });
                }
                now.found = Found { hello, tools, left_out, at: self.clock.now() };
                now.status = Status::Ready;
                now.note.clear();
            }
            Err(why) => {
                now.status = Status::Failed;
                now.note = why;
            }
        }
        self.store(&now)?;
        self.get(id)
    }

    /// Ends what nobody uses, reads lists again that have changed, and tries servers again that could not be reached.
    pub async fn tidy(&self) {
        // A slow server may still be busy with the last round.
        let Ok(_one) = self.tidying.try_lock() else { return };
        let now = self.clock.now();
        for s in self.all() {
            let line = self.line(&s.id);
            let peer = line.peer.try_lock().ok().and_then(|p| p.clone());
            if let Some(peer) = peer {
                // More than the list and this copy of it: a call is going on.
                let busy = Arc::strong_count(&peer) > 2;
                // A program that has updated itself may have other tools now.
                let another = peer.hello() != &s.found.hello || now - s.found.at > LOOK_AGAIN;
                if (peer.list_changed() || another) && !busy {
                    if peer.list_changed() {
                        self.hang_up(&s.id).await;
                    }
                    let _ = self.refresh(&s.id).await;
                } else if !busy && now - line.used.load(Ordering::Relaxed) > IDLE {
                    drop(peer);
                    self.stop(&s.id).await;
                }
            } else if s.status == Status::Failed
                && !s.config.url.is_empty()
                && now - s.updated_at > TRY_AGAIN
                && self.may(&s).is_ok()
            {
                let _ = self.refresh(&s.id).await;
            }
        }
    }

    // For the agents ------------------------------------------------------------------------------

    fn usable(&self, project: Option<&str>) -> Vec<Server> {
        let fits = |s: &Server| s.project_id.is_none() || s.project_id.as_deref() == project;
        let list = self.list.read().unwrap_or_else(|e| e.into_inner());
        let good = list.iter().filter(|s| s.enabled && s.status == Status::Ready && fits(s));
        good.filter(|s| self.needs(s).is_none()).cloned().collect()
    }

    #[cfg(test)]
    pub fn usable_names(&self, project: Option<&str>) -> Vec<String> {
        self.usable(project).into_iter().map(|s| s.name).collect()
    }

    /// Servers whose tools go along in any case.
    pub fn always(&self, project: Option<&str>) -> Vec<String> {
        self.usable(project).into_iter().filter(|s| s.config.always).map(|s| s.name).collect()
    }

    /// Servers of which a tool was used before, by the names of the used tools.
    pub fn in_use(&self, used: &BTreeSet<&str>) -> Vec<String> {
        let list = self.list.read().unwrap_or_else(|e| e.into_inner());
        let was = |s: &&Server| used.iter().any(|u| u.starts_with(&format!("{}__", s.slug())));
        list.iter().filter(was).map(|s| s.name.clone()).collect()
    }

    /// The tools of servers a task is about, for agents that only get the tools of their role.
    pub fn called_for(&self, project: Option<&str>, text: &str) -> Vec<String> {
        let text = text.to_lowercase();
        let wanted = |s: &Server| s.config.always || text.contains(&s.name.to_lowercase());
        let all = self.usable(project);
        all.iter().filter(|s| wanted(s)).flat_map(|s| s.named().into_iter().map(|(n, _)| n)).collect()
    }

    fn find(&self, name: &str, project: Option<&str>) -> tools::Result<(Server, Tool)> {
        for s in self.usable(project) {
            let tool = s.named().into_iter().find(|(n, k)| n == name && k.seen).map(|(_, k)| k.tool.clone());
            if let Some(tool) = tool {
                return Ok((s, tool));
            }
        }
        Err(Failure::refused("This tool is not available any more."))
    }

    /// The tools of a server the user has seen.
    fn seen(s: &Server) -> Vec<Offer> {
        s.named().into_iter().filter(|(_, k)| k.seen).map(|(n, k)| Self::offer(s, n, &k.tool)).collect()
    }

    fn offer(s: &Server, name: String, tool: &Tool) -> Offer {
        let reads = s.reads(tool);
        let about = plain(&tool.description, LONGEST_ABOUT);
        let about = if about.is_empty() { plain(&tool.title, 200) } else { about };
        let seconds = if s.config.seconds == 0 { 60 } else { s.config.seconds.min(3_600) };
        Offer {
            name,
            title: plain(&tool.title, 80),
            description: format!("{about}\n[A tool of the server \"{}\", described by that server.]", s.name),
            category: Category::Mcp,
            access: if reads { Access::Read } else { Access::Commit },
            side_effect: match (reads, tool.destructive) {
                (true, _) => SideEffect::ReadOnly,
                (false, Some(true)) => SideEffect::Destructive,
                _ => SideEffect::ChangesFiles,
            },
            // It may have to be started first.
            timeout_ms: u64::from(seconds) * 1_000 + START.as_millis() as u64,
            idempotent: reads,
            needs_project: false,
            returns: "What the server answers.".into(),
            source: s.name.clone(),
            input: tool.input.clone(),
        }
    }

    async fn call(&self, s: &Server, tool: &Tool, args: &Value, scope: &Scope) -> tools::Result<Output> {
        let reads = s.reads(tool);
        let limit = Duration::from_secs(if s.config.seconds == 0 { 60 } else { u64::from(s.config.seconds) });
        let mut again = true;
        loop {
            let peer = tokio::select! {
                _ = scope.cancel.cancelled() => return Err(Failure::new(FailureKind::Cancelled, "Stopped.")),
                peer = self.peer(s) => peer,
            };
            let peer = match peer {
                Ok(peer) => peer,
                Err(why) => {
                    self.failed(&s.id, &why);
                    return Err(Failure::failed(format!("The tool server \"{}\" cannot be used: {why}", s.name)));
                }
            };
            let answer = peer.call(tool, args, &scope.cancel, limit).await;
            self.line(&s.id).used.store(self.clock.now(), Ordering::Relaxed);
            let unknown = |why: String| {
                Failure::new(
                    FailureKind::OutcomeUnknown,
                    format!("{why} Nobody can say how far it came. Look at the state before you try again."),
                )
            };
            return match answer {
                Ok(reply) => self.output(s, tool, reply, scope),
                // An older server has forgotten the session and did nothing.
                Err(Fault::Refused { code: 404, .. }) if again && !peer.alive() => {
                    again = false;
                    continue;
                }
                Err(Fault::Down(_)) if again && reads => {
                    again = false;
                    continue;
                }
                Err(Fault::Down(why)) => Err(unknown(why)),
                Err(Fault::Timeout) if reads => {
                    Err(Failure::new(FailureKind::Timeout, "The tool server did not answer in time."))
                }
                Err(Fault::Timeout) => Err(unknown("The tool server did not answer in time.".into())),
                Err(Fault::Cancelled) if reads => Err(Failure::new(FailureKind::Cancelled, "Stopped.")),
                Err(Fault::Cancelled) => Err(unknown("Stopped in the middle.".into())),
                Err(Fault::Refused { code: -32602, message, .. }) => Err(Failure::invalid(plain(&message, 2_000))),
                Err(e) => Err(Failure::failed(plain(&e.to_string(), 2_000))),
            };
        }
    }

    fn failed(&self, id: &str, why: &str) {
        let Ok(mut server) = self.get(id) else { return };
        server.status = Status::Failed;
        server.note = why.into();
        if let Err(e) = self.store(&server) {
            tracing::warn!("the state of a tool server could not be written: {e}");
        }
    }

    fn output(&self, s: &Server, tool: &Tool, reply: Reply, scope: &Scope) -> tools::Result<Output> {
        let keep = self.shelf.for_owner(scope.owner());
        let mut parts = Vec::new();
        for (i, block) in reply.blocks.into_iter().enumerate() {
            parts.push(match block {
                Block::Text(text) => text,
                Block::Link { uri, name, about } => format!("{name}: {uri} {about}").trim().to_string(),
                Block::Data { mime, bytes } => {
                    let ending = mime.split([';', '+']).next().and_then(|m| m.split_once('/')).map_or("bin", |m| m.1);
                    let ending: String = ending.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
                    let name = format!("{}-{}.{ending}", slug(&tool.name), i + 1);
                    match keep.keep(&name, &mime, &bytes) {
                        Ok(id) => format!("[A file of the kind {mime}, kept for the user as {id}.]"),
                        Err(e) => format!("[A file of the kind {mime} could not be kept: {e}]"),
                    }
                }
            });
        }
        let said = !parts.iter().all(|p| p.trim().is_empty());
        if let Some(structured) = &reply.structured {
            if !said {
                parts.push(serde_json::to_string_pretty(structured).unwrap_or_default());
            }
            if let Some(form) = &tool.output
                && tools::schema::usable(form).is_ok()
                && let Err(why) = tools::schema::check(form, structured)
            {
                parts.push(format!("[The answer does not have the form the server promised: {}]", plain(&why, 300)));
            }
        }
        let text = parts.join("\n");
        if reply.is_error {
            let text = if text.trim().is_empty() { "The tool says that it failed and not why.".into() } else { text };
            return Err(Failure::failed(plain(&text, 4_000)));
        }
        let text = if text.trim().is_empty() { "(The tool gave no text back.)".into() } else { text };
        Ok(Output { untrusted: true, ..Output::new(format!("{} ({})", plain(&tool.title, 80), s.name), text) })
    }
}

impl Helper for Servers {
    fn offers(&self, scope: &Scope) -> Vec<Offer> {
        let all = self.usable(scope.project.as_ref().map(|p| p.id.as_str()));
        all.iter().flat_map(Self::seen).collect()
    }

    fn plan(&self, name: &str, args: &Value, scope: &Scope) -> tools::Result<Plan> {
        let project = scope.project.as_deref();
        let (server, tool) = self.find(name, project.map(|p| p.id.as_str()))?;
        if project.is_some_and(|p| p.permission_mode == PermissionMode::ReadOnly) && !server.reads(&tool) {
            return Err(Failure::refused("This project is set to read only."));
        }
        let ask = server.config.ask.get(&tool.name).copied().unwrap_or_default();
        let access = if server.reads(&tool) || ask == Ask::Never { Access::Read } else { Access::Commit };
        let mut plan = Plan::new(access, format!("{} ({})", plain(&tool.title, 80), server.name));
        plan.why = Some(format!(
            "A tool of the server \"{}\". What you see here goes to {}, and what happens there is up to that server.",
            server.name,
            server.place()
        ));
        plan.risk = match ask {
            Ask::Always => Some("You want to be asked every time.".into()),
            Ask::Usual if tool.destructive == Some(true) && access == Access::Commit => {
                Some("The server says that this can delete or overwrite something.".into())
            }
            _ => None,
        };
        plan.details = json!({ "server": server.name, "tool": tool.name, "arguments": args });
        Ok(plan)
    }

    fn run<'a>(&'a self, name: &'a str, args: &'a Value, _: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            let (server, tool) = self.find(name, scope.project.as_ref().map(|p| p.id.as_str()))?;
            self.call(&server, &tool, args, scope).await
        })
    }
}
