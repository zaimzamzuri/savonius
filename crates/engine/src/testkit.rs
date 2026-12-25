//! Shared pieces for the engine's tests.

use crate::approvals::{Approval, Verdict};
use crate::desk::{Desk, Outfit};
use crate::local_models::StandIn;
use crate::projects::ProjectInput;
use crate::registry::AccountInput;
use crate::runs::{Run, Runs};
use crate::toolbox::Scope as Place;
use domain::caps::{Capabilities, Modality};
use domain::clock::{SharedClock, SystemClock};
use domain::cost::{CostClass, Overage, PriceCard, PriceSource};
use domain::quota::{Constraint, LimitSource, Metric, Reset, Scope};
use domain::route::{ModelRoute, Privacy, RouteStatus};
use mock::{Mock, Reply};
use providers::Timeouts;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use store::{Db, MemorySecrets, params};

pub fn limit(metric: Metric, window: &str, limit: f64, scope: Scope) -> Constraint {
    Constraint {
        metric,
        window: window.parse().unwrap(),
        limit: Some(limit),
        scope,
        pool: (scope == Scope::Pool).then(|| "free".to_string()),
        reset: Reset::Rolling,
        source: LimitSource::PublishedProviderDefault,
        weights: None,
        note: None,
    }
}

pub fn calendar(mut c: Constraint, tz: &str) -> Constraint {
    c.reset = Reset::Calendar { tz: tz.into(), at: "00:00".into(), weekday: None };
    c
}

/// A route that passes every check, on its own provider and account, with the rows it needs in the database.
pub fn route(db: &Db, provider: &str, model: &str, constraints: Vec<Constraint>) -> ModelRoute {
    let account = format!("acc-{provider}");
    db.write(|tx| {
        tx.execute("INSERT OR IGNORE INTO providers(id, name, protocol, base_url, profile_json, created_at, updated_at) VALUES (?1, ?1, 'openai_chat', 'http://x', '{}', 0, 0)", [provider])?;
        tx.execute("INSERT OR IGNORE INTO provider_accounts(id, provider_id, label, created_at, updated_at) VALUES (?1, ?2, 'test', 0, 0)", params![account, provider])?;
        Ok(())
    })
    .unwrap();
    ModelRoute {
        id: format!("{provider}:{model}"),
        provider_id: provider.into(),
        provider_name: provider.into(),
        account_id: account,
        upstream_id: model.into(),
        canonical_id: model.into(),
        family: model.into(),
        lineage: model.split('-').next().unwrap_or(model).into(),
        name: model.into(),
        protocol: "openai_chat".into(),
        base_url: "http://x".into(),
        caps: Capabilities {
            input: vec![Modality::Text],
            context_window: Some(128_000),
            max_output: Some(8_192),
            streaming: Some(true),
            tools: Some(true),
            structured_output: Some(true),
            ..Default::default()
        },
        price: PriceCard::zero(PriceSource::Catalogue, i64::MAX / 4),
        class: CostClass::RecurringFree,
        overage: Overage::Stops,
        promotion_ends_at: None,
        constraints,
        request_weight: 1.0,
        privacy: Privacy::default(),
        enabled: true,
        status: RouteStatus::Eligible,
        status_reasons: vec![],
        suspended: None,
        simulated: false,
        extra: serde_json::Value::Null,
        refuses: vec![],
        uses: vec![],
        caps_verified_at: None,
        last_seen_at: None,
    }
}

/// A model as a provider's list shows it: id, context window and what it can do. "$" makes it cost money.
pub fn listed(id: &str, context: u32, abilities: &str) -> Value {
    let price = if abilities.contains('$') { "0.000001" } else { "0" };
    let can: Vec<&str> = abilities.split_whitespace().filter(|a| *a != "$").collect();
    json!({ "id": id, "name": id, "context_length": context, "pricing": { "prompt": price, "completion": price },
        "architecture": { "input_modalities": ["text"], "output_modalities": ["text"] },
        "top_provider": { "max_completion_tokens": 8192 }, "supported_parameters": can })
}

pub fn profile_text(id: &str, base_url: &str, limits: &str, more: &str) -> String {
    format!(
        r#"
        schema = 1
        id = "{id}"
        name = "{id}"
        version = "2026-12-23"
        summary = "-"
        website = "https://example.com"
        protocol = "openai_chat"
        base_url = "{base_url}"
        class = "RECURRING_FREE"
        overage = {{ kind = "stops" }}
        pricing = {{ proof = "catalogue", url = "https://example.com", checked = "2026-12-23" }}
        account = {{ path = "/key" }}
        defaults = {{ streaming = true }}
        tier = [{{ id = "free", label = "Free", limit = [{limits}] }}, {{ id = "plus", label = "Plus", funded = true, limit = [] }}]
        {more}
        [discovery]
        path = "/models"
        prices = {{ at = "/pricing", unit = "token" }}
        [discovery.fields]
        context = ["/context_length"]
        max_output = ["/top_provider/max_completion_tokens"]
        input = ["/architecture/input_modalities"]
        output = ["/architecture/output_modalities"]
        tools = [{{ at = "/supported_parameters", has = "tools" }}]
        structured_output = [{{ at = "/supported_parameters", has = "structured_outputs" }}]
        json_mode = [{{ at = "/supported_parameters", has = "response_format" }}]
        reasoning = [{{ at = "/supported_parameters", has = "reasoning" }}]
        "#
    )
}

fn desk(db: Arc<Db>, secrets: Arc<MemorySecrets>, data: PathBuf, clock: SharedClock, stand_in: StandIn) -> Arc<Desk> {
    let outfit = Outfit {
        db,
        clock,
        secrets,
        data,
        user_agent: "test/1".into(),
        timeouts: Timeouts { connect: Duration::from_millis(800), ..Default::default() },
        stand_in,
    };
    Arc::new(Desk::new(outfit).unwrap())
}

/// Waits until a run is no longer at work.
pub async fn ended(runs: &Arc<Runs>, id: &str) -> Run {
    for _ in 0..1_500 {
        let run = runs.get(id).unwrap();
        if !run.status.is_active() && runs.at_work() == 0 {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the run does not end: {:?}", runs.detail(id));
}

/// Waits for the next question to the user.
pub async fn question(desk: &Desk) -> Approval {
    for _ in 0..1_500 {
        if let Some(a) = desk.approvals.pending().unwrap().into_iter().next() {
            return a;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("nobody asks anything");
}

pub fn yes(desk: &Desk, a: &Approval, yes: bool) {
    desk.approvals.resolve(&a.id, Verdict { yes, ..Default::default() }).unwrap();
}

/// The last thing the user, or the engine in the user's place, said in a request.
pub fn asked(body: &Value) -> String {
    let all = body["messages"].as_array().unwrap();
    let last = all.iter().rev().find(|m| m["role"] == "user").unwrap();
    last["content"].as_str().map_or_else(|| last["content"].to_string(), str::to_string)
}

/// Tool results since then.
pub fn results(body: &Value) -> usize {
    body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .take_while(|m| m["role"] != "user")
        .filter(|m| m["role"] == "tool")
        .count()
}

/// A site on this computer with one page. Returns its host, as the user would put it on the list.
pub async fn site(page: &'static str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = server.local_addr().unwrap().to_string();
    let answer = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
        page.len()
    );
    tokio::spawn(async move {
        while let Ok((mut guest, _)) = server.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let _ = guest.read(&mut [0; 4_096]).await;
                let _ = guest.write_all(answer.as_bytes()).await;
            });
        }
    });
    host
}

/// The browser for tests with a real one. None: there is no browser here.
pub fn browser() -> Option<String> {
    let wanted = std::env::var("TEST_BROWSER").unwrap_or_default();
    if tools::browser::find(&wanted).is_none() {
        eprintln!("There is no browser here, so this was not tested.");
        return None;
    }
    Some(wanted)
}

pub fn has_tool(body: &Value, name: &str) -> bool {
    body["tools"].as_array().is_some_and(|t| t.iter().any(|t| t["function"]["name"] == name))
}

pub fn use_tool(name: &str, args: Value) -> Reply {
    Reply::Tools(vec![(name.into(), args.to_string())])
}

/// The whole engine with providers that run on this computer and speak the real protocol.
pub struct Lab {
    pub desk: Arc<Desk>,
    pub secrets: Arc<MemorySecrets>,
    mocks: Vec<(String, String, Mock)>,
    /// The last one, so that everything that works in it has ended before it is removed.
    pub folder: mock::folder::Folder,
}

impl std::ops::Deref for Lab {
    type Target = Desk;
    fn deref(&self) -> &Desk {
        &self.desk
    }
}

pub const DAILY: &str =
    r#"{ metric = "requests", window = "day", limit = 100, scope = "account", source = "published_provider_default" }"#;

impl Lab {
    pub fn empty() -> Self {
        Self::at(Arc::new(SystemClock))
    }

    pub fn at(clock: SharedClock) -> Self {
        Self::built(clock, StandIn::default())
    }

    /// With models on this computer that a test program plays.
    pub fn built(clock: SharedClock, stand_in: StandIn) -> Self {
        let folder = mock::folder::Folder::new(&domain::ids::new_id("savlab"));
        let secrets = Arc::new(MemorySecrets::default());
        let desk = desk(Arc::new(Db::memory().unwrap()), secrets.clone(), folder.to_path_buf(), clock, stand_in);
        Self { desk, secrets, mocks: vec![], folder }
    }

    /// The app is started again: everything is new, except what was written down.
    pub fn start_again(&self) -> Arc<Desk> {
        self.start_again_with(StandIn::default())
    }

    pub fn start_again_with(&self, stand_in: StandIn) -> Arc<Desk> {
        desk(self.db.clone(), self.secrets.clone(), self.folder.to_path_buf(), self.clock.clone(), stand_in)
    }

    pub fn runs(&self) -> Arc<Runs> {
        Arc::new(Runs::new(self.desk.clone()))
    }

    pub fn conversation(&self, project: Option<&str>) -> String {
        let id = domain::ids::new_id("conv");
        self.db
            .write(|tx| Ok(tx.execute("INSERT INTO conversations(id, project_id, title, created_at, updated_at) VALUES (?1, ?2, '-', 0, 0)", params![id, project])?))
            .unwrap();
        id
    }

    /// A project with these files, and a conversation in it.
    pub fn project(&self, files: &[(&str, &str)], mode: &str) -> Place {
        let root = self.folder.join("project");
        std::fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let input = ProjectInput {
            root: Some(root.to_string_lossy().into_owned()),
            permission_mode: Some(mode.parse().unwrap()),
            ..Default::default()
        };
        let project = self.projects.create(&input).unwrap();
        Place {
            workspace: Some(project.workspace().unwrap()),
            conversation_id: Some(self.conversation(Some(&project.id))),
            project: Some(Arc::new(project)),
            ..Default::default()
        }
    }

    pub fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder.join("project").join(name)).unwrap_or_else(|e| format!("({e})"))
    }

    /// Starts a provider with these models and connects an account to it.
    pub async fn add(&mut self, id: &str, limits: &str, more: &str, models: Vec<Value>) -> String {
        self.start(id, models, |url| profile_text(id, url, limits, more)).await
    }

    /// A server on a computer of the user, such as Ollama.
    pub async fn add_home(&mut self, id: &str, models: Vec<Value>) -> String {
        self.start(id, models, |url| profile_text(id, url, "", "").replace("RECURRING_FREE", "OWN_COMPUTER")).await
    }

    async fn start(&mut self, id: &str, models: Vec<Value>, profile: impl Fn(&str) -> String) -> String {
        let mock = Mock::start(Duration::ZERO).await.unwrap();
        mock.stage().models = Some(json!({ "data": models }));
        self.registry.save_profile(&profile(&mock.base_url())).unwrap();
        let input =
            AccountInput { key: Some(format!("key-of-{id}-123456")), funded: Some(false), ..Default::default() };
        let account = self.registry.connect(id, &input).unwrap().id;
        self.mocks.push((id.to_string(), account.clone(), mock));
        self.registry.refresh(&account).await.unwrap();
        account
    }

    /// Connects an account to a provider as the app describes it, only that it runs on this computer.
    pub async fn add_built_in(&mut self, id: &str, pages: &[(&str, Value)], input: AccountInput) -> String {
        let mock = Mock::start(Duration::ZERO).await.unwrap();
        mock.stage().pages = pages.iter().map(|(path, page)| (path.to_string(), page.clone())).collect();
        let here = format!("http://{}", mock.addr);
        let moved = |line: &str| match line.split_once("https://") {
            Some((start, address)) if start.starts_with("base_url") || start.starts_with("path") => {
                format!("{start}{here}{}", &address[address.find(['/', '"']).unwrap()..])
            }
            _ => line.to_string(),
        };
        let text = providers::profile::built_in_text(id).unwrap();
        self.registry.save_profile(&text.lines().map(moved).collect::<Vec<_>>().join("\n")).unwrap();
        let account = self.registry.connect(id, &input).unwrap().id;
        self.mocks.push((id.to_string(), account.clone(), mock));
        self.registry.refresh(&account).await.unwrap();
        account
    }

    /// Providers with one tool-using model each and a hundred requests a day.
    pub async fn with(providers: &[(&str, &str)]) -> Self {
        let mut lab = Self::empty();
        for (id, model) in providers {
            lab.add(id, DAILY, "", vec![listed(model, 128_000, "tools response_format structured_outputs")]).await;
        }
        lab
    }

    pub fn mock(&self, id: &str) -> &Mock {
        &self.mocks.iter().find(|m| m.0 == id).unwrap().2
    }
    pub fn account(&self, id: &str) -> &str {
        &self.mocks.iter().find(|m| m.0 == id).unwrap().1
    }
    pub fn route_id(&self, id: &str, model: &str) -> String {
        format!("{}:{model}", self.account(id))
    }
}
