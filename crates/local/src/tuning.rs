//! How a model runs, and the command line that comes out of it. What stands on "None" llama.cpp decides itself, from what
//! is free on the card at that moment.

use crate::gguf::Facts;
use crate::huggingface::guesses_blocks;
use crate::program::Runs;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::Path;
use tools::{Failure, Result};

/// Enough for a longer piece of work, and still small beside the weights of most models.
pub const USUAL_CONTEXT: u32 = 32_768;
/// In MB. What llama.cpp itself leaves free on a card.
pub const USUAL_SPARE: u32 = 1_024;
/// Models that carry a state along, or look back only so far, cannot go back to every word. For them llama.cpp keeps places to
/// go on from: 32 if nobody says otherwise, without looking how much RAM that takes. With some models it is 10 GB.
const PLACES: (u64, u64) = (4, 32);

/// Where the experts of a model are that is made of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Experts {
    /// All on the card if they fit. Otherwise in RAM, with the ones that are used most on the card as well.
    #[default]
    Auto,
    /// In RAM only. Slower, and the card has room for other things.
    Ram,
    /// Like the rest of the model: layer by layer, as many as fit.
    Layers,
}

/// Ways to guess the next words, which are then only checked. The answer stays the same, it only comes faster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ahead {
    /// From what was said before: good when code is written again with small changes.
    Repeats,
    /// With a part of the model made for it.
    Own,
    /// With a small model beside it.
    Helper,
}

/// How exactly the conversation is kept in memory. Less exact is smaller, and answers can get worse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exact {
    F16,
    Q8,
    Q4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Load {
    /// The file is mapped: quick to start, and other programs can push it out of the memory.
    Map,
    /// It is read into memory once.
    Read,
    /// It is read and Windows must not move it out.
    Lock,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tuning {
    /// How much it remembers, in tokens.
    pub context: Option<u32>,
    /// Layers on the graphics card. 0: it runs without the card.
    pub card_layers: Option<u32>,
    /// What stays free on the card, in MB.
    pub card_spare: Option<u32>,
    pub experts: Experts,
    /// Which share of the experts that are not on the card the processor works out itself, from 0 to 1.
    pub processor_share: Option<f32>,
    pub threads: Option<u32>,
    pub reading_threads: Option<u32>,
    /// How many tokens are read in one go: all together, and at once on the card.
    pub batch: Option<u32>,
    pub micro_batch: Option<u32>,
    pub ahead: Vec<Ahead>,
    /// How many words are guessed at most.
    pub ahead_most: Option<u32>,
    /// Which of its files help it. None: the smallest one. An empty text: none.
    pub helper: Option<String>,
    pub eyes: Option<String>,
    /// Pictures are read by the processor, and the card has more room.
    pub eyes_in_ram: bool,
    pub exact: Option<Exact>,
    /// Answers at the same time. They share the memory for the conversation.
    pub at_once: Option<u32>,
    /// RAM for what is kept of conversations, in MB, so that going on with one of them is quick.
    pub remember: Option<u32>,
    pub load: Option<Load>,
    /// Minutes without work until it leaves the memory. None: what the settings say. 0: never.
    pub idle_minutes: Option<u32>,
    /// More options of llama-server, as they stand in its documentation.
    pub extra: String,
    /// The program that runs it, if the user wants another one than llama.cpp for its file. Older versions of the app on their
    /// other computers do not know this, so it is only written down where somebody has chosen it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<Runs>,
}

/// Everything about one start that is not a matter of taste.
pub struct Start<'a> {
    pub id: &'a str,
    pub model: &'a Path,
    pub eyes: Option<&'a Path>,
    pub helper: Option<&'a Path>,
    pub facts: &'a Facts,
    pub port: u16,
    pub has_card: bool,
    /// MB that stay free on the card, and MB of RAM for what is kept of conversations, if the settings say nothing about it.
    pub spare: u32,
    pub remember: u32,
}

impl Tuning {
    /// Never more than the model was made for.
    pub fn context(&self, facts: &Facts) -> u32 {
        let most = u32::try_from(facts.context).ok().filter(|n| *n > 0).unwrap_or(u32::MAX);
        self.context.unwrap_or(USUAL_CONTEXT).clamp(1, most).max(512)
    }

    /// Whether anything of it goes on the card.
    pub fn uses_card(&self) -> bool {
        self.card_layers != Some(0)
    }

    /// So many answers at the same time.
    pub fn answers(&self) -> u64 {
        self.at_once.unwrap_or(1).into()
    }

    /// What is left of so many bytes of a conversation when it is kept less exactly.
    pub fn exactly(&self, bytes: u64) -> u64 {
        match self.exact {
            Some(Exact::Q8) => bytes / 2,
            Some(Exact::Q4) => bytes / 4,
            _ => bytes,
        }
    }

    /// MB for conversations it had before, and how many places it keeps in each that is going on. They share the RAM there is
    /// for that. None: the model can go back to every word.
    fn kept(&self, start: &Start) -> (u64, Option<u64>) {
        let (all, facts) = (u64::from(self.remember.unwrap_or(start.remember)) << 20, start.facts);
        let near = facts.per_token_in_window.saturating_mul(facts.window.min(self.context(facts).into()));
        let place = facts.carried.saturating_add(self.exactly(near)).saturating_mul(self.answers());
        if place == 0 {
            return (all >> 20, None);
        }
        let places = (all / 2 / place).clamp(PLACES.0, PLACES.1);
        (all.saturating_sub(place.saturating_mul(places)) >> 20, Some(places))
    }

    pub fn check(&self) -> Result<()> {
        let within = |what: &str, value: Option<u32>, least: u32, most: u32| match value {
            Some(n) if !(least..=most).contains(&n) => {
                Err(Failure::invalid(format!("{what} has to be between {least} and {most}.")))
            }
            _ => Ok(()),
        };
        within("The memory of the conversation", self.context, 512, 16 << 20)?;
        within("The number of layers on the card", self.card_layers, 0, 10_000)?;
        within("What stays free on the card", self.card_spare, 0, 1 << 20)?;
        within("The number of threads", self.threads, 1, 1_024)?;
        within("The number of threads for reading", self.reading_threads, 1, 1_024)?;
        within("The batch", self.batch, 1, 1 << 20)?;
        within("The micro batch", self.micro_batch, 1, 1 << 20)?;
        within("The number of words guessed ahead", self.ahead_most, 1, 512)?;
        within("The number of answers at the same time", self.at_once, 1, 64)?;
        within("The RAM for chats", self.remember, 0, 1 << 24)?;
        if self.processor_share.is_some_and(|s| !(0.0..=1.0).contains(&s)) {
            return Err(Failure::invalid("The share of the processor has to be between 0 and 1."));
        }
        words(&self.extra).map(|_| ())
    }

    /// The command line for llama-server.
    pub fn command(&self, start: &Start) -> Result<Vec<OsString>> {
        self.check()?;
        let mut out: Vec<OsString> = Vec::new();
        let mut add = |parts: &[&str]| out.extend(parts.iter().map(OsString::from));
        // Only this computer reaches it, only with the key that it gets in its environment, and it loads nothing by itself.
        add(&["--host", "127.0.0.1", "--port", &start.port.to_string(), "--alias", start.id]);
        add(&["--no-ui", "--no-slots", "--offline", "--cors-origins", "localhost"]);
        // From this level on the log says where the parts of the model went. The next one would hold what people write.
        add(&["--log-colors", "off", "--no-log-prefix", "--log-verbosity", "4"]);
        add(&["--ctx-size", &self.context(start.facts).to_string()]);
        add(&["--parallel", &self.answers().to_string()]);
        let (earlier, places) = self.kept(start);
        add(&["--cache-ram", &earlier.to_string()]);
        if let Some(n) = places {
            add(&["--ctx-checkpoints", &n.to_string()]);
        }

        let experts = start.facts.experts > 0;
        if !start.has_card || self.card_layers == Some(0) {
            add(&["--gpu-layers", "0"]);
        } else {
            add(&["--fit", "on", "--fit-target", &self.card_spare.unwrap_or(start.spare).to_string()]);
            if let Some(n) = self.card_layers {
                add(&["--gpu-layers", &n.to_string()]);
            }
            match self.experts {
                Experts::Auto if experts && self.card_layers.is_none() => add(&["--moe-cache-fit"]),
                Experts::Ram if experts => add(&["--cpu-moe"]),
                _ => {}
            }
            if let Some(share) = self.processor_share.filter(|_| experts) {
                add(&["--moe-cache-cpu-share", &format!("{share:.2}")]);
            }
        }
        for (name, value) in [
            ("--threads", self.threads),
            ("--threads-batch", self.reading_threads),
            ("--batch-size", self.batch),
            ("--ubatch-size", self.micro_batch),
        ] {
            if let Some(n) = value {
                add(&[name, &n.to_string()]);
            }
        }
        if let Some(exact) = self.exact {
            let kind = match exact {
                Exact::F16 => "f16",
                Exact::Q8 => "q8_0",
                Exact::Q4 => "q4_0",
            };
            add(&["--cache-type-k", kind, "--cache-type-v", kind]);
        }
        if let Some(load) = self.load {
            let mode = match load {
                Load::Map => "mmap",
                Load::Read => "none",
                Load::Lock => "mlock",
            };
            add(&["--load-mode", mode]);
        }
        let mut kinds = Vec::new();
        let helper = start.helper.filter(|_| self.ahead.contains(&Ahead::Helper));
        if self.ahead.contains(&Ahead::Repeats) {
            kinds.push("ngram-mod");
            // The values llama.cpp uses for --spec-default.
            add(&["--spec-ngram-mod-n-match", "24", "--spec-ngram-mod-n-min", "48", "--spec-ngram-mod-n-max", "64"]);
        }
        match helper.map(kind_of_helper) {
            Some(Some(kind)) => kinds.push(kind),
            Some(None) => kinds.clear(),
            None if self.ahead.contains(&Ahead::Own) && start.facts.predicts => kinds.push("draft-mtp"),
            None => {}
        }
        if !kinds.is_empty() {
            add(&["--spec-type", &kinds.join(",")]);
        }
        if let Some(n) = self.ahead_most {
            add(&["--spec-draft-n-max", &n.to_string()]);
        }
        if start.eyes.is_some() && self.eyes_in_ram {
            add(&["--no-mmproj-offload"]);
        }
        out.push("--model".into());
        out.push(start.model.into());
        if let Some(eyes) = start.eyes {
            out.push("--mmproj".into());
            out.push(eyes.into());
        }
        if let Some(helper) = helper {
            out.push("--spec-draft-model".into());
            out.push(helper.into());
        }
        out.extend(words(&self.extra)?.into_iter().map(OsString::from));
        Ok(out)
    }
}

/// The names of the files say what kind they are. Of the others llama.cpp finds it out itself, but only if nothing else is
/// asked for, so without a kind the repeats are left out.
fn kind_of_helper(file: &Path) -> Option<&'static str> {
    let name = file.file_name()?.to_string_lossy().to_ascii_lowercase();
    if name.starts_with("mtp-") {
        Some("draft-mtp")
    } else if name.contains("eagle3") {
        Some("draft-eagle3")
    } else if guesses_blocks(&name) {
        Some("draft-dflash")
    } else {
        None
    }
}

/// Options that would open the server to others, give it things to do that nobody approved, or take away from the app what it
/// has to know. Names that end in * stand for all that begin so.
const CLOSED: [&str; 38] = [
    "host",
    "port",
    "reuse-port",
    "path",
    "alias",
    "a",
    "api-*",
    "ssl-*",
    "cors-*",
    "props",
    "rpc",
    "service-sock",
    "tools*",
    "allow-unauthenticated-tools",
    "mcp-*",
    "agent",
    "ag",
    "ui*",
    "webui*",
    "connect*",
    "slot-save-path",
    "cache-disk*",
    "cdisk",
    "kv-offload-dir",
    "media-*",
    "video-ffmpeg-dir",
    "models-*",
    "model*",
    "m",
    "mmproj-url",
    "mmu",
    "hf*",
    "log-*",
    "verbosity",
    "lv",
    "verbose",
    "v",
    "spec-draft-hf",
];

/// The user's own options, one by one. Quotes hold words together.
pub fn words(text: &str) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let (mut word, mut open, mut quote) = (String::new(), false, None);
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => (quote, open) = (Some(c), true),
            (None, c) if c.is_whitespace() => {
                if open {
                    out.push(std::mem::take(&mut word));
                }
                open = false;
            }
            (None, c) => {
                word.push(c);
                open = true;
            }
        }
    }
    if quote.is_some() {
        return Err(Failure::invalid("A quote in the additional options is not closed."));
    }
    if open {
        out.push(word);
    }
    for word in &out {
        let Some(name) = word.strip_prefix('-').filter(|n| !n.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
        else {
            continue;
        };
        let name = name.trim_start_matches('-').to_ascii_lowercase();
        let name = name.strip_prefix("no-").unwrap_or(&name);
        let closed = CLOSED.iter().any(|c| match c.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == *c,
        });
        if closed {
            return Err(Failure::refused(format!(
                "The app sets {word} itself. Take it out of the additional options."
            )));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(tuning: &Tuning, facts: &Facts, has_card: bool, helper: Option<&str>) -> String {
        let start = Start {
            id: "m:q4",
            model: Path::new("m.gguf"),
            eyes: Some(Path::new("mmproj-m.gguf")),
            helper: helper.map(Path::new),
            facts,
            port: 4_000,
            has_card,
            spare: USUAL_SPARE,
            remember: 2_048,
        };
        let words = tuning.command(&start).unwrap();
        words.iter().map(|w| w.to_string_lossy()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_usual_start() {
        let facts = Facts { context: 262_144, ..Default::default() };
        let usual = line(&Tuning::default(), &facts, true, Some("mtp-m.gguf"));
        assert_eq!(
            usual,
            "--host 127.0.0.1 --port 4000 --alias m:q4 --no-ui --no-slots --offline --cors-origins localhost --log-colors off \
             --no-log-prefix --log-verbosity 4 --ctx-size 32768 --parallel 1 --cache-ram 2048 --fit on --fit-target 1024 --model m.gguf --mmproj mmproj-m.gguf"
        );
        let small = Facts { context: 8_192, experts: 5, ..Default::default() };
        let line = line(&Tuning::default(), &small, true, None);
        assert!(line.contains("--ctx-size 8192 ") && line.contains(" --moe-cache-fit "), "{line}");
    }

    #[test]
    fn places_to_go_on_from_take_no_more_ram_than_there_is_for_them() {
        let kept = |facts: &Facts, tuning: Tuning| {
            let line = line(&tuning, facts, true, None);
            let after = |name: &str| line.split_once(name).map(|(_, rest)| rest.split(' ').next().unwrap().to_string());
            (after("--cache-ram ").unwrap(), after("--ctx-checkpoints ").unwrap_or_default())
        };
        let with = |mb: u32| Tuning { remember: Some(mb), ..Default::default() };
        let said = |earlier: &str, places: &str| (earlier.to_string(), places.to_string());
        // Qwen3.5 9B, and Gemma 4 12B, of which one place is 320 MB.
        let states = Facts { carried: 24 * 2_195_456, ..Default::default() };
        let windows = Facts { per_token_in_window: 327_680, window: 1_024, ..Default::default() };
        assert_eq!(kept(&states, with(8_192)), said("6584", "32"), "never more than llama.cpp itself");
        assert_eq!(kept(&states, with(1_024)), said("521", "10"));
        assert_eq!(kept(&windows, with(8_192)), said("4352", "12"), "32 of them would be 10 GB");
        assert_eq!(kept(&windows, with(1_024)), said("0", "4"), "without any it would read everything anew");
        assert_eq!(kept(&windows, Tuning { exact: Some(Exact::Q8), ..with(8_192) }), said("4192", "25"));
        assert_eq!(kept(&windows, Tuning { at_once: Some(2), ..with(8_192) }), said("4352", "6"));
        assert_eq!(
            kept(&windows, Tuning { context: Some(512), ..with(8_192) }),
            said("4192", "25"),
            "no more than it remembers"
        );
        assert_eq!(kept(&Facts::default(), with(1_024)), said("1024", ""));
    }

    #[test]
    fn every_setting_reaches_the_program() {
        let facts = Facts { context: 262_144, experts: 9, predicts: true, ..Default::default() };
        let tuning = Tuning {
            context: Some(65_536),
            card_spare: Some(512),
            processor_share: Some(0.5),
            threads: Some(6),
            reading_threads: Some(8),
            batch: Some(4_096),
            micro_batch: Some(1_024),
            ahead: vec![Ahead::Helper, Ahead::Repeats],
            ahead_most: Some(5),
            eyes_in_ram: true,
            exact: Some(Exact::Q8),
            at_once: Some(2),
            remember: Some(100),
            load: Some(Load::Read),
            extra: "--temp 0.6 --override-kv \"a b=int:1\"".into(),
            ..Default::default()
        };
        let line = line(&tuning, &facts, true, Some("dflash-m.gguf"));
        for part in [
            "--ctx-size 65536",
            "--fit-target 512",
            "--moe-cache-cpu-share 0.50",
            "--threads 6",
            "--threads-batch 8",
            "--batch-size 4096",
            "--ubatch-size 1024",
            "--spec-type ngram-mod,draft-dflash",
            "--spec-draft-n-max 5",
            "--spec-draft-model dflash-m.gguf",
            "--no-mmproj-offload",
            "--cache-type-k q8_0 --cache-type-v q8_0",
            "--parallel 2",
            "--cache-ram 100",
            "--load-mode none",
            "--temp 0.6 --override-kv a b=int:1",
        ] {
            assert!(line.contains(part), "{part} in {line}");
        }
        for (name, kinds) in [
            ("Big-27B-dspark-Q4_1.gguf", "--spec-type ngram-mod,draft-dflash"),
            ("Big-27B-eagle3.gguf", "--spec-type ngram-mod,draft-eagle3"),
        ] {
            let line = super::tests::line(&tuning, &facts, true, Some(name));
            assert!(line.contains(kinds), "{name}: {line}");
        }
        let unknown = super::tests::line(&tuning, &facts, true, Some("assistant.gguf"));
        assert!(unknown.contains("--spec-draft-model assistant.gguf") && !unknown.contains("--spec-type"), "{unknown}");
        let own = Tuning { ahead: vec![Ahead::Own], ..Default::default() };
        assert!(super::tests::line(&own, &facts, true, None).contains("--spec-type draft-mtp"));
        let without = super::tests::line(&Tuning::default(), &facts, false, None);
        assert!(
            without.contains("--gpu-layers 0") && !without.contains("--fit") && !without.contains("moe"),
            "{without}"
        );
        let ram = Tuning { experts: Experts::Ram, ..Default::default() };
        assert!(super::tests::line(&ram, &facts, true, None).contains("--cpu-moe"));
    }

    #[test]
    fn some_options_belong_to_the_app() {
        for bad in [
            "--host 0.0.0.0",
            "--api-key x",
            "-m other.gguf",
            "--no-ui",
            "--tools all",
            "--hf-repo a/b",
            "--log-file x",
            "--ssl-key-file x",
        ] {
            assert!(words(bad).is_err(), "{bad}");
        }
        assert_eq!(words("").unwrap(), Vec::<String>::new());
        assert_eq!(words(" --top-k 20  '' ").unwrap(), ["--top-k", "20", ""]);
        assert_eq!(words("--dry-multiplier -0.5").unwrap(), ["--dry-multiplier", "-0.5"]);
        assert!(words("--a \"open").is_err());
        let wrong = Tuning { context: Some(10), ..Default::default() };
        assert!(wrong.check().unwrap_err().message.contains("between 512"));
    }

    #[test]
    fn unknown_words_in_saved_settings_are_noticed() {
        assert!(serde_json::from_str::<Tuning>(r#"{"contxt":5}"#).is_err());
        let back: Tuning = serde_json::from_str(r#"{"context":4096,"ahead":["repeats"],"experts":"ram"}"#).unwrap();
        assert_eq!(
            (back.context, back.ahead.as_slice(), back.experts),
            (Some(4_096), &[Ahead::Repeats][..], Experts::Ram)
        );
    }
}
