//! Betelgeuse, a relative of llama.cpp that was made for some cards by NVIDIA. It reads the same files, so for each model the
//! user decides which of the two runs it, and without a word from them that is llama.cpp.

use crate::program::{Builds, Installed, Runs};
use crate::server::Program;
use crate::tuning::{Start, Tuning};
use std::ffi::OsString;
use tools::Result;

const OWN: &str = include_str!("../../../config/betelgeuse.toml");

/// What it does not know of the options that llama.cpp gets from the app. It has a way of its own to find out how many experts
/// find room on the card.
const UNKNOWN: &str = "--moe-cache-fit";

pub fn own() -> std::result::Result<Builds, String> {
    toml::from_str(OWN).map_err(|e| format!("config/betelgeuse.toml: {e}"))
}

pub fn program(there: Installed) -> Program {
    Program { exe: there.program, runs: Runs::Betelgeuse, ..Default::default() }
}

/// The words behind the name of the program: those for llama.cpp, without the one that it lacks.
pub fn command(tuning: &Tuning, start: &Start) -> Result<Vec<OsString>> {
    let mut out = tuning.command(start)?;
    out.retain(|word| word != UNKNOWN);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::Facts;
    use crate::machine::{Card, GIB, Machine, Maker};
    use std::path::Path;

    #[test]
    fn only_the_cards_it_was_built_for_get_it() {
        let builds = own().unwrap();
        assert!(builds.address.ends_with(&format!("/v{}/", builds.version)));
        let best = |driver: &str, compute: f64| {
            let card = Card {
                maker: Maker::Nvidia,
                memory: 12 * GIB,
                driver: driver.into(),
                compute: Some(compute),
                ..Default::default()
            };
            let machine = Machine { system: "windows-x86_64".into(), cards: vec![card], ..Default::default() };
            builds.fitting(&machine).first().map(|b| b.id.clone())
        };
        assert_eq!(best("621.24", 8.6).as_deref(), Some("cuda-13"));
        assert_eq!(best("580.88", 8.6).as_deref(), Some("cuda-12"));
        assert_eq!([best("472.12", 8.6), best("621.24", 8.9), best("621.24", 7.5)], [None, None, None]);
        for file in builds.builds.iter().flat_map(|b| &b.files) {
            assert!(file.sha256.len() == 64 && file.size > 100_000_000 && file.name.ends_with(".zip"), "{}", file.name);
        }
    }

    #[test]
    fn it_gets_the_command_of_llama_without_what_it_lacks() {
        let facts = Facts { context: 65_536, weights: 20 * GIB, experts: 16 * GIB, ..Default::default() };
        let start = Start {
            id: "m:q4",
            model: Path::new("m.gguf"),
            eyes: None,
            helper: None,
            facts: &facts,
            port: 4_000,
            has_card: true,
            spare: 1_024,
            remember: 2_048,
        };
        let theirs = Tuning::default().command(&start).unwrap();
        let ours = command(&Tuning::default(), &start).unwrap();
        assert!(theirs.iter().any(|w| w == UNKNOWN) && !ours.iter().any(|w| w == UNKNOWN));
        assert_eq!(ours.len() + 1, theirs.len());
    }
}
