//! Optimize: finds the settings with which one model works fastest on this computer. It starts from llama.cpp's own choice,
//! changes one thing at a time, tries it with the real model, and keeps a change only if it helps clearly. What could make
//! answers worse is never tried.

use crate::fetch::stopped;
use crate::fit::usual_spare;
use crate::gguf::Facts;
use crate::machine::Machine;
use crate::server::Taken;
use crate::speed::Speed;
use crate::tuning::{Ahead, Tuning, USUAL_CONTEXT};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::time::Instant;
use tokio_util::sync::CancellationToken;
use tools::{FailureKind, Result};

/// A change has to save at least this share of the time.
const CLEARLY: f64 = 0.05;
/// More memory for the conversation may cost this much of the speed.
const FREE: f64 = 0.05;
const DEAR: f64 = 0.35;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// Fast, and it remembers as much as costs nothing.
    #[default]
    Balanced,
    Fastest,
    /// It remembers as much as it can without becoming much slower.
    Longest,
}

/// What is known before the first try.
#[derive(Debug, Clone, Default)]
pub struct About {
    pub facts: Facts,
    pub machine: Machine,
    /// It has a small model beside it that guesses the next words.
    pub helper: bool,
}

/// One try.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trial {
    pub tuning: Tuning,
    pub speed: Speed,
    /// Seconds for a step of an agent: less is better.
    pub step: f64,
    /// How far two rounds of the same try lay apart, as a share.
    pub apart: f64,
    pub taken: Taken,
}

/// One line for the user.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tried {
    pub what: String,
    /// None if it did not run at all; then `why` says more.
    pub trial: Option<Trial>,
    pub kept: bool,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    pub goal: Goal,
    pub before: Trial,
    pub after: Trial,
    pub tried: Vec<Tried>,
    /// The time was up before everything was tried.
    pub cut: bool,
}

pub type Try<'a> = dyn Fn(Tuning) -> BoxFuture<'a, Result<Trial>> + Send + Sync + 'a;

struct Search<'a, 'f> {
    attempt: &'a Try<'f>,
    told: &'a (dyn Fn(&str, &[Tried]) + Send + Sync),
    until: Instant,
    cancel: &'a CancellationToken,
    best: Trial,
    /// How much two equal tries can differ here.
    noise: f64,
    tried: Vec<Tried>,
    cut: bool,
}

impl Search<'_, '_> {
    /// Tries one change. `worse` is the share of the speed that it may cost; a negative one is what it has to save.
    async fn change(&mut self, what: &str, worse: f64, change: impl FnOnce(&mut Tuning)) -> Result<bool> {
        let mut tuning = self.best.tuning.clone();
        change(&mut tuning);
        if tuning == self.best.tuning {
            return Ok(false);
        }
        if self.cancel.is_cancelled() {
            return Err(stopped());
        }
        if Instant::now() >= self.until {
            self.cut = true;
            return Ok(false);
        }
        (self.told)(what, &self.tried);
        let (trial, why) = match (self.attempt)(tuning).await {
            Ok(trial) => (Some(trial), String::new()),
            Err(e) if e.kind == FailureKind::Cancelled => return Err(e),
            // One that does not fit is an answer too.
            Err(e) => (None, e.message),
        };
        let kept = trial.as_ref().is_some_and(|t| {
            let least = if worse < 0.0 { worse.min(-self.noise) } else { worse };
            t.step.is_finite() && t.step <= self.best.step * (1.0 + least)
        });
        if let Some(trial) = trial.as_ref().filter(|_| kept) {
            self.best = trial.clone();
        }
        self.tried.push(Tried { what: what.into(), trial, kept, why });
        (self.told)("", &self.tried);
        Ok(kept)
    }

    async fn faster(&mut self, what: &str, change: impl FnOnce(&mut Tuning)) -> Result<bool> {
        self.change(what, -CLEARLY, change).await
    }
}

/// The settings to start from. What the user has chosen about files, idle time and additional options stays.
pub fn beginning(own: &Tuning, facts: &Facts, goal: Goal) -> Tuning {
    let context = match goal {
        Goal::Fastest => USUAL_CONTEXT / 2,
        Goal::Balanced | Goal::Longest => USUAL_CONTEXT,
    };
    let out = Tuning {
        context: Some(context),
        helper: own.helper.clone(),
        eyes: own.eyes.clone(),
        eyes_in_ram: own.eyes_in_ram,
        exact: own.exact,
        at_once: own.at_once,
        remember: own.remember,
        idle_minutes: own.idle_minutes,
        extra: own.extra.clone(),
        ..Default::default()
    };
    Tuning { context: Some(out.context(facts)), ..out }
}

/// `told` hears what is tried right now, and everything that was tried before.
pub async fn optimize(
    about: &About,
    own: &Tuning,
    goal: Goal,
    until: Instant,
    attempt: &Try<'_>,
    told: &(dyn Fn(&str, &[Tried]) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<Outcome> {
    let mut start = beginning(own, &about.facts, goal);
    told("Starting with the usual settings", &[]);
    let before = loop {
        match attempt(start.clone()).await {
            Ok(trial) => break trial,
            Err(e) if e.kind == FailureKind::Cancelled => return Err(e),
            // The conversation is the only part that can be made smaller without another file.
            Err(e) => match start.context {
                Some(n) if n > 4_096 => start.context = Some((n / 2).max(4_096)),
                _ => return Err(e),
            },
        }
    };
    let noise = before.apart.clamp(CLEARLY, 0.2);
    let mut s = Search { attempt, told, until, cancel, best: before.clone(), noise, tried: vec![], cut: false };

    // What does not fit on the card is worked out by the processor, and then more things matter.
    let on_card = about.machine.card_memory() > 0 && start.uses_card();
    let shared = on_card && before.taken.layers.is_some_and(|(there, all)| there < all);
    let experts = about.facts.experts > 0;
    // Experts in RAM do not show in the number of layers.
    let in_ram = !on_card || shared || before.taken.ram > about.facts.experts.max(1 << 30) / 2;

    if on_card && in_ram && experts {
        // The lowest share within five in hundred of the fastest one: so llama.cpp's own script chooses.
        if s.faster("The processor helps with half of the experts", |t| t.processor_share = Some(0.5)).await? {
            s.faster("The processor helps with nearly all experts", |t| t.processor_share = Some(0.95)).await?;
        }
    }
    if on_card && in_ram && goal == Goal::Fastest {
        let half = usual_spare(&about.machine) / 2;
        s.faster("Only half as much of the card stays free for other programs", |t| t.card_spare = Some(half)).await?;
    }
    if in_ram {
        let cores = about.machine.processor.fast_cores.max(1);
        let all = about.machine.processor.threads.max(1);
        for (what, threads) in [
            ("Two cores stay free", cores.saturating_sub(2)),
            ("Every thread of the processor works", all),
            ("Half of the cores", cores / 2),
        ] {
            if threads >= 1 && threads != cores && s.faster(what, |t| t.threads = Some(threads)).await? {
                break;
            }
        }
    }
    // With experts beside the card llama.cpp chooses this itself.
    if on_card && !(experts && in_ram) {
        for (what, size) in [("It reads 1,024 tokens at once", 1_024), ("It reads 2,048 tokens at once", 2_048)] {
            if !s.faster(what, |t| t.micro_batch = Some(size)).await? {
                break;
            }
        }
    }

    // Guessing ahead. A helper made for the model comes before the heads inside of it.
    let own_way = match (about.helper, about.facts.predicts) {
        (true, _) => Some((Ahead::Helper, "A small model guesses the next words")),
        (false, true) => Some((Ahead::Own, "The model guesses its own next words")),
        _ => None,
    };
    if let Some((way, what)) = own_way
        && s.faster(what, |t| t.ahead = vec![way]).await?
    {
        s.faster("It guesses more words each time", |t| t.ahead_most = Some(6)).await?;
    }
    s.faster("It guesses words that were said before", |t| t.ahead.push(Ahead::Repeats)).await?;

    if goal != Goal::Fastest {
        let most = u32::try_from(about.facts.context).unwrap_or(u32::MAX);
        let start = s.best.step;
        while let Some(next) = s.best.tuning.context.and_then(|n| n.checked_mul(2)).filter(|n| *n <= most.min(1 << 20))
        {
            // Measured against the speed before the first of these steps, so that small losses do not add up.
            let may = if goal == Goal::Longest { DEAR } else { FREE };
            let left = start * (1.0 + may) / s.best.step - 1.0;
            let what = format!("It remembers {} tokens", grouped(next));
            if !s.change(&what, left.max(0.0), |t| t.context = Some(next)).await? {
                break;
            }
        }
    }
    let Search { best, tried, cut, .. } = s;
    Ok(Outcome { goal, before, after: best, tried, cut })
}

/// 24000 as people write it: 24,000.
pub fn grouped(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Card, GIB, Processor};
    use std::sync::Mutex;
    use std::time::Duration;
    use tools::Failure;

    fn about(experts: u64) -> About {
        About {
            facts: Facts { context: 131_072, layers: 32, weights: 20 * GIB, experts, ..Default::default() },
            machine: Machine {
                cards: vec![Card { memory: 12 * GIB, ..Default::default() }],
                processor: Processor { cores: 8, fast_cores: 8, threads: 16, ..Default::default() },
                ..Default::default()
            },
            helper: false,
        }
    }

    /// A computer whose speed follows a rule that the test knows.
    fn trial(tuning: Tuning, step: f64, layers: (u32, u32)) -> Trial {
        let ram = if layers.0 < layers.1 { 9 * GIB } else { 0 };
        let taken = Taken { card: 11 * GIB, ram, layers: Some(layers), ..Default::default() };
        Trial { tuning, step, apart: 0.02, taken, ..Default::default() }
    }

    async fn run(
        about: About,
        goal: Goal,
        seconds: u64,
        rule: impl Fn(&Tuning) -> Result<(f64, (u32, u32))> + Send + Sync,
    ) -> Result<Outcome> {
        let attempt = |t: Tuning| -> BoxFuture<'_, Result<Trial>> {
            let out = rule(&t).map(|(step, layers)| trial(t, step, layers));
            Box::pin(async move { out })
        };
        let until = Instant::now() + Duration::from_secs(seconds);
        optimize(&about, &Tuning::default(), goal, until, &attempt, &|_, _| {}, &CancellationToken::new()).await
    }

    #[tokio::test]
    async fn only_what_helps_clearly_is_kept() {
        let all = run(about(0), Goal::Balanced, 60, |t| {
            let mut step = 10.0;
            if t.micro_batch == Some(1_024) {
                step *= 0.8;
            }
            // Better, but not more than chance could be.
            if t.micro_batch == Some(2_048) {
                step *= 0.78;
            }
            if t.ahead.contains(&Ahead::Repeats) {
                step *= 0.9;
            }
            // Twice the memory costs nothing, four times much.
            if t.context > Some(65_536) {
                step *= 1.4;
            }
            Ok((step, (33, 33)))
        });
        let out = all.await.unwrap();
        assert_eq!((out.before.step, out.after.step), (10.0, 10.0 * 0.8 * 0.9));
        let best = &out.after.tuning;
        assert_eq!(
            (best.micro_batch, best.ahead.as_slice(), best.context),
            (Some(1_024), &[Ahead::Repeats][..], Some(65_536))
        );
        assert_eq!((best.threads, best.exact), (None, None), "all of it is on the card, so threads were not tried");
        assert!(!out.cut && out.tried.iter().filter(|t| t.kept).count() == 3, "{:?}", out.tried);
    }

    #[tokio::test]
    async fn a_model_between_card_and_ram() {
        let tried = Mutex::new(vec![]);
        let out = run(about(16 * GIB), Goal::Longest, 60, |t| {
            tried.lock().unwrap().push(t.clone());
            let share = t.processor_share.unwrap_or(0.0);
            let slow = if t.threads == Some(6) { 0.7 } else { 1.0 };
            Ok(((20.0 - share as f64 * 8.0) * slow * (1.0 + f64::from(t.context.unwrap()) / 1e6), (20, 33)))
        });
        let best = out.await.unwrap().after.tuning;
        assert_eq!((best.processor_share, best.threads), (Some(0.95), Some(6)));
        assert_eq!(best.context, Some(131_072), "as long as the model was made for");
        assert!(tried.lock().unwrap().iter().all(|t| t.micro_batch.is_none()), "llama.cpp chooses that itself here");
    }

    #[tokio::test]
    async fn too_little_memory_and_too_little_time() {
        let out = run(about(0), Goal::Balanced, 60, |t| {
            if t.context > Some(8_192) { Err(Failure::failed("not enough memory")) } else { Ok((5.0, (33, 33))) }
        });
        let out = out.await.unwrap();
        assert_eq!(out.after.tuning.context, Some(8_192));
        assert!(out.tried.last().unwrap().why.contains("not enough"), "it says why it cannot remember more");

        let never = run(about(0), Goal::Balanced, 60, |_| Err(Failure::failed("the file is damaged"))).await;
        assert!(never.unwrap_err().message.contains("damaged"));
        let short = run(about(0), Goal::Balanced, 0, |_| Ok((5.0, (33, 33)))).await.unwrap();
        assert!(short.cut && short.tried.is_empty());
        assert_eq!(short.before, short.after);
    }

    #[tokio::test]
    async fn stop_is_heard() {
        let end = run(about(0), Goal::Balanced, 60, |t| {
            if t.micro_batch.is_some() { Err(stopped()) } else { Ok((5.0, (33, 33))) }
        });
        assert_eq!(end.await.unwrap_err().kind, FailureKind::Cancelled);
        assert_eq!(grouped(1_048_576), "1,048,576");
        assert_eq!(grouped(512), "512");
    }

    #[test]
    fn what_the_user_chose_stays() {
        let own = Tuning {
            extra: "--top-k 5".into(),
            exact: Some(crate::tuning::Exact::Q8),
            threads: Some(3),
            ..Default::default()
        };
        let start = beginning(&own, &Facts { context: 8_192, ..Default::default() }, Goal::Fastest);
        assert_eq!((start.extra.as_str(), start.exact, start.context), ("--top-k 5", own.exact, Some(8_192)));
        assert_eq!(start.threads, None, "this is what is looked for");
    }
}
