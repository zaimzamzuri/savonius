//! Whether a model fits on this computer, and whether it fits beside the ones that already run. Before a model has run once
//! this is an estimate from what its file says. Later the sizes are known that llama.cpp has really taken.

use crate::gguf::Facts;
use crate::machine::{GIB, Machine};
use crate::server::Taken;
use crate::tuning::{Tuning, USUAL_SPARE};
use serde::{Deserialize, Serialize};

/// What Windows and other programs keep: at least so much RAM, or a quarter of it.
const KEPT: u64 = 4 * GIB;
/// A Mac makes do with less: one with 8 GB and no window open used 2.8 GB on 2026-12-26.
const KEPT_ON_A_MAC: u64 = 3 * GIB;
/// The same for a card: the screen and open windows need some of it.
const SCREEN: u64 = GIB + GIB / 5;
/// Free RAM that is left when a model is started. A Mac also packs what nobody uses, so half of that is enough there.
const TIGHT: u64 = GIB;
/// Fewer tokens in a second are slow to work with.
const LEAST: f64 = 10.0;
/// So much of a model may lie in RAM beside the card. It is read for every single token, and RAM that gives 25 GB in a second
/// leaves ten of them. Two bars of the slowest DDR4 give 34 on paper.
const ASIDE: u64 = 2 * GIB + GIB / 2;

/// With less memory for a conversation than this, a question with tools has no room.
const LEAST_TALK: u32 = 4_096;

/// An allowance for what llama.cpp needs while it works, on top of weights and conversation.
fn work(weights: u64) -> u64 {
    GIB / 2 + weights / 50
}

/// In bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    pub all: u64,
    /// The part that should be on the card: everything but the experts, which work from RAM as well.
    pub core: u64,
    /// Whether it has experts at all. Without them a model that is only half on the card is slow.
    pub experts: bool,
    /// What is read again for every single token: all of its weights, or those beside the experts.
    pub read: u64,
}

/// `beside` is the size of the files that help it.
pub fn need(facts: &Facts, tuning: &Tuning, beside: u64) -> Need {
    let states = facts.carried.saturating_mul(tuning.answers());
    let talk = tuning.exactly(facts.memory(tuning.context(facts).into())).saturating_add(states);
    let all = facts.resident() + talk + beside + work(facts.resident());
    let experts = facts.experts.min(facts.resident());
    Need { all, core: all - experts, experts: facts.experts > 0, read: facts.resident() - experts }
}

/// A guess for a model that is still elsewhere, where only the size of its files is known.
pub fn rough(files: u64) -> Need {
    let all = files + GIB + GIB / 2 + work(files);
    Need { all, core: all, experts: false, read: files }
}

/// The same with the sizes that were really taken the last time. `files`: bytes that are in memory in any case.
/// Copies of experts on the card only fill what is free there, so nobody needs them.
pub fn known(taken: Taken, files: u64, estimate: Need) -> Need {
    let all = (taken.card + taken.ram + taken.eyes).saturating_sub(taken.copies);
    if all == 0 {
        return estimate;
    }
    let all = all.max(files);
    Need { all, core: estimate.core.min(all), ..estimate }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// All of it on the graphics card: fast.
    Card,
    /// Card and RAM together, and it is made for that. Or only a small part of it is in RAM.
    Shared,
    /// Card and RAM together, but the part in RAM makes it slow. Or a Mac's memory does not read such a large one fast enough.
    Slow,
    /// RAM alone.
    Ram,
    TooLarge,
}

/// In MB: what stays free on the card if nobody says otherwise. What a Mac gives to its graphics part leaves enough for all
/// other programs already.
pub fn usual_spare(machine: &Machine) -> u32 {
    if machine.shares() { USUAL_SPARE / 2 } else { USUAL_SPARE }
}

/// For a program that has no Optimize: a conversation remembers the usual amount, or half of it, and half again, until the
/// model has room. What the user has chosen stays.
pub fn with_room(facts: &Facts, tuning: &Tuning, has_room: impl Fn(Need) -> bool) -> Tuning {
    let mut out = tuning.clone();
    if tuning.context.is_none() {
        let mut talk = tuning.context(facts);
        while talk / 2 >= LEAST_TALK && !has_room(need(facts, &out, 0)) {
            talk /= 2;
            out.context = Some(talk);
        }
    }
    out
}

/// What this computer has for models if nothing else runs: on the card, and in RAM beside it.
fn room(machine: &Machine) -> (u64, u64) {
    let (quarter, spare) = (machine.memory.total / 4, u64::from(usual_spare(machine)) << 20);
    if machine.shares() {
        // One memory for both, so it does not count twice.
        let all = machine.memory.total.saturating_sub(KEPT_ON_A_MAC.max(quarter));
        let card = machine.card_memory().saturating_sub(spare).min(all);
        (card, all - card)
    } else {
        (machine.card_memory().saturating_sub(SCREEN + spare), machine.memory.total.saturating_sub(KEPT.max(quarter)))
    }
}

/// Whether all of it finds room in one place: on the card, or in RAM where there is none.
pub fn holds(need: Need, machine: &Machine) -> bool {
    let (card, ram) = room(machine);
    need.all <= if card > 0 { card } else { ram }
}

/// What this computer could hold if nothing else ran.
pub fn fit(need: Need, machine: &Machine) -> Fit {
    let (card, ram) = room(machine);
    let fast = machine.pace().is_none_or(|pace| pace >= need.read as f64 * LEAST);
    // One part in twenty may land in RAM without much harm.
    if card > 0 && need.all / 20 * 19 <= card && fast {
        Fit::Card
    } else if need.all > card + ram {
        Fit::TooLarge
    } else if card == 0 {
        Fit::Ram
    } else if need.core <= card + if machine.shares() { 0 } else { ASIDE } && (need.experts || !machine.shares()) {
        Fit::Shared
    } else {
        Fit::Slow
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Go,
    /// A model that has nothing to do has to make room first.
    MakeRoom,
    /// Even alone it finds too little free memory. In bytes: what it needs, what is free.
    Tight(u64, u64),
}

/// Whether a model can be started right now. `others` says whether other models of this app are in memory.
pub fn start(need: Need, tuning: &Tuning, machine: &Machine, others: bool) -> Start {
    let spare = u64::from(tuning.card_spare.unwrap_or(usual_spare(machine))) << 20;
    let (card, free) = if tuning.uses_card() {
        (machine.card_memory().saturating_sub(spare), machine.card_free().saturating_sub(spare))
    } else {
        (0, 0)
    };
    let together = match machine.shares() {
        true => (machine.memory.free + machine.packs).saturating_sub(TIGHT / 2),
        false => free + machine.memory.free.saturating_sub(TIGHT),
    };
    // What it should have of the card: everything if that is possible at all, or else as much as there is.
    let wants = if need.all <= card { need.all } else { need.core.min(card / 10 * 9) };
    if need.all > together {
        return if others { Start::MakeRoom } else { Start::Tight(need.all, together) };
    }
    if others && free < wants { Start::MakeRoom } else { Start::Go }
}

/// MB of RAM for what is kept of conversations: a quarter of what is left beside the model, and never more than the 8 GB that
/// llama.cpp takes by itself.
pub fn remember(need: Need, machine: &Machine, on_card: bool) -> u32 {
    let card = if on_card && !machine.shares() { machine.card_free() } else { 0 };
    let left = machine.memory.free.saturating_sub(need.all.saturating_sub(card)).saturating_sub(TIGHT);
    ((left / 4) >> 20).min(8_192) as u32 / 256 * 256
}

/// The same for a program that keeps conversations beside the model on the card: a quarter of what is left there.
pub fn remember_on_card(need: Need, machine: &Machine) -> u32 {
    let left = machine.card_free().saturating_sub(need.all).saturating_sub(u64::from(usual_spare(machine)) << 20);
    ((left / 4) >> 20).min(8_192) as u32 / 256 * 256
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Card, Memory};
    use crate::tuning::Exact;

    fn machine(card: u64, card_free: u64, ram: u64, ram_free: u64) -> Machine {
        let cards = if card == 0 {
            vec![]
        } else {
            vec![Card { memory: card * GIB, free: Some(card_free * GIB), ..Default::default() }]
        };
        Machine { cards, memory: Memory { total: ram * GIB, free: ram_free * GIB }, ..Default::default() }
    }

    fn sizes(all: u64, core: u64) -> Need {
        Need { all: all * GIB, core: core * GIB, experts: core < all, read: core * GIB }
    }

    /// `card`: what its graphics part may use. `pace`: how many GB of a model it reads in a second.
    fn mac(ram: u64, free: u64, card: u64, pace: f64) -> Machine {
        let mut out = machine(card, card, ram, free);
        out.cards[0].shared = true;
        out.cards[0].pace = Some(pace * GIB as f64);
        out
    }

    #[test]
    fn where_a_model_goes() {
        let gaming = machine(12, 9, 48, 20);
        assert_eq!(fit(sizes(8, 8), &gaming), Fit::Card);
        assert_eq!(fit(sizes(24, 6), &gaming), Fit::Shared);
        assert_eq!([12, 13].map(|n| fit(sizes(n, n), &gaming)), [Fit::Shared, Fit::Slow], "2.2 GB in RAM, or 3.2");
        assert_eq!([12, 13].map(|core| fit(sizes(24, core), &gaming)), [Fit::Shared, Fit::Slow]);
        assert_eq!(fit(sizes(20, 20), &gaming), Fit::Slow);
        assert_eq!([6, 7].map(|n| fit(sizes(n, n), &machine(6, 5, 16, 9))), [Fit::Shared, Fit::Slow]);
        assert_eq!(fit(sizes(70, 6), &gaming), Fit::TooLarge);
        let office = machine(0, 0, 16, 9);
        assert_eq!(fit(sizes(6, 6), &office), Fit::Ram);
        assert_eq!(fit(sizes(13, 13), &office), Fit::TooLarge, "Windows needs some of it");
    }

    #[test]
    fn a_mac_has_one_memory_for_everything() {
        let air = mac(16, 10, 11, 100.0);
        assert_eq!(fit(sizes(10, 10), &air), Fit::Card);
        assert_eq!(
            fit(sizes(12, 12), &air),
            Fit::Slow,
            "the graphics part may use 10.5 GB, and the rest is for the processor"
        );
        assert_eq!(fit(sizes(12, 5), &air), Fit::Shared);
        assert_eq!(fit(sizes(13, 13), &air), Fit::TooLarge, "11 and 12 GB are not 23");
        assert_eq!(fit(sizes(5, 5), &mac(8, 5, 5, 100.0)), Fit::Slow);
        assert_eq!(fit(sizes(6, 6), &mac(8, 5, 5, 100.0)), Fit::TooLarge);
        assert_eq!(
            fit(sizes(6, 6), &mac(8, 5, 8, 100.0)),
            Fit::TooLarge,
            "its owner gave everything to the graphics part"
        );
        assert_eq!(
            fit(sizes(11, 11), &mac(16, 10, 11, 110.0)),
            Fit::Card,
            "half a GB stays free there, not a whole one"
        );
        // The memory of the smaller chips is slower, and all of a model is read for every token.
        assert_eq!(fit(sizes(10, 10), &mac(16, 10, 11, 99.0)), Fit::Slow);
        assert_eq!(fit(sizes(10, 5), &mac(16, 10, 11, 50.0)), Fit::Card, "only some experts are read each time");
        let unknown = Machine { cards: vec![Card { pace: None, ..air.cards[0].clone() }], ..air.clone() };
        assert_eq!(fit(sizes(10, 10), &unknown), Fit::Card);

        let usual = Tuning::default();
        assert_eq!(start(sizes(9, 9), &usual, &air, false), Start::Go, "half a GB is left");
        assert_eq!(start(sizes(10, 10), &usual, &air, false), Start::Tight(10 * GIB, 9 * GIB + GIB / 2));
        let packs = Machine { packs: GIB, ..air.clone() };
        assert_eq!(start(sizes(10, 10), &usual, &packs, false), Start::Go, "macOS packs what nobody uses");
        // Beside another model of ours: there is memory, but the graphics part has only 3 GB left of what it may use.
        let mut beside = air.clone();
        beside.cards[0].free = Some(3 * GIB);
        assert_eq!(start(sizes(4, 4), &usual, &beside, true), Start::MakeRoom);
        assert_eq!(start(sizes(2, 2), &usual, &beside, true), Start::Go);
        assert_eq!(
            remember(sizes(5, 5), &air, true),
            1_024,
            "a quarter of the 4 GB that are left, and no card beside it"
        );
    }

    #[test]
    fn beside_the_others_or_after_them() {
        let usual = Tuning::default();
        let now = machine(12, 9, 48, 20);
        assert_eq!(start(sizes(7, 7), &usual, &now, true), Start::Go);
        let busy = machine(12, 4, 48, 20);
        assert_eq!(start(sizes(7, 7), &usual, &busy, true), Start::MakeRoom);
        assert_eq!(
            start(sizes(7, 7), &usual, &busy, false),
            Start::Go,
            "another program holds the card: a part goes to RAM"
        );
        assert_eq!(start(sizes(20, 3), &usual, &busy, true), Start::Go, "with experts 3 GB on the card are enough");
        assert_eq!(start(sizes(40, 3), &usual, &busy, true), Start::MakeRoom);
        assert_eq!(start(sizes(40, 3), &usual, &busy, false), Start::Tight(40 * GIB, 22 * GIB));
        let ram = Tuning { card_layers: Some(0), ..Default::default() };
        assert_eq!(start(sizes(7, 7), &ram, &busy, true), Start::Go, "it does not want the card");
    }

    #[test]
    fn estimates_and_real_sizes() {
        let facts = Facts {
            weights: 10 * GIB,
            experts: 6 * GIB,
            lazy: GIB,
            per_token: 1 << 15,
            context: 1 << 20,
            ..Default::default()
        };
        let out = need(&facts, &Tuning::default(), 0);
        assert_eq!(out.all, 9 * GIB + GIB + work(9 * GIB), "32,768 tokens of 32 KB are 1 GB");
        assert_eq!((out.core, out.read), (out.all - 6 * GIB, 3 * GIB));
        let half = need(&facts, &Tuning { exact: Some(Exact::Q8), ..Default::default() }, 0);
        assert_eq!(out.all - half.all, GIB / 2);
        let states = Facts { carried: GIB, ..facts };
        let two = |exact| need(&states, &Tuning { exact, at_once: Some(2), ..Default::default() }, 0).all;
        assert_eq!((two(None) - out.all, two(Some(Exact::Q8)) - half.all), (2 * GIB, 2 * GIB), "one for each answer");
        let taken = Taken { card: 5 * GIB, ram: 4 * GIB, eyes: GIB, ..Default::default() };
        assert_eq!(known(taken, 9 * GIB, out).all, 10 * GIB);
        let copied = Taken { card: 8 * GIB, copies: 3 * GIB, ..taken };
        assert_eq!(known(copied, 9 * GIB, out).all, 10 * GIB, "what is there twice is needed once");
        assert_eq!(
            known(Taken { card: GIB, ..Default::default() }, 9 * GIB, out).all,
            9 * GIB,
            "not less than its files"
        );
        assert_eq!(known(Taken::default(), 9 * GIB, out), out);
    }

    #[test]
    fn ram_for_earlier_conversations() {
        assert_eq!(remember(sizes(7, 7), &machine(12, 9, 48, 21), true), 5_120);
        assert_eq!(remember(sizes(7, 7), &machine(12, 9, 128, 100), true), 8_192);
        assert_eq!(remember(sizes(20, 20), &machine(0, 0, 32, 20), false), 0);
    }
}
