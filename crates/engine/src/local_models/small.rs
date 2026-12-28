//! The small models beside the ones that answer: what listens, what reads aloud, and what finds texts by their meaning. Each
//! runs in a program of its own. It starts when it is needed, and ends after a while without work.

use super::view::download_view;
use super::{Engine, LocalModels, Runs, SETTLES, Wish, lock, patience, stopped};
use crate::settings::Voice as Wishes;
use domain::redact::Redactor;
use local::fit::{self, Need, Start};
use local::machine::{GIB, Machine};
use local::size_words;
use local::small::{Does, Small, SmallModel};
use local::tuning::Tuning;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tools::{Failure, FailureKind, Result};

/// One of them, while it is in memory.
pub(super) struct Helper {
    does: Does,
    pub(super) id: String,
    /// The file of the model, below the folder for models.
    pub(super) place: String,
    /// It works on the graphics card.
    pub(super) card: bool,
    pub(super) small: Small,
    /// It works on one thing at a time.
    pub(super) turn: tokio::sync::Mutex<()>,
    pub(super) used_at: Mutex<Instant>,
    redactor: Arc<Redactor>,
}

impl Helper {
    fn used(&self) {
        *lock(&self.used_at) = Instant::now();
    }
    pub(super) fn is_idle(&self, since: Duration) -> bool {
        self.turn.try_lock().is_ok() && lock(&self.used_at).elapsed() >= since
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.redactor.forget(&self.small.running.key);
    }
}

impl LocalModels {
    /// The one that is wished for, as soon as it is here. Until then, or without a choice: the first one that is here, or else
    /// the one that the app suggests.
    pub(super) fn small_model(&self, does: Does, how: &Wishes) -> Option<&SmallModel> {
        let wish = match does {
            Does::Listen => how.listens.as_str(),
            Does::Read => how.reads.as_str(),
            Does::Find => "",
        };
        let here = self.state().small.clone();
        let kind = || self.small.iter().filter(|v| v.does == does);
        let chosen = kind().find(|v| v.id == wish);
        let first = || kind().find(|v| here.contains(&v.id)).or(chosen).or_else(|| kind().next());
        chosen.filter(|v| here.contains(&v.id)).or_else(first)
    }

    /// Gives the one that does this, and starts it first if it has to be.
    pub(super) async fn helper(self: &Arc<Self>, does: Does, how: &Wishes) -> Result<Arc<Helper>> {
        let at = does as usize;
        let _alone = self.wakes[at].lock().await;
        let model = self.small_model(does, how).ok_or_else(|| Failure::failed("There is no model for this."))?;
        let now = self.state().helpers[at].clone();
        if let Some(helper) = now.filter(|h| h.id == model.id && h.small.running.alive()) {
            helper.used();
            return Ok(helper);
        }
        self.not_now()?;
        let (engine, folder) = (self.engine(Runs::Llama)?, self.folder());
        if !model.is_here(&folder) {
            let click = match does {
                Does::Find => "One click on the page Brain brings it.",
                _ => "One click in Settings, on the page Voice, brings it.",
            };
            return Err(Failure::new(FailureKind::NotFound, format!("{} is not here yet. {click}", model.name)));
        }
        // The one that was chosen before.
        self.hush(|h| h.does == does).await;
        // Whoever comes to the card first is loaded first, and the other one sees what is left.
        let _gate = if model.card { Some(self.turn_to_load().await?) } else { None };
        self.room_for(model, &engine).await?;
        let small = Small::start(&engine.program, model, &folder, patience(model.size()), &self.closed).await?;
        self.redactor.learn(&small.running.key);
        tracing::info!("{} is in memory after {:.1} s", model.name, small.running.loading);
        let helper = Arc::new(Helper {
            does,
            id: model.id.clone(),
            place: model.places().swap_remove(0),
            card: model.card,
            small,
            turn: Default::default(),
            used_at: Mutex::new(Instant::now()),
            redactor: self.redactor.clone(),
        });
        {
            let mut s = self.state();
            // Optimize may have begun in the meantime. Nothing else may run beside it.
            if s.optimizing.is_none() {
                s.helpers[at] = Some(helper.clone());
                drop(s);
                self.hub.changed("local");
                return Ok(helper);
            }
        }
        helper.small.running.stop().await;
        self.not_now()?;
        Err(stopped())
    }

    /// Waits until no other model is being loaded, but not for Optimize, which takes minutes.
    async fn turn_to_load(&self) -> Result<tokio::sync::MutexGuard<'_, ()>> {
        loop {
            self.not_now()?;
            if let Ok(gate) = self.gate.try_lock() {
                return Ok(gate);
            }
            // A video takes minutes. Nobody waits so long for a voice.
            if let Some(what) = &self.state().lent {
                return Err(Failure::refused(format!(
                    "The graphics card is busy with {what}. Try again when that is ready."
                )));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// A model that has nothing to do may leave for one that listens or speaks, but none that is writing an answer.
    async fn room_for(self: &Arc<Self>, model: &SmallModel, engine: &Engine) -> Result<()> {
        let need = Need { all: model.memory, core: model.memory, experts: false, read: 0 };
        let processor = Tuning { card_layers: Some(0), ..Default::default() };
        if model.does == Does::Find {
            // Nothing leaves for this one. Without it notes are found by their words, and that is worth less than an answer.
            return match fit::start(need, &processor, &self.machine(true).await, false) {
                Start::Tight(needs, free) => Err(Failure::failed(format!(
                    "There is not enough free memory for {}: it needs about {}, and {} are free right now.",
                    model.name,
                    size_words(needs),
                    size_words(free)
                ))),
                _ => Ok(()),
            };
        }
        if !model.card {
            return self.make_room(need, &processor, false, false, &|_| {}).await.map(|_| ());
        }
        if !engine.card || !fits(model, &self.machine(false).await) {
            return Err(Failure::failed(format!(
                "{} needs graphics with {} of memory to spare. Choose another voice in Settings, on the page Voice.",
                model.name,
                size_words(model.memory)
            )));
        }
        loop {
            let free = self.make_room(need, &Tuning::default(), false, false, &|_| {}).await?.card_free();
            if free >= model.memory {
                return Ok(());
            }
            if self.state().left_at.is_none_or(|at| at.elapsed() >= SETTLES) {
                return Err(Failure::failed(format!(
                    "There is not enough free graphics memory: {} needs about {}, and {} are free right now. Close other programs, or choose another voice in Settings.",
                    model.name,
                    size_words(model.memory),
                    size_words(free)
                )));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    /// Takes those out of the memory that are named. True if there were some.
    pub(super) async fn hush(&self, leaves: impl Fn(&Helper) -> bool) -> bool {
        let gone: Vec<Arc<Helper>> = self.state().helpers.iter_mut().filter_map(|h| h.take_if(|h| leaves(h))).collect();
        for helper in &gone {
            helper.small.running.stop().await;
        }
        if gone.is_empty() {
            return false;
        }
        self.state().left_at = Some(Instant::now());
        self.hub.changed("local");
        true
    }

    /// Whether one of them runs from this file.
    pub(super) fn helps_from(&self, place: &str) -> bool {
        self.state().helpers.iter().flatten().any(|h| h.place == place)
    }

    /// Gets it ready, so that the first words need not wait for it.
    pub async fn wake_small(self: &Arc<Self>, does: Does, how: &Wishes) -> Result<()> {
        self.helper(does, how).await.map(|_| ())
    }

    pub(super) async fn done_with<T>(&self, helper: &Arc<Helper>, out: Result<T>) -> Result<T> {
        helper.used();
        // Once its memory was not enough, llama.cpp answers everything with an error until it is started again.
        if out.as_ref().is_err_and(|e| e.kind == FailureKind::Failed) {
            self.hush(|h| std::ptr::eq(h, Arc::as_ptr(helper))).await;
        }
        out.map_err(|e| self.not_now().err().unwrap_or(e))
    }

    /// One click: whatever these models still lack is brought here, llama.cpp as well. The page shows how it goes on.
    pub async fn set_up_small(self: &Arc<Self>, ids: &[String]) -> Result<()> {
        let folder = self.folder();
        for id in ids {
            let model = self.small.iter().find(|v| v.id == *id);
            let model = model.ok_or_else(|| Failure::invalid("There is no such model."))?;
            if model.is_here(&folder) {
                continue;
            }
            match self.downloads()?.into_iter().find(|d| d.repo == model.repo) {
                Some(d) if d.state == "waiting" => {}
                Some(d) => self.resume_download(&d.id)?,
                None => {
                    let files = model.files.iter().map(|f| f.path.clone()).collect();
                    self.order(&Wish { repo: model.repo.clone(), files }).await?;
                }
            }
        }
        let missing = {
            let s = self.state();
            let llama = s.motor(Runs::Llama);
            llama.work.is_none() && !llama.is_ready()
        };
        if missing { self.install(Runs::Llama) } else { Ok(()) }
    }

    /// What there is for speech and for finding, what of it is here, and which of it is used.
    pub async fn small_view(&self, how: &Wishes) -> Value {
        let ready = self.state().motor(Runs::Llama).is_ready();
        let machine = self.machine(false).await;
        let used = Does::ALL.map(|does| self.small_model(does, how).map(|m| m.id.clone()));
        let downloads = self.downloads().unwrap_or_default();
        let s = self.state();
        let models = self.small.iter().map(|v| {
            let coming = downloads.iter().find(|d| d.repo == v.repo).map(|d| download_view(d, s.active.as_ref()));
            let place = v.places().swap_remove(0);
            // Under this name the page can delete it.
            let file = s.models.iter().find(|m| m.place() == place).map(|m| m.id.as_str());
            json!({
                "id": v.id, "does": v.does, "name": v.name, "about": v.about, "licence": v.licence, "size": v.size(),
                "page": format!("https://huggingface.co/{}", v.repo), "languages": v.languages, "speakers": v.speakers,
                "speed": v.speed, "card": v.card, "fits": fits(v, &machine), "here": s.small.contains(&v.id), "file": file, "coming": coming,
            })
        });
        json!({
            "models": models.collect::<Vec<_>>(), "listens": used[0], "reads": used[1], "finds": used[2],
            "engine": if ready { json!({ "state": "ready" }) } else { self.engine_view(&s, Runs::Llama, &machine) },
        })
    }
}

/// Whoever wants to hear something says so just before the question, and then the voice stays beside the model that answers.
pub(super) const NEEDED: Duration = Duration::from_secs(60);

/// Whether this computer has what it needs. The screen and other windows keep some of the card.
fn fits(model: &SmallModel, machine: &Machine) -> bool {
    !model.card || machine.card_memory() >= model.memory + GIB
}
