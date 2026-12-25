//! Administrator rights for single conversations: who has them, since when, and when they end. They are written down nowhere,
//! so after a start of the app there are none.

use crate::hub::Hub;
use crate::settings::Shared;
use domain::clock::{MINUTE, SharedClock};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use store::Db;
use tokio_util::sync::CancellationToken;
use tools::admin::{Getting, Helper, Rights};
use tools::process::{Finished, Launch, execute};
use tools::{Failure, Result};

pub type Starting = Pin<Box<dyn Future<Output = Result<Helper>> + Send>>;
/// Lets Windows ask the user, and gives the helper after a yes. Tests put their own in its place.
pub type Start = Arc<dyn Fn() -> Starting + Send + Sync>;

struct On {
    helper: Arc<Helper>,
    since: i64,
    used_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Since {
    pub conversation_id: String,
    pub since: i64,
}

/// How things stand, for the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct View {
    /// "ask": Windows can be asked for them. "always": the app itself was started as administrator. "none": not on this
    /// system.
    pub here: &'static str,
    pub on: Vec<Since>,
    /// The conversation for which Windows asks right now.
    pub asks: Option<String>,
}

pub struct Admin {
    db: Arc<Db>,
    clock: SharedClock,
    settings: Shared,
    hub: Arc<Hub>,
    /// None: Windows cannot be asked, or need not be.
    start: Option<Start>,
    on: Mutex<BTreeMap<String, On>>,
    asks: Mutex<Option<String>>,
    turn: tokio::sync::Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Says for whom Windows asks, as long as it is there.
struct Asks<'a>(&'a Admin);

impl<'a> Asks<'a> {
    fn about(admin: &'a Admin, conversation: &str) -> Self {
        *lock(&admin.asks) = Some(conversation.into());
        admin.hub.changed("state");
        Self(admin)
    }
}

impl Drop for Asks<'_> {
    fn drop(&mut self) {
        *lock(&self.0.asks) = None;
        self.0.hub.changed("state");
    }
}

impl Admin {
    pub fn new(db: Arc<Db>, clock: SharedClock, settings: Shared, hub: Arc<Hub>, stand_in: Option<Start>) -> Self {
        let usual =
            || tools::admin::can_ask().then(|| Arc::new(|| Box::pin(tools::admin::start()) as Starting) as Start);
        let start = stand_in.or_else(usual);
        Self { db, clock, settings, hub, start, on: Mutex::default(), asks: Mutex::default(), turn: Default::default() }
    }

    pub fn view(&self) -> View {
        let here = match &self.start {
            Some(_) => "ask",
            None if tools::admin::has_rights() => "always",
            None => "none",
        };
        let on = lock(&self.on);
        let on = on.iter().filter(|(_, on)| !on.helper.has_ended());
        let on = on.map(|(id, on)| Since { conversation_id: id.clone(), since: on.since }).collect();
        View { here, on, asks: lock(&self.asks).clone() }
    }

    pub fn is_on(&self, conversation: &str) -> bool {
        lock(&self.on).get(conversation).is_some_and(|on| !on.helper.has_ended())
    }

    /// Whether the agent of a conversation gets the tool that needs them.
    pub fn is_offered(&self, conversation: &str) -> bool {
        self.start.is_some() && (self.settings.get().tools.admin_ask || self.is_on(conversation))
    }

    /// What a tool call of this conversation gets.
    pub fn of(self: &Arc<Self>, conversation: Option<&str>) -> Option<Arc<dyn Rights>> {
        let conversation = conversation.filter(|c| self.is_offered(c))?.to_string();
        Some(Arc::new(Mine { admin: self.clone(), conversation }))
    }

    fn helper(&self, conversation: &str) -> Option<Arc<Helper>> {
        let mut all = lock(&self.on);
        let on = all.get_mut(conversation).filter(|on| !on.helper.has_ended())?;
        on.used_at = self.clock.now();
        Some(on.helper.clone())
    }

    /// Switches them on for one conversation. Windows asks the user, unless they are on already.
    pub async fn begin(self: &Arc<Self>, conversation: &str) -> Result<Arc<Helper>> {
        if let Some(helper) = self.helper(conversation) {
            return Ok(helper);
        }
        let start = self.start.as_ref().ok_or_else(|| {
            Failure::refused(if tools::admin::has_rights() {
                "The app was started as administrator, so everything it runs has these rights already."
            } else {
                "Administrator rights for one chat only exist on Windows."
            })
        })?;
        // One question of Windows at a time. Whoever waited here may have the rights by now.
        let _turn = self.turn.lock().await;
        if let Some(helper) = self.helper(conversation) {
            return Ok(helper);
        }
        let _asks = Asks::about(self, conversation);
        let helper = Arc::new(start().await?);
        let now = self.clock.now();
        lock(&self.on).insert(conversation.into(), On { helper: helper.clone(), since: now, used_at: now });
        self.note("admin_on", conversation, "");
        // It may also end by itself, for example because somebody ends it in the Task Manager.
        let (me, own, id) = (Arc::downgrade(self), Arc::downgrade(&helper), conversation.to_string());
        tokio::spawn(async move {
            let Some(waits) = own.upgrade().map(|h| h.until_ended()) else { return };
            waits.await;
            let Some(me) = me.upgrade() else { return };
            let mut all = lock(&me.on);
            if all.get(&id).is_some_and(|on| on.helper.has_ended()) {
                all.remove(&id);
                drop(all);
                me.note("admin_off", &id, "the helper has ended");
            }
        });
        Ok(helper)
    }

    /// Runs what the app itself needs, one after the other, outside of any conversation. Windows asks once, and the
    /// rights end with the last of them.
    pub async fn once(&self, work: &[Launch]) -> Result<Vec<Finished>> {
        let helper = match &self.start {
            Some(start) => {
                let _turn = self.turn.lock().await;
                Some(start().await?)
            }
            None if tools::admin::has_rights() => None,
            None => return Err(Failure::refused("Administrator rights only exist on Windows.")),
        };
        let cancel = CancellationToken::new();
        let mut done = Vec::new();
        for launch in work {
            done.push(match &helper {
                Some(helper) => helper.run(launch, &cancel).await?,
                None => execute(launch, &cancel).await?,
            });
        }
        Ok(done)
    }

    /// Takes them away again. What still runs with them is stopped.
    pub fn end(&self, conversation: &str, why: &str) {
        let Some(on) = lock(&self.on).remove(conversation) else { return };
        on.helper.end();
        self.note("admin_off", conversation, why);
    }

    /// Ends those that nobody has used for as long as the settings say.
    pub fn tidy(&self) {
        let (now, most) = (self.clock.now(), self.settings.get().tools.admin_minutes as i64 * MINUTE);
        let mut late = Vec::new();
        for (id, on) in lock(&self.on).iter_mut() {
            if on.helper.is_busy() {
                on.used_at = now;
            } else if most > 0 && now - on.used_at >= most {
                late.push(id.clone());
            }
        }
        late.iter().for_each(|id| self.end(id, "not used any more"));
    }

    /// Ends all of them and waits a moment for their programs: they are the app's own file, and an installer needs that.
    pub fn close(&self) {
        let all = std::mem::take(&mut *lock(&self.on));
        all.values().for_each(|on| on.helper.end());
        let begun = Instant::now();
        for (id, on) in &all {
            if !on.helper.wait(Duration::from_secs(3).saturating_sub(begun.elapsed())) {
                tracing::warn!("a helper with administrator rights is still there");
            }
            self.note("admin_off", id, "the app was closed");
        }
    }

    fn note(&self, what: &str, conversation: &str, why: &str) {
        tracing::info!("{what} {conversation} {why}");
        let detail = json!({ "conversation_id": conversation, "why": why });
        if let Err(e) = self.db.audit(self.clock.now(), what, &detail) {
            tracing::error!("this could not be written down: {e}");
        }
        self.hub.changed("state");
    }
}

/// The rights of one conversation.
struct Mine {
    admin: Arc<Admin>,
    conversation: String,
}

impl Rights for Mine {
    fn are_on(&self) -> bool {
        self.admin.is_on(&self.conversation)
    }
    fn get(&self) -> Getting<'_> {
        Box::pin(self.admin.begin(&self.conversation))
    }
}
