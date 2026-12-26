//! Starts everything in the right order, keeps the house clean while it runs, and stops it again.

use crate::answers::Answers;
use crate::devices::Devices;
use crate::door::{Pages, PublicDoor};
use crate::helping::{self, Helping};
use crate::keys::Keys;
use crate::tailnet::{self, Tailnet};
use crate::update::{Source, Updates};
use crate::{door, log, v1};
use domain::brand::{VERSION, brand};
use domain::chat::{ChatRequest, Message};
use domain::clock::{HOUR, MINUTE, SharedClock, SystemClock};
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use domain::ids::new_secret;
use domain::task::RunStatus;
use engine::away::Away;
use engine::backup::{self, Back, Backup, Why};
use engine::bench::Bench;
use engine::desk::{Desk, Outfit};
use engine::gateway::{Answer, Order};
use engine::live::Live;
use engine::local_models::StandIn;
use engine::planned::Planner;
use engine::registry::{Account, AccountInput, PRACTICE, RefreshReport, THIS_PC, Which};
use engine::runs::{RunFilter, Runs};
use engine::settings::Settings;
use futures_util::future::{BoxFuture, join_all};
use local::server::Program;
use mock::Mock;
use providers::own::{Service, same_place};
use providers::profile::is_own_pc;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use store::{Db, SecretStore};
use tokio_util::sync::CancellationToken;

/// What only the program around the engine can do.
pub trait Shell: Send + Sync {
    /// Lets the user choose a folder. None: this program has no window for that.
    fn pick_folder(&self) -> Option<BoxFuture<'static, Option<PathBuf>>> {
        None
    }
    /// Lets the user choose files that end like this.
    fn pick_files(&self, _endings: &'static [&'static str]) -> Option<BoxFuture<'static, Vec<PathBuf>>> {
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
    /// Why this program cannot put a new version in its own place. None: it can.
    fn cannot_update(&self) -> Option<&'static str> {
        Some(
            "The app was started in a terminal, so it cannot replace itself. End it there and run the line from the website.",
        )
    }
    /// Ends the program in a moment. Then this installer does its work and opens the new version.
    fn install(&self, _setup: PathBuf) -> Result<(), String> {
        Err("This program cannot install a new version.".into())
    }
    /// The settings changed, and some of them are about the frame around the window.
    fn dress(&self, _settings: &Settings) {}
    /// Whether the computer has to stay awake from now on, although nobody touches it.
    fn stay_awake(&self, _yes: bool) {}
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
    /// Only tests put something in it.
    pub stand_in: StandIn,
    /// Where new versions of the app are.
    pub updates: Source,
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
    /// What starts by itself.
    pub planned: Arc<Planner>,
    pub bench: Arc<Bench>,
    pub live: Live,
    /// The user's bots at Telegram and Discord.
    pub away: Arc<Away>,
    /// The user's other devices, and the way from there to here.
    pub devices: Devices,
    pub tailnet: Tailnet,
    pub(crate) tailscale: Option<Program>,
    /// This computer, when it runs models for another one of the user.
    pub helping: Helping,
    /// What the window is made of, as soon as it has a door.
    pub(crate) pages: OnceLock<Arc<dyn Pages>>,
    pub updates: Updates,
    pub keys: Keys,
    /// What other programs can go on from.
    pub answers: Answers,
    pub shell: Arc<dyn Shell>,
    /// Whoever knows it may do everything the window can do. New at every start.
    pub token: String,
    pub started_at: i64,
    pub stop: CancellationToken,
    pub(crate) public: tokio::sync::Mutex<PublicDoor>,
    /// Which route answered a conversation of another program, so that it stays there.
    pub(crate) habits: Mutex<HashMap<String, String>>,
    /// Conversations with a name in which a program is waiting for an answer.
    pub(crate) talking: Mutex<HashSet<String>>,
    /// Answers for requests that may come twice.
    pub(crate) answered: Mutex<v1::Answered>,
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
        let (pace, stand_in) = (Duration::from_millis(18), StandIn::default());
        let app = Self::start(Start { data, secrets, shell, pace, stand_in, updates: Source::usual() }).await?;
        log.knows(app.desk.redactor.clone());
        Ok(app)
    }

    pub async fn start(start: Start) -> Result<Arc<Self>, StartError> {
        let Start { data, secrets, shell, pace, mut stand_in, updates } = start;
        let failed = |e: std::io::Error| StartError::Failed(tools::path::explain(&e, &data, &data.to_string_lossy()));
        std::fs::create_dir_all(&data).map_err(failed)?;
        let lock = File::options().create(true).truncate(false).write(true).open(data.join("lock")).map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StartError::AlreadyOpen(where_open(&data).map(|o| o.0))),
            Err(TryLockError::Error(e)) => return Err(failed(e)),
        }
        tools::process::get_ready();
        let clock: SharedClock = Arc::new(SystemClock);
        let back = backup::finish(&data, clock.now());
        let db = Arc::new(Db::open(&data.join("app.db"))?);
        let user_agent = format!("{}/{VERSION}", brand().slug);
        let updates = Updates::new(updates, &data, db.clone(), &user_agent).map_err(StartError::Failed)?;
        let (bots, tailscale) = (stand_in.bots.take().unwrap_or_default(), stand_in.tailscale.take());
        let helping = Helping::new().map_err(|e| StartError::Failed(e.to_string()))?;
        let desk = Arc::new(Desk::new(Outfit {
            db: db.clone(),
            clock: clock.clone(),
            secrets: secrets.clone(),
            data: data.clone(),
            user_agent: user_agent.clone(),
            timeouts: Default::default(),
            stand_in,
        })?);
        // Nothing is at work yet. Whatever says that it is belongs to an earlier start that did not end well.
        desk.quotas.recover()?;
        desk.gateway.recover()?;
        desk.toolbox.recover()?;
        desk.approvals.recover()?;
        let answers = Answers::new(db.clone(), clock.clone(), desk.redactor.clone());
        answers.recover()?;
        let runs = Arc::new(Runs::new(desk.clone()));
        let interrupted = runs.recover()?;
        let bench = Arc::new(Bench::new(desk.clone()));
        bench.recover()?;
        let app = Arc::new(Self {
            away: Away::new(runs.clone(), secrets, &user_agent, bots),
            devices: Devices::new(db.clone(), clock.clone()),
            tailnet: Tailnet::default(),
            tailscale,
            helping,
            pages: OnceLock::new(),
            keys: Keys::new(db, clock.clone()),
            answers,
            token: new_secret(""),
            started_at: clock.now(),
            stop: CancellationToken::new(),
            public: Default::default(),
            habits: Mutex::default(),
            talking: Mutex::default(),
            answered: Mutex::default(),
            practice: Default::default(),
            pace,
            asked: Mutex::default(),
            problems: Mutex::default(),
            no_backup: Mutex::default(),
            back,
            _lock: lock,
            live: Live::new(desk.clone()),
            desk,
            planned: Arc::new(Planner::new(runs.clone())),
            runs,
            bench,
            updates,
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
        if let Err(e) = app.desk.pcs.start().await {
            app.trouble(format!("Your other PCs cannot be used right now: {e}"));
        }
        app.follow_settings().await;
        app.away.start();
        tokio::spawn(keep_house(app.clone()));
        tokio::spawn(stay_awake(app.clone()));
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
        door::follow(self, &settings.api).await;
        tailnet::follow(self, &settings.away).await;
        helping::follow(self, &settings.pcs).await;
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

    /// Something real can answer now. Practice can be switched on again in the settings.
    async fn end_practice(self: &Arc<Self>) -> store::Result<()> {
        if self.desk.settings.get().data.practice {
            self.desk.settings.change(|s| s.data.practice = false)?;
            self.set_practice(false).await.ok();
            self.desk.hub.changed("settings");
        }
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
        let nothing = self.count("SELECT count(*) FROM conversations") == Some(0)
            && self.count(
                "SELECT count(*) FROM provider_accounts WHERE id NOT IN ('practice', 'this-pc') AND id NOT GLOB 'pc_*'",
            ) == Some(0);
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
        if is_own_pc(account_id) {
            match account_id {
                THIS_PC => self.desk.local.look().await,
                _ => self.desk.pcs.nudge(),
            }
            let all = self.desk.registry.routes(Which::NotPaid).map_err(own)?;
            let models = all.iter().filter(|v| v.route.account_id == account_id).count();
            return Ok(RefreshReport { models, free: models, ..Default::default() });
        }
        held(&self.asked).insert(account_id.into(), self.desk.clock.now());
        let result = self.desk.registry.refresh(account_id).await;
        match &result {
            Ok(report) => {
                let times = json!(&*held(&self.asked));
                self.desk.db.set_setting("asked", &times).map_err(own)?;
                tracing::info!("models of {account_id}: {} listed, {} free", report.models, report.free);
                if account_id != PRACTICE {
                    self.end_practice().await.map_err(own)?;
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

    /// Adds a service of the user's own by its address, or changes one. Nothing is kept of a new one that does not answer.
    pub async fn add_service(
        self: &Arc<Self>,
        id: Option<&str>,
        service: &Service,
        key: Option<&str>,
    ) -> Result<(Account, Option<RefreshReport>), ProviderError> {
        let registry = &self.desk.registry;
        let typed = key.map(str::trim).filter(|k| !k.is_empty());
        let input = AccountInput {
            label: Some(service.name.trim().to_string()),
            key: typed.map(str::to_string),
            ..Default::default()
        };
        let Some(id) = id else {
            let way = registry.find_service(service, typed).await?;
            let id = registry.save_service(None, service, &way).map_err(own)?;
            let added = self.connect(&id, &input).await;
            if added.is_err() {
                registry.forget_profile(&id).map_err(own)?;
            }
            return added;
        };
        let before = registry.profile(id).map_err(own)?;
        let account = registry.accounts().map_err(own)?.into_iter().find(|a| a.provider_id == id);
        let kept = match &account {
            Some(a) if typed.is_none() => registry.key(&a.id).map_err(own)?,
            _ => None,
        };
        if kept.is_some() && !same_place(&before.base_url, &service.address) {
            let why = "Paste the key once more, because it was given for another address.";
            return Err(ProviderError::not_sent(ErrorKind::InvalidRequest, why));
        }
        let way = registry.find_service(service, typed.or(kept.as_deref())).await?;
        registry.save_service(Some(id), service, &way).map_err(own)?;
        let Some(account) = account else { return self.connect(id, &input).await };
        registry.change_account(&account.id, &input).map_err(own)?;
        let report = self.refresh(&account.id).await?;
        Ok((registry.account(&account.id).map_err(own)?, Some(report)))
    }

    /// Takes a service of the user's own away, with its key.
    pub fn remove_service(&self, id: &str) -> store::Result<()> {
        let registry = &self.desk.registry;
        for account in registry.accounts()?.iter().filter(|a| a.provider_id == id) {
            registry.remove_account(&account.id)?;
        }
        registry.forget_profile(id)?;
        self.desk.hub.changed("providers");
        self.desk.hub.changed("models");
        Ok(())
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
            // What is on the user's computers, the app hears when it changes.
            .filter(|a| !is_own_pc(&a.id))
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

    /// What else may be at work besides runs.
    fn others(&self) -> [bool; 5] {
        let desk = &self.desk;
        let (local, media, films) = (desk.local.at_work(), desk.media.is_at_work(), desk.films.is_at_work());
        [self.bench.at_work(), local, media, films, self.helping.at_work()]
    }

    /// Jobs that are at work, or that go on by themselves as soon as their allowance is back. Tests count as one, and so does
    /// what is being brought here or tried out for the models on this computer, and what one of them writes for another PC.
    pub fn unfinished(&self) -> usize {
        let goes_on = self.desk.settings.get().agents.go_on;
        let open = RunFilter { open: true, limit: Some(200), ..Default::default() };
        let waiting = |r: &&engine::runs::Run| r.status == RunStatus::WaitingForQuota && goes_on;
        let waiting = self.runs.list(&open).map_or(0, |all| all.iter().filter(waiting).count());
        self.runs.at_work() + waiting + self.others().into_iter().filter(|at_work| *at_work).count()
    }

    /// Somebody may ask from elsewhere at any time. That ends with the app, even if nothing is at work now.
    pub fn is_reached(&self) -> bool {
        self.away.is_on() || self.tailnet.is_on() || (self.helping.port().is_some() && self.desk.pcs.main().is_some())
    }

    /// Whether something ends with the app that the user counts on.
    pub fn is_needed(&self) -> bool {
        self.unfinished() > 0 || self.is_reached() || self.planned.on() > 0
    }

    /// Whether the computer must not fall asleep now. It would do that in the middle of an answer or a test, because Windows
    /// does not notice what the processor does.
    pub fn has_to_stay_awake(&self) -> bool {
        let settings = self.desk.settings.get();
        let busy = || {
            // A question of another program is not older than this. The table can be long.
            let recent = self.desk.clock.now() - HOUR;
            let asked =
                format!("SELECT count(*) FROM model_requests WHERE status = 'running' AND created_at > {recent}");
            self.runs.at_work() > 0 || self.others().contains(&true) || self.count(&asked) != Some(0)
        };
        let main = || self.desk.pcs.main().is_some_and(|(_, there)| there);
        (settings.pcs.awake && self.helping.port().is_some() && main())
            || (settings.away.awake && (self.away.is_on() || self.tailnet.is_on()))
            || (settings.desktop.awake && busy())
    }

    fn count(&self, sql: &str) -> Option<i64> {
        self.desk.db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).ok()
    }

    /// What a new version has to wait for, in one word each.
    pub fn at_work(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.runs.at_work() > 0 {
            out.push("runs");
        }
        if self.bench.at_work() {
            out.push("tests");
        }
        if self.desk.local.has_to_finish() {
            out.push("local");
        }
        if self.desk.media.is_at_work() || self.desk.films.is_at_work() {
            out.push("media");
        }
        if self.helping.at_work() {
            out.push("helping");
        }
        // Questions of other programs, for example.
        if out.is_empty() && self.count("SELECT count(*) FROM model_requests WHERE status = 'running'") != Some(0) {
            out.push("requests");
        }
        out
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
        self.away.close();
        self.bench.stop();
        self.live.close();
        self.desk.toolbox.processes.stop_all();
        self.desk.toolbox.browsers.stop_all();
        self.desk.media.close();
        self.desk.films.close();
        self.desk.local.close();
        self.desk.pcs.close();
        self.desk.admin.close();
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
    let home = std::env::home_dir().unwrap_or_default();
    let base = if cfg!(target_os = "macos") {
        // Not in "Application Support": agents work in copies of projects in here, and many build tools cannot cope with a
        // space in the way to a file.
        home.join("Library")
    } else {
        let told = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("XDG_DATA_HOME"));
        told.map_or_else(|| home.join(".local").join("share"), PathBuf::from)
    };
    base.join(&brand().identifier).join("data")
}

/// Tells the program around the app when the computer may fall asleep and when not. The shortest time after which it does
/// that is a minute.
async fn stay_awake(app: Arc<App>) {
    let mut now = false;
    loop {
        let needed = app.has_to_stay_awake();
        if needed != now {
            tracing::debug!("the computer has to stay awake: {needed}");
            app.shell.stay_awake(needed);
            now = needed;
        }
        tokio::select! {
            () = app.stop.cancelled() => break,
            () = tokio::time::sleep(Duration::from_secs(10)) => {}
        }
    }
    app.shell.stay_awake(false);
}

/// Everything that has to be done now and then.
async fn keep_house(app: Arc<App>) {
    if let Ok(Some(times)) = app.desk.db.setting::<HashMap<String, i64>>("asked") {
        held(&app.asked).extend(times);
    }
    let known = app.desk.registry.account(THIS_PC).is_ok();
    app.desk.local.look().await;
    // Only the first model on a computer of the user ends the practice. Whoever switches it on again after that wants to
    // have it.
    let mut first_here = !(known && app.desk.local.is_ready() || app.desk.pcs.had_models());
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
        app.desk.local.tidy();
        app.desk.admin.tidy();
        if first_here && (app.desk.local.is_ready() || app.desk.pcs.is_ready()) {
            first_here = false;
            quietly("practice", app.end_practice().await.map(|()| 0));
        }
        Updates::look_if_due(&app);
        quietly("runs that go on", app.runs.tick());
        // Beside the rest, because a look into a large folder can take its time.
        let planned = app.planned.clone();
        tokio::task::spawn_blocking(move || quietly("planned jobs that started", planned.tick()));
        quietly("answers in the background that ended", v1::settle_all(&app));
        quietly("tests that start by themselves", app.bench.tick());
        let servers = app.desk.servers.clone();
        tokio::spawn(async move { servers.tidy().await });
        // Learning takes from the same allowances as answers, so it waits until nobody needs one.
        if app.runs.at_work() == 0 {
            let (desk, runs) = (app.desk.clone(), app.runs.clone());
            tokio::spawn(async move {
                if let Err(e) = desk.learn().await {
                    tracing::warn!("nothing could be learned: {e}");
                }
                if let Err(e) = desk.understand(|| runs.at_work() > 0).await {
                    tracing::warn!("the notes got no numbers: {e}");
                }
            });
        }
        let now = app.desk.clock.now();
        // Not right after the start, when the user waits for the window.
        if now - app.started_at > 2 * MINUTE && now - copied > HOUR {
            copied = now;
            app.back_up_if_due().await;
        }
        if now - swept > 6 * HOUR {
            swept = now;
            let (app, desk, runs) = (app.clone(), app.desk.clone(), app.runs.clone());
            let days = desk.settings.get().data.clone();
            let work = tokio::task::spawn_blocking(move || {
                quietly("old ledger rows", desk.quotas.prune());
                quietly("old searches", desk.toolbox.searches.prune());
                quietly("old runs", desk.forget_old_runs(days.keep_run_days));
                quietly("old answers for other programs", app.answers.prune(days.keep_run_days));
                match desk.forget_old_conversations(days.keep_chat_days) {
                    Ok(0) => {}
                    Ok(n) => {
                        tracing::info!("old conversations: {n}");
                        desk.hub.changed("conversations");
                    }
                    Err(e) => tracing::warn!("old conversations: {e}"),
                }
                quietly("copies of projects", runs.sweep_copies());
                quietly("files that nobody wants in the search index", desk.library.forget_unwanted());
                quietly("files that were never sent", desk.forget_unsent_files());
                quietly("files of runs that are gone", desk.shelf.sweep());
                log::sweep(&desk.data.join("logs"), days.keep_log_days);
            });
            let _ = work.await;
        }
        tokio::select! {
            _ = app.stop.cancelled() => return,
            _ = app.desk.pcs.came.notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
        }
    }
}
