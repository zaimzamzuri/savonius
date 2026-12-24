//! What this computer is made of, as far as it matters for running models. What cannot be read stays zero or empty, and
//! nothing is guessed in its place.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::process::{Launch, execute};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
use other as system;

pub const GIB: u64 = 1 << 30;
pub const MIB: u64 = 1 << 20;

/// A card with less memory of its own is part of the processor and shares the computer's memory.
const OWN_MEMORY: u64 = 3 * GIB;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Machine {
    /// As in "windows-x86_64".
    pub system: String,
    pub processor: Processor,
    pub memory: Memory,
    /// Graphics cards with memory of their own, the largest first.
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Processor {
    pub name: String,
    pub cores: u32,
    /// Without the slow cores that some processors have beside the fast ones.
    pub fast_cores: u32,
    pub threads: u32,
}

/// In bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    pub total: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Maker {
    Nvidia,
    Amd,
    Intel,
    #[default]
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub name: String,
    pub maker: Maker,
    /// In bytes. `free` is None where nobody says how much of it other programs use.
    pub memory: u64,
    pub free: Option<u64>,
    /// As the maker counts, like "621.24".
    pub driver: String,
    /// How busy it is, in percent.
    pub busy: Option<u32>,
    /// NVIDIA's number for what a card can compute, like 8.6.
    pub compute: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveKind {
    Ssd,
    /// With a turning disk. A large model takes minutes to load from it.
    Disk,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Drive {
    /// As in "E:\".
    pub path: String,
    pub total: u64,
    pub free: u64,
    pub kind: DriveKind,
}

impl Machine {
    /// Reads everything anew. It takes a fraction of a second, and free memory changes all the time.
    pub async fn read() -> Self {
        let mut out = tokio::task::spawn_blocking(|| Self {
            system: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            processor: system::processor(),
            memory: system::memory(),
            cards: system::cards(),
        })
        .await
        .unwrap_or_default();
        out.cards.retain(|c| c.memory >= OWN_MEMORY);
        if out.cards.iter().any(|c| c.maker == Maker::Nvidia) {
            let asked = nvidia().await;
            if !asked.is_empty() {
                // NVIDIA's own tool knows more, such as what is free.
                out.cards.retain(|c| c.maker != Maker::Nvidia);
                out.cards.extend(asked);
            }
        }
        out.cards.sort_by(|a, b| b.memory.cmp(&a.memory).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// What tells one computer from another when settings were measured on it.
    pub fn mark(&self) -> String {
        let cards: Vec<String> = self.cards.iter().map(|c| format!("{} {}", c.name, c.driver)).collect();
        let memory = self.memory.total.div_ceil(GIB);
        format!("{} | {} | {memory} GB", cards.join(", "), self.processor.name)
    }

    pub fn card_memory(&self) -> u64 {
        self.cards.iter().map(|c| c.memory).sum()
    }

    /// Where a card does not say what is free, a tenth of it counts as taken.
    pub fn card_free(&self) -> u64 {
        self.cards.iter().map(|c| c.free.unwrap_or(c.memory / 10 * 9)).sum()
    }
}

/// The memory of the computer at this moment.
pub fn memory() -> Memory {
    system::memory()
}

/// The drives of this computer that stay in it. Not the ones on a network or on a stick.
pub fn drives() -> Vec<Drive> {
    system::drives()
}

/// How much fits into a folder, which need not exist yet.
pub fn room(folder: &Path) -> Option<u64> {
    let there = folder.ancestors().find(|f| f.is_dir())?;
    system::room(there).map(|(free, _)| free)
}

/// The tool that comes with every driver of NVIDIA.
async fn nvidia() -> Vec<Card> {
    let Some(program) = system::nvidia_tool() else { return vec![] };
    let what = "--query-gpu=name,memory.total,memory.free,driver_version,utilization.gpu,compute_cap";
    let launch = Launch {
        timeout: Duration::from_secs(6),
        apart: true,
        ..Launch::new(program, &[what, "--format=csv,noheader,nounits"], &std::env::temp_dir())
    };
    match execute(&launch, &CancellationToken::new()).await {
        Ok(end) if end.code == Some(0) => end.output.lines().filter_map(nvidia_line).collect(),
        Ok(end) => {
            tracing::warn!("the driver of the graphics card says: {}", end.output.trim());
            vec![]
        }
        Err(e) => {
            tracing::warn!("the driver of the graphics card does not answer: {e}");
            vec![]
        }
    }
}

/// "NVIDIA GeForce RTX 3080 Ti, 12288, 9523, 621.24, 19, 8.6". What a card does not know reads "[N/A]".
fn nvidia_line(line: &str) -> Option<Card> {
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    let [name, total, free, driver, busy, compute] = parts.as_slice() else { return None };
    Some(Card {
        name: name.to_string(),
        maker: Maker::Nvidia,
        memory: total.parse::<u64>().ok()? * MIB,
        free: free.parse::<u64>().ok().map(|n| n * MIB),
        driver: driver.to_string(),
        busy: busy.parse().ok(),
        compute: compute.parse().ok(),
    })
}

/// Windows writes NVIDIA's 621.24 as "32.0.16.2124": the last five digits are the number the maker uses.
#[cfg_attr(not(windows), allow(dead_code))]
fn driver_number(maker: Maker, windows: &str) -> String {
    if maker != Maker::Nvidia {
        return windows.to_string();
    }
    let digits: String = windows.chars().filter(char::is_ascii_digit).collect();
    match digits.len().checked_sub(5) {
        Some(from) => format!("{}.{}", &digits[from..from + 3], &digits[from + 3..]),
        None => windows.to_string(),
    }
}

/// "pci\ven_10de&dev_2208" says who made it.
#[cfg_attr(not(windows), allow(dead_code))]
fn maker_of(id: &str) -> Maker {
    let id = id.to_ascii_lowercase();
    match id.split_once("ven_").and_then(|(_, rest)| rest.get(..4)) {
        Some("10de") => Maker::Nvidia,
        Some("1002") => Maker::Amd,
        Some("8086") => Maker::Intel,
        _ => Maker::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_driver_says_is_read() {
        let card = nvidia_line("NVIDIA GeForce RTX 3080 Ti, 12288, 9523, 621.24, 19, 8.6").unwrap();
        assert_eq!((card.memory, card.free), (12 * GIB, Some(9523 * MIB)));
        assert_eq!((card.busy, card.compute, card.driver.as_str()), (Some(19), Some(8.6), "621.24"));
        let quiet = nvidia_line("Tesla T4, 15360, [N/A], 580.88, [N/A], 7.5").unwrap();
        assert_eq!((quiet.free, quiet.busy), (None, None), "not known is not zero");
        assert!(nvidia_line("No devices were found").is_none());
    }

    #[test]
    fn numbers_of_drivers_and_makers() {
        assert_eq!(driver_number(Maker::Nvidia, "32.0.16.2124"), "621.24");
        assert_eq!(driver_number(Maker::Nvidia, "31.0.15.5178"), "551.78");
        assert_eq!(driver_number(Maker::Amd, "32.0.21025.10016"), "32.0.21025.10016");
        assert_eq!(driver_number(Maker::Nvidia, "?"), "?");
        assert_eq!(maker_of("pci\\ven_10de&dev_2208"), Maker::Nvidia);
        assert_eq!(maker_of("PCI\\VEN_1002&DEV_744C"), Maker::Amd);
        assert_eq!(maker_of("Root\\ZakoVDD"), Maker::Other);
    }

    #[tokio::test]
    async fn this_computer_can_be_read() {
        let machine = Machine::read().await;
        assert!(machine.memory.total > GIB / 2 && machine.memory.free < machine.memory.total, "{machine:?}");
        assert!(machine.processor.threads >= 1, "{machine:?}");
        assert!(machine.processor.fast_cores <= machine.processor.cores.max(1), "{machine:?}");
        assert!(room(&std::env::temp_dir().join("not").join("there")).is_some_and(|n| n > 0));
        if cfg!(windows) {
            assert!(machine.processor.cores >= 1 && !machine.processor.name.is_empty(), "{machine:?}");
            let drives = drives();
            assert!(drives.iter().any(|d| d.path == "C:\\" && d.total > d.free), "{drives:?}");
        }
    }

    #[test]
    fn another_card_or_driver_leaves_another_mark() {
        let card = Card { name: "A".into(), driver: "1".into(), memory: 8 * GIB, ..Default::default() };
        let one = Machine { cards: vec![card.clone()], ..Default::default() };
        let mut two = one.clone();
        two.memory.free = 7;
        two.cards[0].free = Some(5);
        assert_eq!(one.mark(), two.mark(), "what is free at the moment does not count");
        two.cards[0].driver = "2".into();
        assert_ne!(one.mark(), two.mark());
        assert_eq!(Machine::default().card_free(), 0);
        assert!(one.card_free() < one.card_memory());
    }
}
