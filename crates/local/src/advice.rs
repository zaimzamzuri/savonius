//! Which models suit this computer: the list in config/local-models.toml, seen with what the computer has.

use crate::fit::{Fit, Need, fit, need};
use crate::gguf::{Facts, split_name};
use crate::huggingface::Remote;
use crate::library::id_of;
use crate::machine::{GIB, Machine};
use crate::tuning::Tuning;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

const OWN: &str = include_str!("../../../config/local-models.toml");
/// With a part of it in RAM, a model without experts gets slow from about this size on.
const SMALL: u64 = 5 * GIB;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    pub name: String,
    pub about: String,
    pub repo: String,
    pub revision: String,
    pub licence: String,
    pub files: Vec<Remote>,
    #[serde(default)]
    pub eyes: Option<Remote>,
    #[serde(default)]
    pub helper: Option<Remote>,
    pub facts: Facts,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    model: Vec<Pick>,
    macs: Macs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Macs {
    /// Size of the model that all of them were tried with, in bytes.
    model: f64,
    writes: Vec<(String, f64)>,
}

static LIST: LazyLock<std::result::Result<List, String>> =
    LazyLock::new(|| toml::from_str(OWN).map_err(|e| format!("config/local-models.toml: {e}")));

/// How many bytes of a model the graphics part of a Mac reads in a second. A chip that nobody has measured yet counts as the
/// newest one of its kind.
pub fn pace(chip: &str) -> Option<f64> {
    // "Pro", "Max" or "Ultra".
    let kind = |name: &str| name.split(' ').nth(2).map(str::to_string);
    let macs = &LIST.as_ref().ok()?.macs;
    let known = macs.writes.iter().find(|(name, _)| name == chip);
    let alike = || macs.writes.iter().rev().find(|(name, _)| chip.starts_with("Apple M") && kind(name) == kind(chip));
    known.or_else(alike).map(|(_, writes)| writes * macs.model)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Best {
    /// The best answers that still come at a good speed.
    Overall,
    /// All of it on the card.
    Quick,
}

/// One model, and what it means for this computer.
#[derive(Debug, Clone, Serialize)]
pub struct Advice {
    /// The id it will have once it is here.
    pub id: String,
    #[serde(flatten)]
    pub pick: Pick,
    /// Bytes to download, with everything that helps it.
    pub size: u64,
    pub need: Need,
    pub fit: Fit,
    pub best: Option<Best>,
}

impl Pick {
    pub fn list() -> std::result::Result<Vec<Self>, String> {
        LIST.as_ref().map(|l| l.model.clone()).map_err(String::clone)
    }
    pub fn id(&self) -> String {
        let first = self.files.first().map(|f| f.path.as_str()).unwrap_or_default();
        id_of(split_name(first).map_or(first.trim_end_matches(".gguf"), |(stem, ..)| stem))
    }
}

pub fn advise(picks: Vec<Pick>, machine: &Machine) -> Vec<Advice> {
    let mut out: Vec<Advice> = picks
        .into_iter()
        .map(|pick| {
            // The helper is there for Optimize to try. It does not run with the usual settings.
            let need = need(&pick.facts, &Tuning::default(), pick.eyes.as_ref().map_or(0, |e| e.size));
            let size = pick.files.iter().chain(&pick.eyes).chain(&pick.helper).map(|f| f.size).sum();
            Advice { id: pick.id(), size, need, fit: fit(need, machine), best: None, pick }
        })
        .collect();
    let runs_well = |a: &Advice| match a.fit {
        Fit::Card | Fit::Shared => true,
        // Even the parts of it that work on every word do not fit on the card.
        Fit::Slow => a.pick.facts.weights <= SMALL,
        Fit::Ram => a.need.experts || a.pick.facts.weights <= SMALL,
        Fit::TooLarge => false,
    };
    // Where nothing runs well, the smallest one that runs at all.
    let overall = out.iter().position(runs_well).or_else(|| out.iter().rposition(|a| a.fit != Fit::TooLarge));
    if let Some(at) = overall {
        out[at].best = Some(Best::Overall);
        if let Some(quick) = out.iter_mut().find(|a| a.fit == Fit::Card).filter(|a| a.best.is_none()) {
            quick.best = Some(Best::Quick);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::huggingface::{is_path, is_repo};
    use crate::machine::{Card, Memory};

    fn best(card: u64, ram: u64) -> (Option<String>, Option<String>) {
        let cards = if card == 0 { vec![] } else { vec![Card { memory: card * GIB, ..Default::default() }] };
        let machine = Machine { cards, memory: Memory { total: ram * GIB, free: ram * GIB / 2 }, ..Default::default() };
        let list = advise(Pick::list().unwrap(), &machine);
        let of = |b: Best| list.iter().find(|a| a.best == Some(b)).map(|a| a.pick.name.clone());
        (of(Best::Overall), of(Best::Quick))
    }

    #[test]
    fn every_computer_gets_advice_that_it_can_use() {
        let names = |a: &str, b: &str| (Some(a.to_string()), Some(b.to_string()));
        assert_eq!(
            best(24, 64),
            (Some("Qwen3.8 27B".into()), None),
            "all of it on the card, so it is the quick one too"
        );
        assert_eq!(best(12, 48), names("Qwen4 35B A3B", "Gemma 4 12B"));
        assert_eq!(best(8, 32), names("Qwen4 35B A3B", "Gemma 4 E4B"));
        assert_eq!(best(6, 32).0, best(0, 32).0, "a small card is not worse than none");
        assert_eq!(best(6, 8).0.as_deref(), Some("Gemma 4 E4B"), "not all of it on the card, but it is small");
        assert_eq!(best(0, 32).0.as_deref(), Some("Qwen4 35B A3B"));
        assert_eq!(best(0, 16).0.as_deref(), Some("Gemma 4 E4B"));
        assert_eq!(best(0, 8), (None, None), "nothing fits, and it says so");
    }

    #[test]
    fn a_mac_gets_models_that_are_not_too_large_for_its_chip() {
        // macOS gives two thirds of the memory to the graphics part, and three quarters where there is a lot.
        let best = |chip: &str, ram: u64| {
            let memory = if ram > 36 { ram * GIB / 4 * 3 } else { ram * GIB / 3 * 2 };
            let card = Card { name: chip.into(), memory, shared: true, pace: pace(chip), ..Default::default() };
            let memory = Memory { total: ram * GIB, free: ram * GIB / 2 };
            let list = advise(Pick::list().unwrap(), &Machine { cards: vec![card], memory, ..Default::default() });
            let one = list.into_iter().find(|a| a.best == Some(Best::Overall)).unwrap();
            assert_eq!(one.fit, Fit::Card, "{chip} with {ram} GB: {}", one.pick.name);
            one.pick.name
        };
        // The 4B runs on the M1 with 8 GB that these tests run on.
        assert_eq!(best("Apple M1", 8), "Qwen3.5 4B");
        assert_eq!(best("Apple M1", 16), "Gemma 4 E4B", "the 12B fits, but writes only 7 tokens a second");
        assert_eq!(best("Apple M4", 16), "Gemma 4 12B");
        assert_eq!(best("Apple M4", 24), "Gemma 4 26B A4B");
        assert_eq!(best("Apple M4", 48), "Qwen4 35B A3B", "not the 27B: all of it is read for every token");
        assert_eq!(best("Apple M4 Max", 48), "Qwen3.8 27B");
    }

    #[test]
    fn chips_that_nobody_has_measured_yet() {
        let writes = |chip: &str| pace(chip).map(|bytes| (bytes / 3_822_520_893.0 * 100.0).round() / 100.0);
        assert_eq!((writes("Apple M1"), writes("Apple M1 Pro")), (Some(14.15), Some(35.52)));
        assert_eq!((writes("Apple M9"), writes("Apple M9 Max")), (writes("Apple M6"), writes("Apple M5 Max")));
        assert_eq!((pace("Apple Paravirtual device"), pace("NVIDIA GeForce RTX 5090")), (None, None));
        assert_eq!((pace("Apple M9 Giant"), pace("Intel Arc")), (None, None));
    }

    #[test]
    fn the_list_is_sound() {
        let list = Pick::list().unwrap();
        assert!(list.len() >= 5);
        for p in &list {
            assert!(is_repo(&p.repo) && p.revision.len() == 40, "{}", p.name);
            for f in p.files.iter().chain(&p.eyes).chain(&p.helper) {
                assert!(is_path(&f.path) && f.sha256.len() == 64 && f.size > 1_000_000, "{}: {}", p.name, f.path);
            }
            let files: u64 = p.files.iter().map(|f| f.size).sum();
            assert!(
                p.facts.weights < files && p.facts.weights > files / 100 * 99,
                "{}: weights and files belong together",
                p.name
            );
            assert!(p.facts.experts < p.facts.weights && p.facts.context >= 100_000 && p.facts.tools, "{}", p.name);
            assert!(p.id().contains(':'), "{}", p.id());
        }
        assert_eq!(list[2].id(), "qwen4-35b-a3b:q4_k_m");
    }
}
