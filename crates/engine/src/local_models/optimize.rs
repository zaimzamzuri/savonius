//! Optimize for one model: everything else leaves the memory, settings are tried with the real model one after the other, and
//! the best ones stay.

use super::{LocalModels, Ran, SETTLES, faulty, lock, stopped};
use local::fit::{self, Start};
use local::library::Model;
use local::machine::{MIB, Machine};
use local::program::Runs;
use local::server::Abilities;
use local::size_words;
use local::speed::{self, Work};
use local::tune::{self, About, Goal, Trial, Tried};
use local::tuning::Tuning;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// Another program that keeps the graphics card busier than this, in percent, would spoil every number.
const OTHERS: u32 = 30;

/// The search that is at work.
pub struct Optimizing {
    pub id: String,
    pub title: String,
    pub goal: Goal,
    /// What is being tried right now.
    pub what: String,
    pub tried: Vec<Tried>,
    pub begun: i64,
    pub until: i64,
    cancel: CancellationToken,
}

/// What a try showed besides its speed.
#[derive(Clone)]
struct Seen {
    tuning: Tuning,
    abilities: Abilities,
    loading: f64,
}

type Attempt<'a> = Pin<Box<dyn Future<Output = Result<Trial>> + Send + 'a>>;

impl LocalModels {
    /// Looks for the settings with which a model runs best here. It goes on by itself, and the page shows how it stands.
    pub fn optimize(self: &Arc<Self>, id: &str, goal: Goal) -> Result<()> {
        self.not_now()?;
        let model = self.model(id)?;
        if let Some(problem) = &model.problem {
            return Err(Failure::failed(problem.clone()));
        }
        let why = match model.runs {
            Runs::Llama if self.runner_of(&model) == Runs::Betelgeuse => {
                Some("Let llama.cpp run this model first, under Tuning.")
            }
            Runs::Llama | Runs::Betelgeuse => None,
            Runs::Strata => Some("Strata has none of them: it finds its own for this computer."),
            Runs::Mlx => Some("MLX has none of them: it always uses the whole graphics part of the Mac."),
            Runs::OpenVino => Some("OpenVINO has none of them: it finds its own for this computer."),
        };
        if let Some(why) = why {
            return Err(Failure::refused(format!("Optimize tries out the settings of llama.cpp. {why}")));
        }
        self.engine(Runs::Llama)?;
        let minutes = self.settings.get().local.optimize_minutes;
        let (cancel, begun) = (self.closed.child_token(), self.clock.now());
        {
            let mut s = self.state();
            if s.optimizing.is_some() {
                return Err(Failure::refused("Optimize is already at work."));
            }
            s.problems.remove(id);
            s.optimizing = Some(Optimizing {
                id: id.to_string(),
                title: model.title(),
                goal,
                what: "Making room: other models leave the memory".into(),
                tried: vec![],
                begun,
                until: begun + i64::from(minutes) * 60_000,
                cancel: cancel.clone(),
            });
        }
        self.publish();
        let me = self.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(stopped()),
                out = me.try_out(&model, goal, minutes, &cancel) => out,
            };
            {
                let mut s = me.state();
                s.optimizing = None;
                if let Err(e) = result
                    && e.kind != FailureKind::Cancelled
                {
                    tracing::warn!("Optimize for {}: {}", model.title(), e.message);
                    s.problems.insert(model.id.clone(), format!("Optimize: {}", e.message));
                }
            }
            me.wake(&model.id);
            me.publish();
        });
        Ok(())
    }

    /// Nothing changes then: the model keeps the settings it had.
    pub fn stop_optimizing(&self) {
        if let Some(o) = &self.state().optimizing {
            o.cancel.cancel();
        }
    }

    async fn try_out(
        self: &Arc<Self>,
        model: &Model,
        goal: Goal,
        minutes: u32,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let _gate = self.gate.lock().await;
        self.retire_all().await;
        let machine = self.at_rest().await?;
        let kept = self.kept(model);
        let helper = model.helper_for(&kept.tuning).is_some();
        let about = About { facts: model.facts.clone(), machine: machine.clone(), helper };
        let (work, seen) = (Mutex::new(None), Mutex::new(Vec::new()));
        let free = machine.card_free();
        let attempt = {
            let (work, seen) = (&work, &seen);
            move |tuning: Tuning| -> Attempt<'_> { Box::pin(self.one_try(model, tuning, free, work, seen, cancel)) }
        };
        let told = |what: &str, tried: &[Tried]| {
            if let Some(o) = &mut self.state().optimizing {
                if !what.is_empty() {
                    o.what = what.into();
                }
                o.tried = tried.to_vec();
            }
            self.hub.changed("local");
        };
        let until = Instant::now() + Duration::from_secs(u64::from(minutes) * 60);
        let outcome = tune::optimize(&about, &kept.tuning, goal, until, &attempt, &told, cancel).await?;
        let (before, after) = (&outcome.before.speed, &outcome.after.speed);
        tracing::info!(
            "Optimize for {}: {} tries, reading {:.0} to {:.0}, writing {:.1} to {:.1} tokens a second",
            model.title(),
            outcome.tried.len() + 1,
            before.reading,
            after.reading,
            before.writing,
            after.writing
        );
        let best = outcome.after.tuning.clone();
        let found: Option<Seen> = lock(&seen).iter().rev().find(|s: &&Seen| s.tuning == best).cloned();
        let engine = self.engine(Runs::Llama)?.mark;
        let written = self.keep(model.place(), |k| {
            if let Some(Seen { tuning, abilities, loading }) = found {
                k.abilities = Some(abilities);
                k.ran = Some(Ran { tuning, taken: outcome.after.taken, loading, engine: engine.clone() });
            }
            k.tuned_for = Some(format!("{} | {engine}", machine.mark()));
            k.tuned_at = Some(self.clock.now());
            k.tuning = best;
            k.outcome = Some(outcome);
        });
        written.map_err(faulty)
    }

    /// The computer when nothing else keeps its graphics card busy.
    async fn at_rest(&self) -> Result<Machine> {
        let busy = |m: &Machine| m.cards.iter().filter_map(|c| c.busy).max().unwrap_or(0);
        let machine = self.machine(true).await;
        if busy(&machine) <= OTHERS {
            return Ok(machine);
        }
        // It may only have been a window that was drawn.
        tokio::time::sleep(SETTLES).await;
        let machine = self.machine(true).await;
        match busy(&machine) {
            n if n > OTHERS => Err(Failure::failed(format!(
                "Another program keeps the graphics card busy ({n}%), so the numbers would be wrong. Close games and videos, and then try again."
            ))),
            _ => Ok(machine),
        }
    }

    /// Starts the model with these settings, measures it, and stops it again.
    async fn one_try(
        &self,
        model: &Model,
        tuning: Tuning,
        free: u64,
        work: &Mutex<Option<Work>>,
        seen: &Mutex<Vec<Seen>>,
        cancel: &CancellationToken,
    ) -> Result<Trial> {
        // The memory of the try before has to be free again, or this one would begin with less.
        let begun = Instant::now();
        let machine = loop {
            let machine = self.machine(true).await;
            if machine.card_free() + 300 * MIB >= free || begun.elapsed() > SETTLES * 2 {
                break machine;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        };
        let need = fit::need(&model.facts, &tuning, model.beside(&tuning));
        if let Start::Tight(needs, there) = fit::start(need, &tuning, &machine, false) {
            let why = format!("It would need about {}, and {} are free.", size_words(needs), size_words(there));
            return Err(Failure::failed(why));
        }
        let (running, _) = self.run(model, &tuning, &machine, need, cancel).await?;
        let known = *lock(work);
        let measured = async {
            let work = match known {
                Some(work) => work,
                // The same questions for all tries, so that their numbers can be compared.
                None => speed::work_for(&running, cancel).await?,
            };
            Ok((work, speed::measure(&running, work, cancel).await?))
        };
        let measured: Result<_> = measured.await;
        let taken = running.taken();
        self.redactor.forget(&running.key);
        running.stop().await;
        let (used, (speed, apart)) = measured?;
        *lock(work) = Some(used);
        let (abilities, loading) = (running.abilities.clone(), running.loading);
        lock(seen).push(Seen { tuning: tuning.clone(), abilities, loading });
        Ok(Trial { step: speed.step(), tuning, speed, apart, taken })
    }
}
