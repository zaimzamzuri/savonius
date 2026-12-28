//! Providers, the user's accounts there, and every route they open. The one place that decides whether a route may be used.

use crate::quota::Quotas;
use crate::settings::{Settings, Shared};
use domain::caps::{Capabilities, Modality};
use domain::clock::{DAY, HOUR, MINUTE, SharedClock, format_time};
use domain::cost::{
    AccountFacts, BlockCode, Chooser, CostCase, CostClass, PriceCard, PriceSource, PriceVerdict, UseCase, judge,
};
use domain::error::{ErrorKind, ProviderError};
use domain::ids::{new_id, random_fraction};
use domain::names::model_name;
use domain::quota::{Constraint, LimitSource, Metric, Reset, Scope, Window};
use domain::redact::Redactor;
use domain::route::{ModelRoute, RouteStatus};
use domain::tokens::Calibration;
use providers::catalogue::{Entry, LiveNumbers};
use providers::own::{self, Service, Way};
use providers::profile::{
    Auth, FreeProof, ListedModel, OTHER_PC, Profile, built_in, is_own_pc, other_pc, practice, this_pc,
};
use providers::{AccountState, Client, Endpoint};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use store::{Db, Error, Result, Row, SecretStore, optional, params};

pub const PRACTICE: &str = "practice";
pub use providers::profile::THIS_PC;

#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub id: String,
    pub provider_id: String,
    pub label: String,
    pub has_key: bool,
    pub facts: AccountFacts,
    /// "UNVERIFIED", "WORKING" or "FAILED".
    pub status: String,
    pub note: Option<String>,
    pub verified_at: Option<i64>,
}

/// What the user types in to connect a provider. Fields left out keep what was there.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AccountInput {
    pub label: Option<String>,
    pub key: Option<String>,
    pub tier: Option<String>,
    pub funded: Option<bool>,
    pub settings_off: Option<Vec<String>>,
}

/// What changes from request to request.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RouteState {
    pub cooldown_until: Option<i64>,
    pub cooldown_reason: Option<String>,
    pub failures: u32,
    pub last_error: Option<Value>,
    pub last_used_at: Option<i64>,
    #[serde(skip)]
    pub calibration: Calibration,
}

/// Facts about a route that are not in the provider's list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct More {
    extra: Value,
    refuses: Vec<String>,
    uses: Vec<UseCase>,
    /// Set by the user. Comes before everything the provider or its profile says.
    user_caps: Option<Capabilities>,
    /// Learned from a refusal: the endpoint does not take tools although it should.
    no_tools_until: Option<i64>,
    note: Option<String>,
    skip: Option<String>,
    /// The day the provider takes the model away.
    retires_at: Option<i64>,
    /// Another model gave the answer, and the route is paused because of that.
    answered_by: Option<String>,
    /// Names of other models that the user has looked at and accepted.
    also_called: Vec<String>,
}

impl More {
    /// Takes over what the profile says today.
    fn follow(&mut self, profile: &Profile, upstream: &str) {
        let listed = profile.listed(upstream);
        self.refuses = listed.map(|m| m.refuses.clone()).unwrap_or_default();
        self.uses.clone_from(&profile.uses);
        self.note = listed.and_then(|m| m.note.clone());
        self.skip = listed.and_then(|m| m.skip.clone());
    }
}

/// What the provider's list and its profile together say about using one model.
struct Terms {
    price: PriceCard,
    class: CostClass,
    constraints: Vec<Constraint>,
    weight: f64,
    ends: Option<i64>,
}

impl Terms {
    /// `list`: the price in the provider's own list, if it shows one.
    fn of(
        profile: &Profile,
        tier: &str,
        upstream: &str,
        list: PriceCard,
        retires: Option<i64>,
        live: &LiveNumbers,
    ) -> Self {
        let listed = profile.listed(upstream);
        // Who else says that it is free: a page that names this model, or the user about everything there.
        let said = match profile.pricing.proof {
            FreeProof::Listed if listed.is_some_and(|m| m.free) => Some(PriceSource::Documentation),
            FreeProof::User => Some(PriceSource::User),
            _ => None,
        };
        let price = match (list.verdict(), said) {
            // A price in the list beats what anybody said on some day.
            (PriceVerdict::Costs(_), _) | (_, None) => list,
            (_, Some(source)) => PriceCard {
                source_url: Some(profile.pricing.url.clone()),
                ..PriceCard::zero(source, profile.price_checked_at().unwrap_or(0))
            },
        };
        let plan = profile.tier(tier).class;
        let class = match price.verdict() {
            _ if plan == Some(CostClass::Paid) => CostClass::Paid,
            PriceVerdict::Free => listed.and_then(|m| m.class).or(plan).unwrap_or(profile.class),
            PriceVerdict::Costs(_) => CostClass::Paid,
            PriceVerdict::Unknown => CostClass::Unknown,
        };
        Self {
            price,
            class,
            constraints: constraints(profile, tier, upstream, &live.limits),
            weight: live.weights.get(upstream).copied().or(listed.and_then(|m| m.weight)).unwrap_or(1.0),
            ends: [profile.promotion_ends_at(), retires].into_iter().flatten().min(),
        }
    }
}

/// What is known about money on the account. A plan that needs money has it. Otherwise the user's word counts, and where
/// it matters and nobody said anything, it stays unknown.
fn money(profile: &Profile, tier: &str, said: Option<bool>) -> Option<bool> {
    let tier = profile.tier(tier);
    match tier.funded {
        Some(true) => Some(true),
        Some(false) if !profile.asks_money(tier) => said.or(Some(false)),
        _ => said,
    }
}

/// What decides about a route besides the route itself.
#[derive(Debug, Clone, Default)]
struct Surroundings {
    account: AccountFacts,
    account_status: String,
    account_note: Option<String>,
    provider_on: bool,
    missing: bool,
    skip: Option<String>,
    /// Why no model on this computer can be asked right now.
    busy: Option<String>,
    /// Why this computer cannot be asked at all, and nobody knows until when.
    off: Option<String>,
}

/// What the models on one of the user's own computers are doing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Home {
    /// Those that are in memory.
    pub awake: HashSet<String>,
    /// Why nobody may ask any of them for now.
    pub busy: Option<String>,
    /// Why the computer cannot be reached.
    pub off: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteView {
    #[serde(flatten)]
    pub route: ModelRoute,
    pub state: RouteState,
    pub note: Option<String>,
    pub first_seen_at: i64,
    /// A model on one of the user's computers that has to be loaded into memory before it can answer.
    pub asleep: bool,
    /// Since when it is in memory without a break, where the app knows that. Before that it has read nothing.
    #[serde(skip)]
    pub awake_since: Option<i64>,
    /// Names of other models that the user accepted as answers of this one.
    #[serde(skip)]
    pub also_called: Vec<String>,
    #[serde(skip)]
    around: Surroundings,
}

impl RouteView {
    /// Free and in working order when it was read.
    pub fn verdict_ok(&self) -> bool {
        self.route.status_reasons.is_empty()
    }
    /// Is there money on the account, as far as anybody knows?
    pub fn could_be_charged(&self) -> bool {
        self.around.account.funded != Some(false)
    }
}

/// Whether a route may be used now, and if not, why and for how long.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub status: RouteStatus,
    pub reasons: Vec<String>,
    /// It will work again by itself.
    pub later: bool,
    pub at: Option<i64>,
}

/// Which routes to read. A provider may list a thousand models that cost money, and the router never needs those.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which<'a> {
    All,
    NotPaid,
    One(&'a str),
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RefreshReport {
    pub models: usize,
    pub free: usize,
    pub new_free: Vec<String>,
    /// Free the last time and not any more.
    pub no_longer_free: Vec<String>,
    pub gone: Vec<String>,
}

pub struct Registry {
    db: Arc<Db>,
    clock: SharedClock,
    secrets: Arc<dyn SecretStore>,
    pub redactor: Arc<Redactor>,
    settings: Shared,
    client: Client,
    quotas: Arc<Quotas>,
    folder: Option<PathBuf>,
    profiles: RwLock<BTreeMap<String, Arc<Profile>>>,
    problems: RwLock<Vec<String>>,
    /// Profiles that come from a file of the user and not with the app.
    own: RwLock<HashSet<String>>,
    /// Accounts whose list has to be read again before their prices count as proven. It is also in the database, for
    /// the case that the app is closed before that.
    stale: Mutex<HashSet<String>>,
    /// By computer.
    homes: RwLock<HashMap<String, Home>>,
    /// Since when a model has been in memory without a break, by computer and model.
    since: RwLock<HashMap<(String, String), i64>>,
}

const READ_AGAIN: &str = "read_again";

/// Said of an account that is known here while its key is not.
pub const KEY_IS_GONE: &str = "The key of this account is not on this computer. Paste it once more.";
/// Why follows it. At the next start the key may be there again.
pub const KEY_IS_LOCKED: &str = "The app could not read the key of this account";

impl Registry {
    pub fn new(
        db: Arc<Db>,
        clock: SharedClock,
        secrets: Arc<dyn SecretStore>,
        redactor: Arc<Redactor>,
        settings: Shared,
        client: Client,
        quotas: Arc<Quotas>,
        folder: Option<PathBuf>,
    ) -> Result<Self> {
        let stale = Mutex::new(db.setting(READ_AGAIN)?.unwrap_or_default());
        let registry = Self {
            db,
            clock,
            secrets,
            redactor,
            settings,
            client,
            quotas,
            folder,
            profiles: RwLock::default(),
            problems: RwLock::default(),
            own: RwLock::default(),
            stale,
            homes: RwLock::default(),
            since: RwLock::default(),
        };
        registry.load_profiles()?;
        for account in registry.accounts()? {
            let was_locked = account.note.as_deref().is_some_and(|n| n.starts_with(KEY_IS_LOCKED));
            match registry.key(&account.id) {
                Ok(Some(key)) => {
                    registry.redactor.learn(&key);
                    if was_locked {
                        registry.set_account_status(&account.id, "UNVERIFIED", None)?;
                    }
                }
                // The data came from another computer, or somebody deleted the key where the system keeps it.
                Ok(None) if account.has_key && (account.status != "FAILED" || was_locked) => {
                    registry.set_account_status(&account.id, "FAILED", Some(KEY_IS_GONE))?;
                }
                // The user of a Mac may have said no. That must not keep the app from starting.
                Err(e) if account.has_key => {
                    registry.set_account_status(&account.id, "FAILED", Some(&format!("{KEY_IS_LOCKED} ({e})")))?;
                }
                _ => {}
            }
        }
        Ok(registry)
    }

    // Profiles ---------------------------------------------------------------------------------

    /// The built-in profiles, then the user's own files, which win when they are at least as new.
    pub fn load_profiles(&self) -> Result<()> {
        let mut found: BTreeMap<String, Profile> = built_in().into_iter().map(|p| (p.id.clone(), p)).collect();
        let (mut problems, mut own) = (Vec::new(), HashSet::new());
        let folder = self.folder.as_ref().map(|f| f.join("providers"));
        let files = folder.and_then(|f| std::fs::read_dir(f).ok()).into_iter().flatten().flatten().map(|e| e.path());
        for path in files.filter(|p| p.extension().is_some_and(|e| e == "toml")) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| Profile::parse(&text)) {
                Err(why) => problems.push(format!("{name}: {why}")),
                Ok(p) if kept_for_the_app(&p).is_some() => {
                    problems.push(format!("{name}: {}", kept_for_the_app(&p).unwrap_or_default()))
                }
                Ok(p) if found.get(&p.id).is_some_and(|old| old.version > p.version) => {
                    problems.push(format!("{name}: older than the one in the app, not used"))
                }
                Ok(p) => {
                    own.insert(p.id.clone());
                    found.insert(p.id.clone(), p);
                }
            }
        }
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = own;
        let now = self.clock.now();
        // What the routes in the database were worked out with. None: this version of the app cannot read it.
        let before: HashMap<String, Option<Profile>> = self.db.write(|tx| {
            let mut s = tx.prepare("SELECT id, profile_json FROM providers")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?).ok())))?;
            let before = rows.collect::<std::result::Result<_, _>>()?;
            for p in found.values() {
                save_provider(tx, p, now)?;
            }
            Ok(before)
        })?;
        {
            let mut profiles = self.profiles.write().unwrap_or_else(|e| e.into_inner());
            // These come and go with what runs here and on the user's other computers.
            let mut now: BTreeMap<_, _> = found.into_iter().map(|(id, p)| (id, Arc::new(p))).collect();
            now.extend(std::mem::take(&mut *profiles).into_iter().filter(|(id, _)| id == PRACTICE || is_own_pc(id)));
            *profiles = now;
        }
        *self.problems.write().unwrap_or_else(|e| e.into_inner()) = problems;
        for account in self.accounts()?.iter().filter(|a| a.id != PRACTICE && !is_own_pc(&a.id)) {
            let (Ok(now), Some(old)) = (self.profile(&account.provider_id), before.get(&account.provider_id)) else {
                continue;
            };
            let same_list = old.as_ref().is_some_and(|old| now.reads_like(old));
            if !same_list {
                self.set_stale(&account.id, true)?;
            }
            if old.as_ref() != Some(&*now) {
                self.rebuild(&account.id, same_list)?;
            }
        }
        Ok(())
    }

    /// The list of this account was read by other rules than today's, so it has to be read again.
    pub fn is_stale(&self, account_id: &str) -> bool {
        self.stale.lock().unwrap_or_else(|e| e.into_inner()).contains(account_id)
    }

    fn set_stale(&self, account_id: &str, stale: bool) -> Result<()> {
        let mut all = self.stale.lock().unwrap_or_else(|e| e.into_inner());
        let changed = if stale { all.insert(account_id.into()) } else { all.remove(account_id) };
        if changed { self.db.set_setting(READ_AGAIN, &*all) } else { Ok(()) }
    }

    pub fn profile_problems(&self) -> Vec<String> {
        self.problems.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The profile did not come with the app: somebody wrote it, and with it the address that gets the key.
    pub fn is_own(&self, id: &str) -> bool {
        self.own.read().unwrap_or_else(|e| e.into_inner()).contains(id)
    }

    /// The provider is known, and the user has not switched it off.
    pub fn is_on(&self, id: &str) -> bool {
        let on = |c: &store::Connection| {
            Ok(c.query_row("SELECT enabled FROM providers WHERE id = ?1", [id], |r| r.get::<_, bool>(0))?)
        };
        self.profile(id).is_ok() && self.db.read(on).unwrap_or(false)
    }

    pub fn profiles(&self) -> Vec<Arc<Profile>> {
        self.profiles.read().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }

    pub fn profile(&self, id: &str) -> Result<Arc<Profile>> {
        self.profiles
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .ok_or_else(|| Error::other(format!("There is no provider \"{id}\".")))
    }

    /// Saves a profile the user wrote or changed, as a file in the data folder.
    pub fn save_profile(&self, text: &str) -> Result<String> {
        let profile = Profile::parse(text).map_err(Error::Other)?;
        if let Some(why) = kept_for_the_app(&profile) {
            return Err(Error::other(format!("This provider is not possible: {why}.")));
        }
        let folder = self
            .folder
            .as_ref()
            .ok_or_else(|| Error::other("There is no data folder to save it in."))?
            .join("providers");
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join(format!("{}.toml", profile.id)), text)?;
        self.load_profiles()?;
        Ok(profile.id)
    }

    /// Takes the user's own file about a provider away. What came with the app counts again, if there is something.
    pub fn forget_profile(&self, id: &str) -> Result<()> {
        if let Some(folder) = &self.folder
            && let Err(e) = std::fs::remove_file(folder.join("providers").join(format!("{id}.toml")))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(Error::Io(e));
        }
        self.load_profiles()
    }

    fn today(&self) -> String {
        format_time(self.clock.now()).chars().take(10).collect()
    }

    /// Finds out how a service of the user's own wants to be asked. Nothing is kept.
    pub async fn find_service(&self, service: &Service, key: Option<&str>) -> std::result::Result<Way, ProviderError> {
        key.iter().for_each(|k| self.redactor.learn(k));
        service.find(&self.client, key, &self.today()).await.map_err(|mut e| {
            e.message = self.redactor.clean(&e.message);
            e
        })
    }

    /// Keeps a service as a file in the data folder. Without an id it is a new one.
    pub fn save_service(&self, id: Option<&str>, service: &Service, way: &Way) -> Result<String> {
        let day = self.today();
        let profile = match id {
            Some(id) => service.put_into((*self.profile(id)?).clone(), way, &day),
            None => service.profile(&own::new_id(&service.name, |id| self.profile(id).is_ok()), way, &day),
        };
        self.save_profile(&profile.and_then(|p| own::text(&p)).map_err(Error::Other)?)
    }

    /// Makes the provider that runs inside the app available at the address it listens on this time.
    pub fn add_practice(&self, base_url: &str) -> Result<()> {
        let profile = practice(base_url).map_err(Error::Other)?;
        let now = self.clock.now();
        self.db.write(|tx| {
            save_provider(tx, &profile, now)?;
            tx.execute(
                "INSERT INTO provider_accounts(id, provider_id, label, facts_json, status, created_at, updated_at)
                 VALUES (?1, ?1, 'Practice', ?2, 'WORKING', ?3, ?3) ON CONFLICT(id) DO NOTHING",
                params![PRACTICE, json!({ "funded": false, "tier": "free" }).to_string(), now],
            )?;
            Ok(())
        })?;
        self.profiles.write().unwrap_or_else(|e| e.into_inner()).insert(PRACTICE.into(), Arc::new(profile));
        Ok(())
    }

    /// Its models are out of sight until it runs again.
    pub fn remove_practice(&self) {
        self.profiles.write().unwrap_or_else(|e| e.into_inner()).remove(PRACTICE);
    }

    /// The models in the user's folder, as they are now.
    pub fn set_this_pc(&self, models: Vec<ListedModel>) -> Result<()> {
        self.set_own_pc(this_pc(models).map_err(Error::Other)?)
    }

    /// The models on another computer of the user, as it told them the last time.
    pub fn set_other_pc(&self, id: &str, name: &str, models: Vec<ListedModel>) -> Result<()> {
        self.set_own_pc(other_pc(id, name, models).map_err(Error::Other)?)
    }

    /// Without any models a computer is no provider.
    fn set_own_pc(&self, profile: Profile) -> Result<()> {
        let id = profile.id.clone();
        if profile.model.is_empty() && self.account(&id).is_err() {
            return Ok(());
        }
        let now = self.clock.now();
        let facts = json!({ "funded": false, "tier": profile.tier[0].id }).to_string();
        self.db.write(|tx| {
            save_provider(tx, &profile, now)?;
            tx.execute(
                "INSERT INTO provider_accounts(id, provider_id, label, facts_json, status, created_at, updated_at)
                 VALUES (?1, ?1, ?2, ?3, 'WORKING', ?4, ?4)
                 ON CONFLICT(id) DO UPDATE SET label = excluded.label, facts_json = excluded.facts_json, status = 'WORKING', status_note = NULL",
                params![id, profile.name, facts, now],
            )?;
            Ok(())
        })?;
        let models: Vec<Entry> = profile.model.iter().map(Entry::named).collect();
        self.take_over(&profile, &id, None, &models, LiveNumbers::default())?;
        let mut profiles = self.profiles.write().unwrap_or_else(|e| e.into_inner());
        if models.is_empty() {
            profiles.remove(&id);
        } else {
            profiles.insert(id, Arc::new(profile));
        }
        Ok(())
    }

    /// A computer of the user that no longer helps. What its models did stays in the books.
    pub fn remove_other_pc(&self, id: &str) -> Result<()> {
        if !id.starts_with(OTHER_PC) {
            return Err(Error::other("This is not another PC of yours."));
        }
        self.db.write(|tx| {
            tx.execute("DELETE FROM provider_accounts WHERE id = ?1", [id])?;
            tx.execute("DELETE FROM providers WHERE id = ?1", [id])?;
            Ok(())
        })?;
        self.profiles.write().unwrap_or_else(|e| e.into_inner()).remove(id);
        self.homes.write().unwrap_or_else(|e| e.into_inner()).remove(id);
        Ok(())
    }

    /// What one of the user's computers is doing.
    pub fn home(&self, pc: &str) -> Home {
        self.homes.read().unwrap_or_else(|e| e.into_inner()).get(pc).cloned().unwrap_or_default()
    }

    pub fn set_home(&self, pc: &str, home: Home) {
        let mut since = self.since.write().unwrap_or_else(|e| e.into_inner());
        since.retain(|(on, model), _| on != pc || home.awake.contains(model));
        for model in &home.awake {
            since.entry((pc.into(), model.clone())).or_insert_with(|| self.clock.now());
        }
        drop(since);
        self.homes.write().unwrap_or_else(|e| e.into_inner()).insert(pc.into(), home);
    }

    // Accounts ---------------------------------------------------------------------------------

    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.db.read(|c| {
            let mut s = c.prepare("SELECT * FROM provider_accounts ORDER BY created_at, id")?;
            let rows = s.query_map([], |r| {
                Ok(Account {
                    id: r.get("id")?,
                    provider_id: r.get("provider_id")?,
                    label: r.get("label")?,
                    has_key: r.get::<_, Option<String>>("credential_ref")?.is_some(),
                    facts: r.json("facts_json")?,
                    status: r.get("status")?,
                    note: r.get("status_note")?,
                    verified_at: r.get("last_verified_at")?,
                })
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    pub fn account(&self, id: &str) -> Result<Account> {
        self.accounts()?.into_iter().find(|a| a.id == id).ok_or_else(|| Error::other("This account no longer exists."))
    }

    pub fn key(&self, account_id: &str) -> Result<Option<String>> {
        self.secrets.get(account_id)
    }

    fn facts_for(profile: &Profile, input: &AccountInput, old: Option<&AccountFacts>) -> Result<AccountFacts> {
        let mut facts =
            old.cloned().unwrap_or_else(|| AccountFacts { tier: profile.tier[0].id.clone(), ..Default::default() });
        if let Some(id) = &input.tier {
            if !profile.tier.iter().any(|t| &t.id == id) {
                return Err(Error::other(format!("{} has no plan \"{id}\".", profile.name)));
            }
            facts.tier.clone_from(id);
        }
        if let Some(off) = &input.settings_off {
            facts.settings_off.clone_from(off);
        }
        // Whoever says again what the account has, has looked at it.
        let new_key = input.key.as_ref().is_some_and(|k| !k.trim().is_empty());
        let looked_at = facts.alarm.is_some() && (input.funded.is_some() || input.tier.is_some() || new_key);
        if looked_at {
            facts.alarm = None;
        }
        // Changing the name of an account says nothing about its money, another plan does.
        let before = old.filter(|o| o.tier == facts.tier && !looked_at).and_then(|o| o.funded);
        facts.funded = money(profile, &facts.tier, input.funded.or(before));
        Ok(facts)
    }

    /// Two entries with one key would count the same allowance twice.
    fn is_new_key(&self, provider_id: &str, key: &str, but: Option<&str>) -> Result<()> {
        for a in self.accounts()?.iter().filter(|a| a.provider_id == provider_id && Some(a.id.as_str()) != but) {
            if self.secrets.get(&a.id)?.as_deref() == Some(key) {
                return Err(Error::other(format!("This key is already connected, as \"{}\".", a.label)));
            }
        }
        Ok(())
    }

    /// Adds an account. The key goes where the system keeps passwords, and nowhere else.
    pub fn connect(&self, provider_id: &str, input: &AccountInput) -> Result<Account> {
        let profile = self.profile(provider_id)?;
        if is_own_pc(provider_id) {
            return Err(Error::other("The models on your own PCs need no account. They are on the page My PCs."));
        }
        let key = input.key.as_deref().map(str::trim).filter(|k| !k.is_empty());
        if key.is_none() && profile.auth != Auth::None {
            return Err(Error::other("Paste the API key of your account there."));
        }
        let facts = Self::facts_for(&profile, input, None)?;
        let id = new_id("acc");
        if let Some(key) = key {
            self.redactor.learn(key);
            self.is_new_key(provider_id, key, None)?;
            self.secrets.set(&id, key)?;
        }
        let now = self.clock.now();
        let label = input.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| profile.name.clone());
        let saved = self.db.write(|tx| {
            tx.execute(
                "INSERT INTO provider_accounts(id, provider_id, label, credential_ref, facts_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![id, provider_id, label.trim(), key.map(|_| &id), serde_json::to_string(&facts)?, now],
            )?;
            Ok(())
        });
        if let Err(e) = saved {
            self.secrets.delete(&id)?;
            return Err(e);
        }
        self.db.audit(now, "account_added", &json!({ "account": id, "provider": provider_id }))?;
        self.account(&id)
    }

    pub fn change_account(&self, id: &str, input: &AccountInput) -> Result<Account> {
        let account = self.account(id)?;
        let profile = self.profile(&account.provider_id)?;
        let facts = Self::facts_for(&profile, input, Some(&account.facts))?;
        let key = input.key.as_deref().map(str::trim).filter(|k| !k.is_empty());
        if let Some(key) = key {
            self.redactor.learn(key);
            self.is_new_key(&account.provider_id, key, Some(id))?;
            self.secrets.set(id, key)?;
        }
        let label = input.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or(account.label);
        self.db.write(|tx| {
            tx.execute(
                "UPDATE provider_accounts SET label = ?2, facts_json = ?3, credential_ref = CASE WHEN ?4 THEN id ELSE credential_ref END,
                   status = CASE WHEN ?4 THEN 'UNVERIFIED' ELSE status END, status_note = CASE WHEN ?4 THEN NULL ELSE status_note END, updated_at = ?5 WHERE id = ?1",
                params![id, label.trim(), serde_json::to_string(&facts)?, key.is_some(), self.clock.now()],
            )?;
            Ok(())
        })?;
        self.rebuild(id, !self.is_stale(id))?;
        self.account(id)
    }

    /// A reply showed that there is money on the account, whatever was said before.
    pub fn found_money(&self, account_id: &str, why: &str) -> Result<()> {
        let now = self.clock.now();
        self.db.write(|tx| {
            let mut facts: AccountFacts =
                tx.query_row("SELECT facts_json FROM provider_accounts WHERE id = ?1", [account_id], |r| {
                    r.json("facts_json")
                })?;
            facts.funded = Some(true);
            facts.alarm = Some(format!("{why} Say which plan the account has now, under Change."));
            save_facts(tx, account_id, &facts, now)
        })?;
        self.db.audit(now, "account_has_money", &json!({ "account": account_id, "why": why }))
    }

    pub fn remove_account(&self, id: &str) -> Result<()> {
        self.secrets.delete(id)?;
        self.db.write(|tx| {
            tx.execute("DELETE FROM provider_accounts WHERE id = ?1", [id])?;
            Ok(())
        })?;
        self.db.audit(self.clock.now(), "account_removed", &json!({ "account": id }))
    }

    pub fn set_account_status(&self, id: &str, status: &str, note: Option<&str>) -> Result<()> {
        let now = self.clock.now();
        let note = note.map(|n| self.redactor.clean(n));
        self.db.write(|tx| {
            tx.execute(
                "UPDATE provider_accounts SET status = ?2, status_note = ?3, last_verified_at = CASE WHEN ?2 = 'WORKING' THEN ?4 ELSE last_verified_at END, updated_at = ?4 WHERE id = ?1",
                params![id, status, note, now],
            )?;
            Ok(())
        })
    }

    pub fn endpoint(&self, provider_id: &str) -> Result<Endpoint> {
        Ok(Endpoint::of(&*self.profile(provider_id)?))
    }

    // Discovery --------------------------------------------------------------------------------

    /// Asks the provider about the account, its limits and its models, and brings the routes up to date.
    pub async fn refresh(&self, account_id: &str) -> std::result::Result<RefreshReport, ProviderError> {
        let own = |e: Error| ProviderError::not_sent(ErrorKind::UnknownProviderError, e.to_string());
        let account = self.account(account_id).map_err(own)?;
        let profile = self.profile(&account.provider_id).map_err(own)?;
        let key = self.key(account_id).map_err(own)?;
        let fail = |e: ProviderError| {
            if matches!(e.kind, ErrorKind::AuthenticationFailed | ErrorKind::AccountNotEligible) {
                let _ = self.set_account_status(account_id, "FAILED", Some(&e.message));
            }
            e
        };
        let state = self.client.account(&profile, key.as_deref()).await.map_err(fail)?;
        let live = self.client.live_limits(&profile).await.unwrap_or_default();
        let entries = self.client.catalogue(&profile, key.as_deref()).await.map_err(fail)?;
        let report = self.take_over(&profile, account_id, state.as_ref(), &entries, live).map_err(own)?;
        // Another profile may have come in the meantime. Then the list was read by yesterday's rules.
        if self.profile(&account.provider_id).is_ok_and(|p| p.reads_like(&profile)) {
            self.set_stale(account_id, false).map_err(own)?;
        }
        // A list that needs no key says nothing about whether the key works. The first answer will.
        if state.is_some() || profile.discovery.needs_key || profile.auth == Auth::None {
            self.set_account_status(account_id, "WORKING", None).map_err(own)?;
        }
        if let Some(state) = &state
            && let Some(route) = self.account_routes(account_id).map_err(own)?.first()
        {
            self.quotas.report(route, &state.report).map_err(own)?;
        }
        Ok(report)
    }

    /// Works the routes out again after a change of plan or profile, from what the list said last.
    /// `trust`: that list still counts. If not, nothing it said about prices is proven until it was read again.
    fn rebuild(&self, account_id: &str, trust: bool) -> Result<()> {
        let account = self.account(account_id)?;
        let profile = self.profile(&account.provider_id)?;
        let live = self.live_numbers(&profile, LiveNumbers::default())?;
        self.db.write(|tx| {
            let mut s = tx.prepare("SELECT id, upstream_id, price_json, more_json FROM model_routes WHERE account_id = ?1")?;
            let rows: Vec<(String, String, PriceCard, More)> = s
                .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?, r.json("price_json")?, r.json("more_json")?)))?
                .collect::<std::result::Result<_, _>>()?;
            for (id, upstream, price, mut more) in rows {
                // A price from the documentation was never in the list.
                let list = if trust && price.source == PriceSource::Catalogue { price } else { PriceCard::default() };
                let terms = Terms::of(&profile, &account.facts.tier, &upstream, list, more.retires_at, &live);
                more.follow(&profile, &upstream);
                tx.execute(
                    "UPDATE model_routes SET cost_class = ?2, price_json = ?3, overage_json = ?4, constraints_json = ?5, privacy_json = ?6, more_json = ?7,
                       request_weight = ?8, promotion_ends_at = ?9, updated_at = ?10 WHERE id = ?1",
                    params![
                        id,
                        class_text(terms.class),
                        serde_json::to_string(&terms.price)?,
                        serde_json::to_string(&profile.overage)?,
                        serde_json::to_string(&terms.constraints)?,
                        serde_json::to_string(&profile.privacy)?,
                        serde_json::to_string(&more)?,
                        terms.weight,
                        terms.ends,
                        self.clock.now()
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Limits and weights that the provider publishes as data. What cannot be read now stays as it was.
    fn live_numbers(&self, profile: &Profile, new: LiveNumbers) -> Result<LiveNumbers> {
        let key = format!("live:{}", profile.id);
        let mut all: LiveNumbers = self.db.setting(&key)?.unwrap_or_default();
        if new == LiveNumbers::default() {
            return Ok(all);
        }
        if !new.limits.is_empty() {
            all.limits = new.limits;
        }
        if !new.weights.is_empty() {
            all.weights = new.weights;
        }
        self.db.set_setting(&key, &all)?;
        Ok(all)
    }

    fn take_over(
        &self,
        profile: &Profile,
        account_id: &str,
        state: Option<&AccountState>,
        entries: &[Entry],
        live: LiveNumbers,
    ) -> Result<RefreshReport> {
        let now = self.clock.now();
        let live = self.live_numbers(profile, live)?;
        let mut report = RefreshReport { models: entries.len(), ..Default::default() };
        let was_free: HashMap<String, bool> = self.db.read(|c| {
            let mut s = c.prepare("SELECT upstream_id, price_json, cost_class FROM model_routes WHERE account_id = ?1 AND missing_since IS NULL")?;
            let rows = s.query_map([account_id], |r| {
                let price: PriceCard = r.json("price_json")?;
                Ok((r.get::<_, String>(0)?, price.verdict() == PriceVerdict::Free && r.get::<_, String>(2)? != "PAID"))
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        let known_before = !was_free.is_empty();
        let mut seen: HashSet<&str> = HashSet::new();
        self.db.write(|tx| {
            // Read here and not before the provider was asked: the user may have changed the plan while it answered.
            let mut facts: AccountFacts =
                tx.query_row("SELECT facts_json FROM provider_accounts WHERE id = ?1", [account_id], |r| r.json("facts_json"))?;
            if let Some(state) = state {
                if let Some(tier) = &state.tier {
                    facts.tier.clone_from(tier);
                    facts.funded = money(profile, tier, facts.funded);
                }
                // What the provider says about a setting beats what the user once confirmed.
                facts.settings_off.retain(|s| !state.settings_on.contains(s));
                for setting in &state.settings_off {
                    if !facts.settings_off.contains(setting) {
                        facts.settings_off.push(setting.clone());
                    }
                }
                save_facts(tx, account_id, &facts, now)?;
            }
            for entry in entries {
                seen.insert(&entry.id);
                let listed = profile.listed(&entry.id);
                let terms = Terms::of(profile, &facts.tier, &entry.id, entry.price.clone(), entry.retires_at, &live);
                let free = terms.price.verdict() == PriceVerdict::Free && terms.class != CostClass::Paid;
                let mut caps = entry.caps.clone();
                if let Some(listed) = listed {
                    caps.fill_from(&listed.caps);
                }
                caps.fill_from(&profile.defaults);
                if caps.input.is_empty() {
                    caps.input = vec![Modality::Text];
                }
                let name = model_name(&entry.id);
                tx.execute(
                    "INSERT INTO models(id, family, name, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO NOTHING",
                    params![name.canonical, name.family, listed.and_then(|m| m.name.as_deref()).unwrap_or(&entry.name), now],
                )?;
                let id = format!("{}:{}", account_id, entry.id);
                let old: Option<More> = optional(tx.query_row("SELECT more_json FROM model_routes WHERE id = ?1", [&id], |r| r.json("more_json")))?;
                let mut more = More { extra: Value::Null, retires_at: entry.retires_at, ..old.unwrap_or_default() };
                more.follow(profile, &entry.id);
                let display = listed.and_then(|m| m.name.clone()).unwrap_or_else(|| tidy(&entry.name));
                tx.execute(
                    "INSERT INTO model_routes(id, provider_id, account_id, upstream_id, canonical_id, name, cost_class, caps_json, price_json, overage_json,
                       constraints_json, privacy_json, more_json, request_weight, promotion_ends_at, caps_verified_at, first_seen_at, last_seen_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16, ?16, ?16)
                     ON CONFLICT(id) DO UPDATE SET canonical_id = excluded.canonical_id, name = excluded.name, cost_class = excluded.cost_class, caps_json = excluded.caps_json,
                       price_json = excluded.price_json, overage_json = excluded.overage_json, constraints_json = excluded.constraints_json, privacy_json = excluded.privacy_json,
                       more_json = excluded.more_json, request_weight = excluded.request_weight, promotion_ends_at = excluded.promotion_ends_at,
                       caps_verified_at = excluded.caps_verified_at, last_seen_at = excluded.last_seen_at, missing_since = NULL, updated_at = excluded.updated_at",
                    params![
                        id,
                        profile.id,
                        account_id,
                        entry.id,
                        name.canonical,
                        display,
                        class_text(terms.class),
                        serde_json::to_string(&caps)?,
                        serde_json::to_string(&terms.price)?,
                        serde_json::to_string(&profile.overage)?,
                        serde_json::to_string(&terms.constraints)?,
                        serde_json::to_string(&profile.privacy)?,
                        serde_json::to_string(&more)?,
                        terms.weight,
                        terms.ends,
                        now
                    ],
                )?;
                report.free += free as usize;
                match (was_free.get(&entry.id), free) {
                    (None | Some(false), true) if known_before => report.new_free.push(display),
                    (Some(true), false) => report.no_longer_free.push(display),
                    _ => {}
                }
            }
            for (upstream, free) in &was_free {
                if !seen.contains(upstream.as_str()) {
                    tx.execute("UPDATE model_routes SET missing_since = ?3, updated_at = ?3 WHERE account_id = ?1 AND upstream_id = ?2", params![account_id, upstream, now])?;
                    if *free {
                        report.gone.push(upstream.clone());
                    }
                }
            }
            Ok(())
        })?;
        for names in [&mut report.new_free, &mut report.no_longer_free, &mut report.gone] {
            names.sort();
        }
        if !(report.new_free.is_empty() && report.no_longer_free.is_empty() && report.gone.is_empty()) {
            self.db.audit(now, "models_changed", &json!({ "provider": profile.id, "new_free": report.new_free, "no_longer_free": report.no_longer_free, "gone": report.gone }))?;
        }
        Ok(report)
    }

    // Routes -----------------------------------------------------------------------------------

    /// Routes with their state worked out for this moment.
    pub fn routes(&self, which: Which) -> Result<Vec<RouteView>> {
        let accounts: HashMap<String, Account> = self.accounts()?.into_iter().map(|a| (a.id.clone(), a)).collect();
        let profiles = self.profiles.read().unwrap_or_else(|e| e.into_inner()).clone();
        let settings = self.settings.get();
        let homes = self.homes.read().unwrap_or_else(|e| e.into_inner()).clone();
        let since = self.since.read().unwrap_or_else(|e| e.into_inner()).clone();
        let now = self.clock.now();
        let (free_only, one) = match which {
            Which::All => (false, None),
            Which::NotPaid => (true, None),
            Which::One(id) => (false, Some(id)),
        };
        let mut views: Vec<RouteView> = self.db.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT r.*, m.family AS family, p.enabled AS provider_on, s.cooldown_until, s.cooldown_reason, s.failures, s.last_error_json, s.last_used_at, s.calibration_json
                 FROM model_routes r JOIN models m ON m.id = r.canonical_id JOIN providers p ON p.id = r.provider_id
                 LEFT JOIN route_state s ON s.route_id = r.id
                 WHERE (NOT ?1 OR r.cost_class <> 'PAID') AND (?2 IS NULL OR r.id = ?2) ORDER BY r.provider_id, r.name, r.id",
            )?;
            let rows = s.query_map(params![free_only, one], |r| {
                let provider_id: String = r.get("provider_id")?;
                let profile = profiles.get(&provider_id);
                let more: More = r.json("more_json")?;
                let mut caps: Capabilities = more.user_caps.clone().unwrap_or_default();
                caps.fill_from(&r.json("caps_json")?);
                if more.no_tools_until.is_some_and(|t| t > now) {
                    caps.tools = Some(false);
                }
                let canonical: String = r.get("canonical_id")?;
                let mut limits: Vec<Constraint> = r.json("constraints_json")?;
                if !limits.iter().any(|c| c.metric == Metric::Concurrent) {
                    limits.push(at_once(settings.routing.per_account));
                }
                let route = ModelRoute {
                    id: r.get("id")?,
                    provider_name: profile.map_or_else(|| provider_id.clone(), |p| p.name.clone()),
                    account_id: r.get("account_id")?,
                    upstream_id: r.get("upstream_id")?,
                    family: r.get("family")?,
                    lineage: model_name(&canonical).lineage,
                    canonical_id: canonical,
                    name: r.get("name")?,
                    protocol: profile.map(|p| p.protocol.as_str().to_string()).unwrap_or_default(),
                    base_url: profile.map(|p| p.base_url.clone()).unwrap_or_default(),
                    caps,
                    price: r.json("price_json")?,
                    class: serde_json::from_value(r.get::<_, String>("cost_class")?.into()).unwrap_or_default(),
                    overage: r.json("overage_json")?,
                    promotion_ends_at: r.get("promotion_ends_at")?,
                    constraints: limits,
                    request_weight: r.get("request_weight")?,
                    privacy: r.json("privacy_json")?,
                    enabled: r.get("enabled")?,
                    status: RouteStatus::Discovered,
                    status_reasons: vec![],
                    suspended: r.get("suspended")?,
                    simulated: profile.is_some_and(|p| p.simulated),
                    extra: more.extra,
                    refuses: more.refuses,
                    uses: more.uses,
                    caps_verified_at: r.get("caps_verified_at")?,
                    last_seen_at: r.get("last_seen_at")?,
                    provider_id,
                };
                let state = RouteState {
                    cooldown_until: r.get("cooldown_until")?,
                    cooldown_reason: r.get("cooldown_reason")?,
                    failures: r.get::<_, Option<u32>>("failures")?.unwrap_or(0),
                    last_error: r.get::<_, Option<String>>("last_error_json")?.and_then(|t| serde_json::from_str(&t).ok()),
                    last_used_at: r.get("last_used_at")?,
                    calibration: r.get::<_, Option<String>>("calibration_json")?.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(),
                };
                let mut around =
                    Surroundings { provider_on: r.get("provider_on")?, missing: r.get::<_, Option<i64>>("missing_since")?.is_some(), skip: more.skip, ..Default::default() };
                if let Some(account) = accounts.get(&route.account_id) {
                    around.account = account.facts.clone();
                    around.account_status.clone_from(&account.status);
                    around.account_note.clone_from(&account.note);
                }
                let home = homes.get(&route.provider_id);
                let asleep = is_own_pc(&route.provider_id) && !home.is_some_and(|h| h.awake.contains(&route.upstream_id));
                let awake_since = since.get(&(route.provider_id.clone(), route.upstream_id.clone())).copied();
                (around.busy, around.off) = home.map(|h| (h.busy.clone(), h.off.clone())).unwrap_or_default();
                Ok(RouteView { route, state, note: more.note, first_seen_at: r.get("first_seen_at")?, asleep, awake_since, also_called: more.also_called, around })
            })?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        // The practice provider only exists while it runs.
        views.retain(|v| profiles.contains_key(&v.route.provider_id));
        for view in &mut views {
            let verdict = judge_route(view, &settings, Chooser::Router, now);
            view.route.status = verdict.status;
            view.route.status_reasons = verdict.reasons;
        }
        Ok(views)
    }

    pub fn account_routes(&self, account_id: &str) -> Result<Vec<ModelRoute>> {
        Ok(self.routes(Which::All)?.into_iter().map(|v| v.route).filter(|r| r.account_id == account_id).collect())
    }

    pub fn route(&self, id: &str) -> Result<RouteView> {
        self.routes(Which::One(id))?.pop().ok_or_else(|| Error::other("This model is no longer in the list."))
    }

    /// May this route be used now? The router never leaves strict mode; a person who picked the route by hand can,
    /// if they switched strict mode off.
    pub fn verdict(&self, view: &RouteView, chooser: Chooser) -> Verdict {
        judge_route(view, &self.settings.get(), chooser, self.clock.now())
    }

    pub fn set_route_enabled(&self, id: &str, on: bool) -> Result<()> {
        self.change_route(id, "enabled = ?2", params![id, on])
    }

    pub fn set_provider_enabled(&self, id: &str, on: bool) -> Result<()> {
        self.db.write(|tx| {
            tx.execute("UPDATE providers SET enabled = ?2 WHERE id = ?1", params![id, on])?;
            Ok(())
        })
    }

    /// Abilities the user knows better than the provider's list.
    pub fn set_user_caps(&self, id: &str, caps: Option<Capabilities>) -> Result<()> {
        self.edit_more(id, |more| more.user_caps = caps)
    }

    /// The endpoint refused tools. It is left alone for tool work until the next look, a week later.
    pub fn learn_no_tools(&self, id: &str) -> Result<()> {
        let until = self.clock.now() + 7 * DAY;
        self.edit_more(id, |more| more.no_tools_until = Some(until))
    }

    fn edit_more(&self, id: &str, edit: impl FnOnce(&mut More)) -> Result<()> {
        self.db.write(|tx| {
            let mut more: More =
                tx.query_row("SELECT more_json FROM model_routes WHERE id = ?1", [id], |r| r.json("more_json"))?;
            edit(&mut more);
            tx.execute(
                "UPDATE model_routes SET more_json = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(&more)?],
            )?;
            Ok(())
        })
    }

    fn change_route(&self, id: &str, what: &str, values: &[&dyn store::rusqlite::ToSql]) -> Result<()> {
        self.db.write(|tx| {
            if tx.execute(&format!("UPDATE model_routes SET {what} WHERE id = ?1"), values)? == 0 {
                return Err(Error::other(format!("There is no route \"{id}\".")));
            }
            Ok(())
        })
    }

    /// The provider charged for something that had to be free. Nothing uses this route until the user says so.
    pub fn suspend(&self, route: &ModelRoute, why: &str) -> Result<()> {
        self.change_route(&route.id, "suspended = ?2", params![route.id, why])?;
        self.db.audit(self.clock.now(), "route_suspended", &json!({ "route": route.id, "why": why }))
    }

    /// Another model answered than the one that was asked. That name rings no second time once the user has accepted it.
    pub fn note_other_name(&self, id: &str, name: &str) -> Result<()> {
        self.edit_more(id, |more| more.answered_by = Some(name.into()))
    }

    /// Is a model of this family proven to be free on this account?
    pub fn is_free_there(&self, account_id: &str, family: &str) -> Result<bool> {
        let views = self.routes(Which::NotPaid)?;
        let mut same = views.iter().map(|v| &v.route).filter(|r| r.account_id == account_id && r.family == family);
        Ok(same.any(|r| r.price.verdict() == PriceVerdict::Free))
    }

    pub fn clear_suspension(&self, id: &str) -> Result<()> {
        self.edit_more(id, |more| more.also_called.extend(more.answered_by.take()))?;
        self.change_route(id, "suspended = NULL", params![id])?;
        self.db.audit(self.clock.now(), "route_unsuspended", &json!({ "route": id }))
    }

    // Health -----------------------------------------------------------------------------------

    /// `asked_at`: when the question was sent. What went wrong with another request since then still counts.
    pub fn note_success(&self, route_id: &str, asked_at: i64, calibration: Option<Calibration>) -> Result<()> {
        let now = self.clock.now();
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO route_state(route_id, last_used_at, calibration_json) VALUES (?1, ?2, coalesce(?3, '{\"factor\":1.0,\"samples\":0}'))
                 ON CONFLICT(route_id) DO UPDATE SET last_used_at = ?2, calibration_json = coalesce(?3, calibration_json)",
                params![route_id, now, calibration.map(|c| serde_json::to_string(&c)).transpose()?],
            )?;
            tx.execute(
                "UPDATE route_state SET failures = 0, cooldown_until = NULL, cooldown_reason = NULL
                 WHERE route_id = ?1 AND coalesce(json_extract(last_error_json, '$.at'), 0) <= ?2",
                params![route_id, asked_at],
            )?;
            // An answer is the best proof that the key works, and with some providers the only one.
            tx.execute(
                "UPDATE provider_accounts SET status = 'WORKING', status_note = NULL, last_verified_at = ?2, updated_at = ?2
                 WHERE status = 'UNVERIFIED' AND id = (SELECT account_id FROM model_routes WHERE id = ?1)",
                params![route_id, now],
            )?;
            Ok(())
        })
    }

    /// Decides how long a route rests after an error, and writes the error down.
    pub fn note_failure(&self, route: &ModelRoute, error: &ProviderError, with_tools: bool) -> Result<()> {
        let now = self.clock.now();
        let (failures, last, used, rested) = self.db.read(|c| {
            let before = c.query_row(
                "SELECT failures, last_error_json, last_used_at, cooldown_until FROM route_state WHERE route_id = ?1",
                [&route.id],
                |r| {
                    let last = r.get::<_, Option<String>>(1)?.and_then(|t| serde_json::from_str::<Value>(&t).ok());
                    Ok((r.get::<_, u32>(0)?, last, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?))
                },
            );
            Ok(optional(before)?.unwrap_or_default())
        })?;
        // "Too many requests" once more, with no answer in between. That says nothing about the health of the route, so
        // it is counted apart. Refusals that arrive while the route already rests belong to the same wave.
        let again = last
            .filter(|e| e["kind"] == "rate_limited" && e["at"].as_i64() == used)
            .map_or(0, |e| e["again"].as_u64().unwrap_or(0) + u64::from(rested.is_none_or(|t| t <= now)));
        let growing = |first: i64, most: i64, times: u64| {
            let pause = (first << times.min(10)).min(most);
            pause + (pause as f64 * 0.25 * random_fraction()) as i64
        };
        // "Try again in 0 seconds", or a time that is over because the clocks differ, would only bring the next refusal.
        let retry_at = error.retry_at.filter(|t| *t > now + 1_000);
        let (until, counts) = match error.kind {
            ErrorKind::RateLimited => {
                let known = self.quotas.used_up(route, error.limit, retry_at)?;
                (Some(known.unwrap_or(now + growing(20_000, 10 * MINUTE, again))), false)
            }
            ErrorKind::QuotaExhausted => {
                let known = self.quotas.used_up(route, error.limit, retry_at)?;
                (Some(known.unwrap_or(now + HOUR)), false)
            }
            ErrorKind::PaymentRequired => (Some(retry_at.unwrap_or(now + 6 * HOUR)), false),
            ErrorKind::ModelNotFound => (Some(now + 12 * HOUR), false),
            ErrorKind::AccountNotEligible => (Some(now + 6 * HOUR), false),
            ErrorKind::AuthenticationFailed => {
                self.set_account_status(&route.account_id, "FAILED", Some(&error.message))?;
                (None, false)
            }
            ErrorKind::UnsupportedCapability if with_tools => {
                self.learn_no_tools(&route.id)?;
                (None, false)
            }
            // On the user's own computer a long pause protects nobody, and what took the memory can be closed at once.
            ErrorKind::LocalModelFailed => (Some(now + growing(3_000, 15_000, failures.into())), true),
            kind if kind.is_outage() => {
                (Some(retry_at.unwrap_or(now + growing(3_000, 15 * MINUTE, failures.into()))), true)
            }
            _ => (None, false),
        };
        let detail = json!({
            "kind": error.kind, "message": self.redactor.clean(&error.message), "status": error.status, "at": now, "again": again,
        });
        self.db.write(|tx| {
            tx.execute(
                "INSERT INTO route_state(route_id, cooldown_until, cooldown_reason, failures, last_error_json, last_used_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(route_id) DO UPDATE SET cooldown_until = max(coalesce(cooldown_until, 0), coalesce(?2, 0)), cooldown_reason = coalesce(?3, cooldown_reason),
                   failures = failures + ?4, last_error_json = ?5, last_used_at = ?6",
                params![route.id, until, until.map(|_| error.kind.advice()), counts, detail.to_string(), now],
            )?;
            Ok(())
        })
    }

    /// The user wants a resting route to be tried again at once.
    pub fn wake(&self, route_id: &str) -> Result<()> {
        self.db.write(|tx| {
            tx.execute("UPDATE route_state SET cooldown_until = NULL, cooldown_reason = NULL, failures = 0 WHERE route_id = ?1", [route_id])?;
            Ok(())
        })
    }
}

fn save_facts(tx: &store::Transaction, account_id: &str, facts: &AccountFacts, now: i64) -> Result<()> {
    let facts = serde_json::to_string(facts)?;
    tx.execute(
        "UPDATE provider_accounts SET facts_json = ?2, updated_at = ?3 WHERE id = ?1",
        params![account_id, facts, now],
    )?;
    Ok(())
}

fn save_provider(tx: &store::Transaction, p: &Profile, now: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO providers(id, name, protocol, base_url, cost_class, profile_version, profile_json, verified_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, protocol = excluded.protocol, base_url = excluded.base_url, cost_class = excluded.cost_class,
           profile_version = excluded.profile_version, profile_json = excluded.profile_json, verified_at = excluded.verified_at, updated_at = excluded.updated_at",
        params![p.id, p.name, p.protocol.as_str(), p.base_url, class_text(p.class), p.version, serde_json::to_string(p)?, p.price_checked_at(), now],
    )?;
    Ok(())
}

/// Why the user cannot have a provider like this one.
fn kept_for_the_app(p: &Profile) -> Option<&'static str> {
    if p.simulated || p.id == PRACTICE {
        Some("only the app itself has a practice provider")
    } else if is_own_pc(&p.id) {
        Some("the app gives such names only to your own computers")
    } else {
        None
    }
}

fn class_text(class: CostClass) -> String {
    serde_json::to_value(class).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// "Z.ai: GLM 5.3 (free)" is shown as "GLM 5.3": the provider and the price have their own places.
/// "DeepSeek: V4.1 Flash" keeps its maker, because "V4.1 Flash" alone could be anybody's.
fn tidy(name: &str) -> String {
    let name = name.trim_end_matches("(free)").trim_end_matches("(Free)").trim().trim_end_matches(':');
    // Only at a colon with a space: "qwen3.8:27b" is one name.
    let short = name.split_once(": ").map_or(name.to_string(), |(maker, model)| {
        let letters = model.chars().take_while(char::is_ascii_alphabetic).count();
        let only_a_version = letters <= 1 && model.chars().nth(letters).is_some_and(|c| c.is_ascii_digit());
        if only_a_version { format!("{maker} {model}") } else { model.into() }
    });
    if short.trim().is_empty() { "?".into() } else { short.trim().into() }
}

/// The plan's limits, with the numbers the provider publishes as data in place of the written ones.
fn constraints(
    profile: &Profile,
    tier: &str,
    upstream: &str,
    live: &[(String, Metric, Window, f64)],
) -> Vec<Constraint> {
    let mut out = profile.limits(tier, upstream);
    for c in &mut out {
        if let Some((.., n)) = live.iter().find(|(t, m, w, _)| t == tier && *m == c.metric && *w == c.window) {
            c.limit = Some(*n);
            c.source = LimitSource::AccountApi;
        }
    }
    out
}

/// Where a provider says nothing about requests at the same time, the user's setting counts.
fn at_once(most: u32) -> Constraint {
    Constraint {
        metric: Metric::Concurrent,
        window: Window::InFlight,
        limit: Some(most as f64),
        scope: Scope::Account,
        pool: None,
        reset: Reset::Rolling,
        source: LimitSource::Assumed,
        weights: None,
        note: None,
    }
}

fn judge_route(view: &RouteView, settings: &Settings, chooser: Chooser, now: i64) -> Verdict {
    let (route, around) = (&view.route, &view.around);
    let verdict = |status, reasons| Verdict { status, reasons, later: false, at: None };
    let because = |status, why: &str| verdict(status, vec![why.to_string()]);
    if route.simulated && !settings.data.practice {
        return because(RouteStatus::Blocked, "Practice mode is off.");
    }
    if let Some(why) = &around.skip {
        return because(RouteStatus::Blocked, why);
    }
    if let Some(why) = &route.suspended {
        return verdict(RouteStatus::Blocked, vec![format!("Paused: {why}")]);
    }
    if let Some(why) = &around.account.alarm {
        return verdict(RouteStatus::Blocked, vec![format!("Paused: {why}")]);
    }
    if around.missing {
        return because(RouteStatus::Discontinued, "The provider no longer lists this model.");
    }
    if route.promotion_ends_at.is_some_and(|end| end <= now) {
        return because(RouteStatus::Expired, "The free offer has ended.");
    }
    let case = CostCase {
        class: route.class,
        price: &route.price,
        overage: &route.overage,
        promotion_ends_at: route.promotion_ends_at,
        account: &around.account,
        suspended: None,
        billable_extras: &[],
    };
    let blocks = judge(&case, &settings.cost, chooser, now);
    if !blocks.is_empty() {
        let status = match route.price.verdict() {
            PriceVerdict::Costs(_) => RouteStatus::Paid,
            _ if route.class == CostClass::Paid => RouteStatus::Paid,
            PriceVerdict::Unknown => RouteStatus::Unverified,
            PriceVerdict::Free => RouteStatus::Blocked,
        };
        // Next to a price, the other reasons only repeat it.
        let priced = blocks.iter().find(|b| b.code == BlockCode::CostsMoney).map(|b| vec![b.message.clone()]);
        return verdict(status, priced.unwrap_or_else(|| blocks.into_iter().map(|b| b.message).collect()));
    }
    if !route.uses.is_empty() && !route.uses.contains(&settings.cost.use_case) {
        return because(RouteStatus::Blocked, "The provider's terms do not allow the use you chose in Settings.");
    }
    if !around.provider_on || !route.enabled {
        return because(RouteStatus::Blocked, "Switched off by you.");
    }
    // Half of the providers have a list that is open to everybody, so only the first question shows whether the key works.
    if around.account_status == "FAILED" {
        return because(RouteStatus::Blocked, around.account_note.as_deref().unwrap_or("The account does not work."));
    }
    if let Some(why) = &around.off {
        return because(RouteStatus::Offline, why);
    }
    if let Some(why) = &around.busy {
        return Verdict { status: RouteStatus::Degraded, reasons: vec![why.clone()], later: true, at: None };
    }
    if let Some(until) = view.state.cooldown_until.filter(|t| *t > now) {
        let status = match view.state.failures {
            0 => RouteStatus::RateLimited,
            1 | 2 => RouteStatus::Degraded,
            _ => RouteStatus::Offline,
        };
        let why = view.state.cooldown_reason.clone().unwrap_or_else(|| "Resting after an error.".into());
        return Verdict { status, reasons: vec![why], later: true, at: Some(until) };
    }
    verdict(RouteStatus::Eligible, vec![])
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
