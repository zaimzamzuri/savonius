//! The models of Strata. They do not come from a page on Hugging Face file by file: its own setup brings them, and goes over them
//! again when something has changed that they were made ready for.

use super::files::{Download, Part, Progress};
use super::{LocalModels, Runs, Tuning, Wish, seen_by};
use domain::ids::new_id;
use local::fetch::Word;
use local::fit::{fit, need};
use local::huggingface::Remote;
use local::library::Model;
use local::machine::Machine;
use local::server::Program;
use local::strata::{self, Offer, Strata};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

#[cfg(test)]
mod tests;

impl LocalModels {
    fn of_strata(&self, place: &str) -> Result<(&Strata, &Offer)> {
        let all = self.strata.as_ref();
        let found = all.and_then(|s| Some((s, s.at(place)?)));
        found.ok_or_else(|| Failure::new(FailureKind::NotFound, "This model is not in the list for Strata."))
    }

    /// Writes down that one of them is wanted. `wish.files` holds its name in our list.
    pub(super) fn order_from_strata(self: &Arc<Self>, wish: &Wish) -> Result<Download> {
        let [id] = wish.files.as_slice() else {
            return Err(Failure::invalid("One model of Strata comes at a time."));
        };
        let offer = self.strata.as_ref().and_then(|s| s.offer(id));
        let offer =
            offer.ok_or_else(|| Failure::new(FailureKind::NotFound, "This model is not in the list for Strata."))?;
        if !self.is_coming(Runs::Strata) {
            self.engine(Runs::Strata)?;
        }
        if self.state().models.iter().any(|m| m.place() == offer.place()) {
            return Err(Failure::invalid("This model is already here."));
        }
        let below = offer.place();
        let path = below.strip_prefix(&format!("{}/", strata::FOLDER)).unwrap_or(&below).to_string();
        self.wait_for(Download {
            id: new_id("down"),
            repo: strata::FOLDER.into(),
            revision: self.strata.as_ref().map(|s| s.program.version.clone()).unwrap_or_default(),
            name: offer.title(),
            files: vec![Part { file: Remote { path, size: offer.size(), ..Default::default() }, before: false }],
            state: "waiting".into(),
            problem: None,
            created_at: self.clock.now(),
        })
    }

    pub(super) async fn bring_from_strata(
        &self,
        d: &Download,
        progress: &Progress,
        at_first: &AtomicU64,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let place = d.files.first().map(|f| format!("{}/{}", d.repo, f.file.path)).unwrap_or_default();
        let (_, offer) = self.of_strata(&place)?;
        let told = |word: Word| {
            if let Word::There(done) = &word {
                let _ = at_first.compare_exchange(u64::MAX, *done, Ordering::Relaxed, Ordering::Relaxed);
            }
            if progress.hear(&word) {
                self.hub.changed("local");
            }
        };
        // One click brings both, and the model needs the program.
        while self.is_coming(Runs::Strata) {
            told(Word::Waits(&Failure::failed("Strata itself comes first.")));
            tokio::select! {
                _ = cancel.cancelled() => return Err(super::stopped()),
                _ = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
        }
        let usual = Tuning::default().context(&offer.facts());
        self.make_ready(offer, usual, &self.machine(false).await, cancel, &told).await?;
        tracing::info!("{} is here", d.name);
        Ok(())
    }

    fn is_coming(&self, runs: Runs) -> bool {
        self.state().motor(runs).work.is_some()
    }

    fn setup(&self) -> Result<Program> {
        let engine = self.engine(Runs::Strata)?;
        let theirs = self.stand_in.strata.as_ref().map(|(.., setup)| setup.clone());
        Ok(theirs.unwrap_or_else(|| strata::setup_of(&engine.program)))
    }

    async fn make_ready(
        &self,
        offer: &Offer,
        context: u32,
        machine: &Machine,
        cancel: &CancellationToken,
        told: &(dyn Fn(Word) + Send + Sync),
    ) -> Result<()> {
        let (setup, folder, state) = (self.setup()?, self.folder(), self.strata_state());
        let version = self.strata.as_ref().map(|s| s.program.version.as_str()).unwrap_or_default();
        let wish = strata::Wish { offer, folder: &folder, context, version, state: &state, machine };
        if wish.is_ready() {
            return Ok(());
        }
        strata::make_ready(&setup, &wish, cancel, told).await
    }

    /// Before a start: what a model remembers stands in the settings that the setup makes, and they are tied to where the model
    /// lies and to the engine that was there.
    pub(super) async fn prepare(
        &self,
        model: &Model,
        settings: &Tuning,
        machine: &Machine,
        cancel: &CancellationToken,
        told: super::Told<'_>,
    ) -> Result<()> {
        let (_, offer) = self.of_strata(model.place())?;
        let heard = |word: Word| {
            if let Word::Waits(what) = word {
                told(&format!("Making {} ready. {}", model.title(), what.message));
            }
        };
        self.make_ready(offer, settings.context(&model.facts), machine, cancel, &heard).await
    }

    /// It says that something of it is missing, so the next start looks at everything again.
    pub(super) fn doubt(&self, model: &Model, why: &Failure) {
        if model.runs == Runs::Strata
            && why.message.starts_with(strata::BROKEN)
            && let Ok((_, offer)) = self.of_strata(model.place())
        {
            strata::doubt(&self.folder(), offer);
        }
    }

    /// What can be had for it on this computer, for the page.
    pub(super) fn strata_view(&self, here: &[Model], machine: &Machine) -> Vec<Value> {
        let Some(all) = &self.strata else { return vec![] };
        let one = |o: &Offer| {
            let needs = need(&o.facts(), &Tuning::default(), 0);
            json!({
                "id": o.id, "title": o.title(), "name": o.name, "label": o.label, "about": o.about, "size": o.size(), "licence": o.licence, "page": o.page,
                "place": o.place(), "here": here.iter().any(|m| m.place() == o.place()), "need": needs,
                "fit": o.fit(fit(needs, &seen_by(Runs::Strata, &Tuning::default(), machine)), machine),
            })
        };
        all.for_this(machine).map(one).collect()
    }
}
