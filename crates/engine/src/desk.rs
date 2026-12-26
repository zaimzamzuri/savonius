//! Everything an agent works with, put together once when the app starts.

use crate::admin::Admin;
use crate::approvals::Approvals;
use crate::brain::Brain;
use crate::chats::Chats;
use crate::errands::Errands;
use crate::films::Films;
use crate::gateway::Gateway;
use crate::hub::Hub;
use crate::kits::Kits;
use crate::library::Library;
use crate::local_models::{LocalModels, StandIn};
use crate::media::Media;
use crate::pcs::Pcs;
use crate::projects::Projects;
use crate::quota::Quotas;
use crate::registry::{Registry, Which};
use crate::router::Router;
use crate::search::Searches;
use crate::servers::Servers;
use crate::settings::Shared;
use crate::shelf::Shelf;
use crate::skills::Skills;
use crate::suite::Suite;
use crate::texts::{Texts, Ums};
use crate::toolbox::Toolbox;
use crate::warm::Warm;
use domain::brand::brand;
use domain::clock::SharedClock;
use domain::cost::CostClass;
use domain::redact::Redactor;
use providers::{Client, Timeouts};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use store::{Db, Error, Result, SecretStore};
use tools::tavily::{self, Tavily};
use tools::web::Web;

/// What the engine needs from the program around it.
pub struct Outfit {
    pub db: Arc<Db>,
    pub clock: SharedClock,
    pub secrets: Arc<dyn SecretStore>,
    /// The app's own folder.
    pub data: PathBuf,
    /// The name it gives itself on the internet.
    pub user_agent: String,
    pub timeouts: Timeouts,
    /// Only tests put something in it.
    pub stand_in: StandIn,
}

/// The lists and texts the user can replace.
#[derive(Default)]
pub struct Words {
    pub kits: Kits,
    pub texts: Texts,
    pub suite: Suite,
    pub ums: Ums,
    /// What is wrong with the user's files.
    pub problems: Vec<String>,
}

pub struct Desk {
    pub db: Arc<Db>,
    pub clock: SharedClock,
    pub settings: Shared,
    pub redactor: Arc<Redactor>,
    pub quotas: Arc<Quotas>,
    pub registry: Arc<Registry>,
    pub local: Arc<LocalModels>,
    pub pcs: Arc<Pcs>,
    pub media: Arc<Media>,
    pub films: Arc<Films>,
    pub router: Arc<Router>,
    pub gateway: Arc<Gateway>,
    pub hub: Arc<Hub>,
    pub approvals: Arc<Approvals>,
    pub admin: Arc<Admin>,
    pub projects: Arc<Projects>,
    pub chats: Arc<Chats>,
    pub errands: Arc<Errands>,
    pub library: Arc<Library>,
    pub brain: Arc<Brain>,
    pub skills: Arc<Skills>,
    pub shelf: Shelf,
    pub toolbox: Arc<Toolbox>,
    pub servers: Arc<Servers>,
    pub warm: Warm,
    pub data: PathBuf,
    words: RwLock<Arc<Words>>,
}

impl Desk {
    /// Whether this model runs on one of the user's own computers.
    pub fn is_own(&self, route_id: &str) -> Result<bool> {
        let found = self.registry.routes(Which::One(route_id))?;
        Ok(found.iter().any(|v| v.route.class == CostClass::OwnComputer))
    }

    pub fn new(o: Outfit) -> Result<Self> {
        let Outfit { db, clock, secrets, data, user_agent, timeouts, stand_in } = o;
        let settings = Shared::load(db.clone())?;
        let redactor = Arc::new(Redactor::default());
        let client = Client::new(&user_agent, timeouts, clock.clone()).map_err(|e| Error::other(e.to_string()))?;
        let quotas = Arc::new(Quotas::new(db.clone(), clock.clone()));
        let registry = Arc::new(Registry::new(
            db.clone(),
            clock.clone(),
            secrets.clone(),
            redactor.clone(),
            settings.clone(),
            client.clone(),
            quotas.clone(),
            Some(data.clone()),
        )?);
        let hub = Arc::new(Hub::new(db.clone(), clock.clone()));
        let (admin, nearby) = (stand_in.admin.clone(), stand_in.pcs.clone());
        let maker = stand_in.workshop.as_ref().map(|(_, program)| program.clone());
        let admin = Arc::new(Admin::new(db.clone(), clock.clone(), settings.clone(), hub.clone(), admin));
        let local = Arc::new(LocalModels::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            redactor.clone(),
            hub.clone(),
            registry.clone(),
            data.clone(),
            &user_agent,
            stand_in,
        )?);
        let pcs = Arc::new(Pcs::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            redactor.clone(),
            hub.clone(),
            registry.clone(),
            local.clone(),
            secrets.clone(),
            nearby,
        )?);
        let router =
            Arc::new(Router::new(db.clone(), clock.clone(), settings.clone(), registry.clone(), quotas.clone()));
        let gateway = Arc::new(Gateway::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            registry.clone(),
            quotas.clone(),
            router.clone(),
            redactor.clone(),
            client,
            local.clone(),
            pcs.clone(),
        ));
        let approvals = Arc::new(Approvals::new(db.clone(), clock.clone(), hub.clone(), redactor.clone()));
        let shelf = Shelf::new(db.clone(), clock.clone(), &data);
        let media = Arc::new(Media::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            hub.clone(),
            shelf.clone(),
            local.clone(),
            pcs.clone(),
            data.clone(),
            &user_agent,
            maker,
        )?);
        let films = Arc::new(Films::new(db.clone(), clock.clone(), hub.clone(), shelf.clone(), media.clone(), &data));
        let searches = Arc::new(Searches::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            secrets.clone(),
            redactor.clone(),
            hub.clone(),
            Arc::new(Web::new(&user_agent).map_err(Error::Other)?),
            Tavily::new(&user_agent, tavily::ADDRESS).map_err(Error::Other)?,
        )?);
        let toolbox = Arc::new(Toolbox::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            redactor.clone(),
            hub.clone(),
            approvals.clone(),
            shelf.clone(),
            searches,
            admin.clone(),
        ));
        let me = mcp::Me {
            name: brand().slug.clone(),
            title: brand().name.clone(),
            version: user_agent.split('/').nth(1).unwrap_or("0").into(),
        };
        let servers = Arc::new(Servers::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            secrets,
            redactor.clone(),
            hub.clone(),
            shelf.clone(),
            &data,
            me,
        )?);
        let desk = Self {
            projects: Arc::new(Projects::new(db.clone(), clock.clone())),
            chats: Arc::new(Chats::new(db.clone(), clock.clone())),
            errands: Arc::new(Errands::new(db.clone())),
            library: Arc::new(Library::new(db.clone(), clock.clone())),
            brain: Arc::new(Brain::new(db.clone(), clock.clone(), redactor.clone())),
            skills: Arc::new(Skills::new(db.clone(), clock.clone(), settings.clone(), &data)),
            words: RwLock::default(),
            db,
            clock,
            settings,
            redactor,
            quotas,
            registry,
            local,
            pcs,
            media,
            films,
            router,
            gateway,
            hub,
            approvals,
            admin,
            shelf,
            toolbox,
            servers,
            warm: Warm::default(),
            data,
        };
        desk.reload_words();
        Ok(desk)
    }

    pub fn words(&self) -> Arc<Words> {
        self.words.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Reads the user's own texts, roles, tool groups and tests again.
    pub fn reload_words(&self) {
        let (kits, mut problems) = Kits::load(Some(&self.data));
        let (texts, more) = Texts::load(Some(&self.data));
        let (suite, faults) = Suite::load(Some(&self.data));
        let (ums, wrong) = Ums::load(Some(&self.data));
        problems.extend(more.into_iter().chain(faults).chain(wrong));
        *self.words.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(Words { kits, texts, suite, ums, problems });
    }
}
