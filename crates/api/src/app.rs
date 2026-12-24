//! Starts everything in the right order, keeps the house clean while it runs, and stops it again.

use crate::door::PublicDoor;
use crate::keys::Keys;
use crate::log;
use domain::brand::{VERSION, brand};
use domain::chat::{ChatRequest, Message};
use domain::clock::{HOUR, MINUTE, SharedClock, SystemClock};
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_secret;
use domain::task::RunStatus;
use engine::backup::{self, Back, Backup, Why};
use engine::bench::Bench;
use engine::desk::{Desk, Outfit};
use engine::gateway::{Answer, Order};
use engine::registry::{Account, AccountInput, PRACTICE, RefreshReport};
use engine::runs::{RunFilter, Runs};
use engine::settings::Settings;
use futures_util::future::{BoxFuture, join_all};
use mock::Mock;
use serde_json::json;
use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use store::{Db, SecretStore};
use tokio_util::sync::CancellationToken;

/// What only the program around the engine can do.
pub trait Shell: Send + Sync {
    /// Lets the user choose a folder. None: this program has no window for that.
    fn pick_folder(&self) -> Option<BoxFuture<'static, Option<PathBuf>>> {
        None
    }
    /// True for the desktop app, false for a browser.
    fn is_desktop(&self) -> bool {
        false
    }
    /// Brings the window to the front. False: there is no window to bring.
    fn show(&self) -> bool {
        false
    }
    /// The user wants the window gone. `stay`: what is at work goes on without it.
    fn leave(&self, _stay: bool) {}
    /// Ends the program in a moment and starts it again. False: only the user can do that.
    fn restart(&self) -> bool {
        false
    }
    /// The settings changed, and some of them are about the frame around the window.
    fn dress(&self, _settings: &Settings) {}
}

/// For the command line, where the window is a page in the browser.
pub struct Plain;
impl Shell for Plain {}

pub struct Start {
    /// The app's own folder. Everything it keeps is in there, except the keys.
    pub data: PathBuf,
    pub secrets: Arc<dyn SecretStore>,
    pub shell: Arc<dyn Shell>,
    /// The pause between two pieces of a practice answer.
    pub pace: Duration,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The address of the one that is already at work, if it can be read.
    #[error("The app is already open.")]
    AlreadyOpen(Option<String>),
    /// The database cannot be read. A backup can take its place.
    #[error("The app's data is damaged and cannot be opened ({0}).")]
    Damaged(String),
    #[error("{0}")]
    Failed(String),
}

impl From<store::Error> for StartError {
    fn from(e: store::Error) -> Self {
        use store::rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        match &e {
            store::Error::Sqlite(why) if matches!(why.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)) => {
                Self::Damaged(why.to_string())
            }
            _ => Self::Failed(e.to_string()),
        }
    }
}

pub struct App {
    pub desk: Arc<Desk>,
    pub runs: Arc<Runs>,
    pub bench: Arc<Bench>,
    pub keys: Keys,
    pub shell: Arc<dyn Shell>,
    /// Whoever knows it may do everything the window can do. New at every start.
    pub token: String,
    pub started_at: i64,
    pub stop: CancellationToken,
    pub(crate) public: tokio::sync::Mutex<PublicDoor>,
    /// Which route answered a conversation of another program, so that it stays there.
    pub(crate) habits: Mutex<HashMap<String, String>>,
    practice: tokio::sync::Mutex<Option<Mock>>,
    pace: Duration,
    /// When the models of an account were last asked for, whether that worked or not.
    asked: Mutex<HashMap<String, i64>>,
    problems: Mutex<Vec<String>>,
    /// Why the last copy of everything could not be made. Gone as soon as one works.
    no_backup: Mutex<Option<String>>,
    /// What this start brought back, or why it could not.
    pub back: Option<Result<Back, String>>,
    /// Held as long as the app runs, so that no second one works on the same data.
    _lock: File,
}

pub(crate) fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn own(e: store::Error) -> ProviderError {
    ProviderError::not_sent(ErrorKind::InvalidRequest, e.to_string())
}

/// Tells other programs of the same user, such as the command line, where the open app is.
const NOTE: &str = "open.json";

impl App {
    /// The start both programs use: this system's credential manager, a log on disk, and the user's own folder.
    pub async fn usual(data: PathBuf, shell: Arc<dyn Shell>, aloud: bool) -> Result<Arc<Self>, StartError> {
        std::fs::create_dir_all(&data)
            .map_err(|e| StartError::Failed(tools::path::explain(&e, &data, &data.to_string_lossy())))?;
        let log = crate::log::start(&data.join("logs"), aloud);
        let secrets = store::system_secrets(&brand().identifier)?;
        let app = Self::start(Start { data, secrets, shell, pace: Duration::from_millis(18) }).await?;
        log.knows(app.desk.redactor.clone());
        Ok(app)
    }

    pub async fn start(start: Start) -> Result<Arc<Self>, StartError> {
        let Start { data, secrets, shell, pace } = start;
        let failed = |e: std::io::Error| StartError::Failed(tools::path::explain(&e, &data, &data.to_string_lossy()));
        std::fs::create_dir_all(&data).map_err(failed)?;
        let lock = File::options().create(true).truncate(false).write(true).open(data.join("lock")).map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StartError::AlreadyOpen(where_open(&data).map(|o| o.0))),
            Err(TryLockError::Error(e)) => return Err(failed(e)),
        }
        let clock: SharedClock = Arc::new(SystemClock);
        let back = backup::finish(&data, clock.now());
        let db = Arc::new(Db::open(&data.join("app.db"))?);
        let desk = Arc::new(Desk::new(Outfit {
            db: db.clone(),
            clock: clock.clone(),
            secrets,
            data: data.clone(),
            user_agent: format!("{}/{VERSION}", brand().slug),
            timeouts: Default::default(),
        })?);
        // Nothing is at work yet. Whatever says that it is belongs to an earlier start that did not end well.
        desk.quotas.recover()?;
        desk.gateway.recover()?;
        desk.toolbox.recover()?;
        desk.approvals.recover()?;
        let runs = Arc::new(Runs::new(desk.clone()));
        let interrupted = runs.recover()?;
        let bench = Arc::new(Bench::new(desk.clone()));
        bench.recover()?;
        let app = Arc::new(Self {
            keys: Keys::new(db, clock.clone()),
            token: new_secret(""),
            started_at: clock.now(),
            stop: CancellationToken::new(),
            public: Default::default(),
            habits: Mutex::default(),
            practice: Default::default(),
            pace,
            asked: Mutex::default(),
            problems: Mutex::default(),
            no_backup: Mutex::default(),
            back,
            _lock: lock,
            desk,
            runs,
            bench,
            shell,
        });
        tracing::info!("{} {VERSION} started, {interrupted} runs were interrupted", brand().name);
        match &app.back {
            Some(Ok(b)) => {
                tracing::info!("the backup {} was brought back", b.backup.name);
                b.left_out.iter().for_each(|what| tracing::info!("{what}"));
            }
            Some(Err(why)) => app.trouble(why.clone()),
            None => {}
        }
        app.follow_settings().await;
        tokio::spawn(keep_house(app.clone()));
        Ok(app)
    }

    /// Does what the settings say about the parts that run on their own.
    pub async fn follow_settings(self: &Arc<Self>) {
        let settings = self.desk.settings.get();
        if let Err(e) = self.set_practice(settings.data.practice).await {
            self.trouble(format!("The practice provider could not be started: {e}"));
        }
        let level = settings.data.log_level.as_str();
        log::set_level(if settings.data.log_words && level != "debug" { "info" } else { level });
        crate::door::follow(self, &settings.api).await;
        self.shell.dress(&settings);
    }

    async fn set_practice(self: &Arc<Self>, on: bool) -> Result<(), String> {
        let mut now = self.practice.lock().await;
        if on && now.is_none() {
            let mock = Mock::start(self.pace).await.map_err(|e| e.to_string())?;
            self.desk.registry.add_practice(&mock.base_url()).map_err(|e| e.to_string())?;
            self.desk.registry.refresh(PRACTICE).await.map_err(|e| e.message)?;
            *now = Some(mock);
        } else if !on && now.is_some() {
            self.desk.registry.remove_practice();
            *now = None;
        } else {
            return Ok(());
        }
        self.desk.hub.changed("models");
        Ok(())
    }

    /// Something the user should know, shown until the app is started again.
    pub fn trouble(&self, text: String) {
        tracing::warn!("{text}");
        let mut all = held(&self.problems);
        if !all.contains(&text) {
            all.push(text);
        }
        drop(all);
        self.desk.hub.changed("state");
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = held(&self.problems).clone();
        out.extend(held(&self.no_backup).clone());
        out.extend(self.desk.registry.profile_problems());
        out.extend(self.desk.words().problems.clone());
        out
    }

    // Backups ------------------------------------------------------------------------------------

    /// Where copies go.
    pub fn backups(&self) -> PathBuf {
        match self.desk.settings.get().data.backup_folder.as_str() {
            "" => backup::usual_folder(&self.desk.data),
            chosen => chosen.into(),
        }
    }

    /// Makes a copy of everything now, and removes old ones that nobody asked for.
    pub async fn back_up(self: &Arc<Self>, why: Why) -> store::Result<Backup> {
        let (desk, folder) = (self.desk.clone(), self.backups());
        let work = tokio::task::spawn_blocking(move || {
            let made = backup::make(&desk.db, &desk.data, &folder, why, desk.clock.now())?;
            backup::prune(&backup::list(&desk.data, &folder), desk.settings.get().data.keep_backups as usize);
            Ok(made)
        });
        let made = work.await.unwrap_or_else(|e| Err(store::Error::other(format!("The app made a mistake: {e}"))));
        self.desk.hub.changed("backups");
        made
    }

    /// The copy the app makes by itself, when it is time for one. True: it made one.
    pub async fn back_up_if_due(self: &Arc<Self>) -> bool {
        let days = self.desk.settings.get().data.backup_every_days;
        let count = |sql: &str| self.desk.db.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)).unwrap_or(0);
        let nothing = count("SELECT count(*) FROM conversations") == 0
            && count("SELECT count(*) FROM provider_accounts WHERE id <> 'practice'") == 0;
        if days == 0 || nothing {
            return false;
        }
        let (data, folder, now) = (self.desk.data.clone(), self.backups(), self.desk.clock.now());
        let all = tokio::task::spawn_blocking(move || backup::list(&data, &folder)).await.unwrap_or_default();
        // Nothing else is written while a copy is made, so one that is due waits for a pause. But not for ever.
        let busy = self.runs.at_work() > 0 || self.bench.at_work();
        if !backup::is_due(&all, if busy { days + 1 } else { days }, now) {
            return false;
        }
        let made = self.back_up(Why::Itself).await;
        let problem = made.as_ref().err().map(|e| {
            format!("The app could not make its backup. {e} You can choose another folder under Settings > Data.")
        });
        if let Some(problem) = &problem {
            tracing::warn!("{problem}");
        }
        let before = std::mem::replace(&mut *held(&self.no_backup), problem.clone());
        if before != problem {
            self.desk.hub.changed("state");
        }
        made.is_ok()
    }

    // Accounts -----------------------------------------------------------------------------------

    /// Asks a provider for its models and limits again.
    pub async fn refresh(self: &Arc<Self>, account_id: &str) -> Result<RefreshReport, ProviderError> {
        held(&self.asked).insert(account_id.into(), self.desk.clock.now());
        let result = self.desk.registry.refresh(account_id).await;
        match &result {
            Ok(report) => {
                let times = json!(&*held(&self.asked));
                self.desk.db.set_setting("asked", &times).map_err(own)?;
                tracing::info!("models of {account_id}: {} listed, {} free", report.models, report.free);
                if account_id != PRACTICE && self.desk.settings.get().data.practice {
                    // A real account takes over. Practice can be switched on again in the settings.
                    self.desk.settings.change(|s| s.data.practice = false).map_err(own)?;
                    self.set_practice(false).await.ok();
                    self.desk.hub.changed("settings");
                }
            }
            Err(e) => {
                tracing::warn!("models of {account_id}: {e}");
                if !matches!(e.kind, ErrorKind::AuthenticationFailed | ErrorKind::AccountNotEligible) {
                    let status = self.desk.registry.account(account_id).map_err(own)?.status;
                    self.desk.registry.set_account_status(account_id, &status, Some(&e.message)).map_err(own)?;
                }
            }
        }
        self.desk.hub.changed("providers");
        self.desk.hub.changed("models");
        result
    }

    /// Adds an account and looks at once whether it works. A key the provider refuses is not kept.
    pub async fn connect(
        self: &Arc<Self>,
        provider_id: &str,
        input: &AccountInput,
    ) -> Result<(Account, Option<RefreshReport>), ProviderError> {
        let registry = &self.desk.registry;
        let account = registry.connect(provider_id, input).map_err(own)?;
        match self.refresh(&account.id).await {
            Ok(report) => Ok((registry.account(&account.id).map_err(own)?, Some(report))),
            Err(e) if matches!(e.kind, ErrorKind::AuthenticationFailed | ErrorKind::AccountNotEligible) => {
                registry.remove_account(&account.id).map_err(own)?;
                self.desk.hub.changed("providers");
                Err(e)
            }
            // No internet at the moment, for example. The account shows what went wrong and is tried again later.
            Err(_) => Ok((registry.account(&account.id).map_err(own)?, None)),
        }
    }

    /// One small question to one of the account's models. It takes one request from the allowance.
    pub async fn try_account(self: &Arc<Self>, account_id: &str) -> Result<Answer, ProviderError> {
        let registry = &self.desk.registry;
        let request = ChatRequest {
            messages: vec![Message::user("Reply with the single word OK.")],
            max_output_tokens: Some(1_024),
            ..Default::default()
        };
        let job = self.small_job(account_id, &request)?;
        let answer = self.ask(Order::new(request, job, "test")).await;
        match &answer {
            Ok(_) => registry.set_account_status(account_id, "WORKING", None).map_err(own)?,
            Err(e) if e.kind == ErrorKind::AuthenticationFailed => {}
            Err(e) => {
                let status = registry.account(account_id).map_err(own)?.status;
                registry.set_account_status(account_id, &status, Some(&e.message)).map_err(own)?;
            }
        }
        self.desk.hub.changed("providers");
        answer
    }

    /// A request in one piece. It runs on its own, so that whoever asked can leave and the books are still closed.
    pub async fn ask(self: &Arc<Self>, order: Order) -> Result<Answer, ProviderError> {
        self.ask_and_watch(order, |_| {}).await
    }

    pub async fn ask_and_watch(
        self: &Arc<Self>,
        order: Order,
        watch: impl Fn(RunEvent) + Send + Sync + 'static,
    ) -> Result<Answer, ProviderError> {
        let _leaves = order.cancel.clone().drop_guard();
        let desk = self.desk.clone();
        let work = tokio::spawn(async move { desk.gateway.ask(order, &watch).await });
        work.await.unwrap_or_else(|e| {
            Err(ProviderError::new(ErrorKind::UnknownProviderError, format!("The app made a mistake: {e}")))
        })
    }

    /// Accounts whose models were asked for too long ago.
    fn due(&self) -> Vec<String> {
        let now = self.desk.clock.now();
        let every = self.desk.settings.get().network.refresh_hours as i64 * HOUR;
        let asked = held(&self.asked);
        let accounts = self.desk.registry.accounts().unwrap_or_default();
        accounts
            .into_iter()
            .filter(|a| a.id != PRACTICE && a.status != "FAILED" && self.desk.registry.is_on(&a.provider_id))
            // One that failed is asked again sooner.
            .filter(|a| {
                let pause = match &a.note {
                    // Nothing of it can be used before that.
                    _ if self.desk.registry.is_stale(&a.id) => 2 * MINUTE,
                    Some(_) => every.min(30 * MINUTE),
                    None => every,
                };
                asked.get(&a.id).is_none_or(|t| now - t >= pause)
            })
            .map(|a| a.id)
            .collect()
    }

    /// Jobs that are at work, or that go on by themselves as soon as their allowance is back. Tests count as one.
    pub fn unfinished(&self) -> usize {
        let goes_on = self.desk.settings.get().agents.go_on;
        let open = RunFilter { open: true, limit: Some(200), ..Default::default() };
        let waiting = |r: &&engine::runs::Run| r.status == RunStatus::WaitingForQuota && goes_on;
        let waiting = self.runs.list(&open).map_or(0, |all| all.iter().filter(waiting).count());
        self.runs.at_work() + waiting + usize::from(self.bench.at_work())
    }

    // The end ------------------------------------------------------------------------------------

    pub(crate) fn leave_note(&self, address: &str) {
        let note = json!({ "address": address, "token": self.token, "pid": std::process::id(), "version": VERSION });
        if let Err(e) = std::fs::write(self.desk.data.join(NOTE), note.to_string()) {
            tracing::warn!("the command line will not find this app: {e}");
        }
    }

    /// Stops what the app started. Runs that were at work can go on after the next start.
    pub fn close(&self) {
        self.stop.cancel();
        self.bench.stop();
        self.desk.toolbox.processes.stop_all();
        self.desk.toolbox.browsers.stop_all();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            // They get a moment to finish. Whatever is left ends with this program.
            let servers = self.desk.servers.clone();
            runtime.spawn(async move { servers.stop_all().await });
        }
        let _ = std::fs::remove_file(self.desk.data.join(NOTE));
        tracing::info!("closed, {} runs were at work", self.runs.at_work());
    }
}

/// Address and token of the app that has this data open.
pub fn where_open(data: &Path) -> Option<(String, String)> {
    let note: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(data.join(NOTE)).ok()?).ok()?;
    Some((note["address"].as_str()?.to_string(), note["token"].as_str()?.to_string()))
}

/// Asks the app that has this data open to show its window. None: it does not answer. False: it has no window of its own,
/// because it was started from the command line.
pub async fn knock(data: &Path) -> Option<bool> {
    let (address, token) = where_open(data)?;
    let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().ok()?;
    let answer = http.post(format!("{address}/api/system/show")).bearer_auth(token).send().await.ok()?;
    let answer: serde_json::Value = answer.error_for_status().ok()?.json().await.ok()?;
    answer["shown"].as_bool()
}

/// Where the app keeps its things when nobody says otherwise.
pub fn usual_folder() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("XDG_DATA_HOME")).map(PathBuf::from);
    let base = base.or_else(|| std::env::home_dir().map(|h| h.join(".local").join("share")));
    base.unwrap_or_default().join(&brand().identifier).join("data")
}

/// Everything that has to be done now and then.
async fn keep_house(app: Arc<App>) {
    if let Ok(Some(times)) = app.desk.db.setting::<HashMap<String, i64>>("asked") {
        held(&app.asked).extend(times);
    }
    let (mut swept, mut copied) = (0, 0);
    loop {
        let quietly = |what: &str, result: store::Result<usize>| match result {
            Ok(0) => {}
            Ok(n) => tracing::info!("{what}: {n}"),
            Err(e) => tracing::warn!("{what}: {e}"),
        };
        // First the lists: work that goes on needs prices that are not too old.
        let due = app.due();
        if !due.is_empty() {
            join_all(due.iter().map(|id| app.refresh(id))).await;
        }
        quietly("runs that go on", app.runs.tick());
        quietly("tests that start by themselves", app.bench.tick());
        let servers = app.desk.servers.clone();
        tokio::spawn(async move { servers.tidy().await });
        let now = app.desk.clock.now();
        // Not right after the start, when the user waits for the window.
        if now - app.started_at > 2 * MINUTE && now - copied > HOUR {
            copied = now;
            app.back_up_if_due().await;
        }
        if now - swept > 6 * HOUR {
            swept = now;
            let (desk, runs, days) = (app.desk.clone(), app.runs.clone(), app.desk.settings.get().data.clone());
            let work = tokio::task::spawn_blocking(move || {
                quietly("old ledger rows", desk.quotas.prune());
                quietly("old runs", desk.forget_old_runs(days.keep_run_days));
                match desk.forget_old_conversations(days.keep_chat_days) {
                    Ok(0) => {}
                    Ok(n) => {
                        tracing::info!("old conversations: {n}");
                        desk.hub.changed("conversations");
                    }
                    Err(e) => tracing::warn!("old conversations: {e}"),
                }
                quietly("copies of projects", runs.sweep_copies());
                quietly("files that were never sent", desk.forget_unsent_files());
                quietly("files of runs that are gone", desk.shelf.sweep());
                log::sweep(&desk.data.join("logs"), days.keep_log_days);
            });
            let _ = work.await;
        }
        tokio::select! {
            _ = app.stop.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
        }
    }
}
