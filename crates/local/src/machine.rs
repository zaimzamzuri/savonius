//! What this computer is made of, as far as it matters for running models. What cannot be read stays zero or empty, and
//! nothing is guessed in its place.

use crate::advice::pace;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::process::{Launch, execute};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as system;

#[cfg(not(any(windows, target_os = "macos")))]
mod other;
#[cfg(not(any(windows, target_os = "macos")))]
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
    /// The version of macOS without what stands behind the point. 0: it is another system.
    pub macos: u32,
    pub processor: Processor,
    pub memory: Memory,
    /// So many bytes more than what is free the system gets when it has to, because it packs what programs hold and do not use.
    /// Only a Mac says that.
    pub packs: u64,
    /// Graphics cards with memory of their own, the largest first. On a Mac it is the graphics part of the chip.
    pub cards: Vec<Card>,
    /// Graphics that are a part of the processor and have hardly any memory of their own. llama.cpp is not faster with them.
    pub built_in: Vec<Card>,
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
    Apple,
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
    /// It has no memory of its own. `memory` is how much of the computer's it may take, and that is then gone there.
    pub shared: bool,
    /// How many bytes of a model it reads in a second. Known for Macs only: there it is the memory that sets the speed.
    pub pace: Option<f64>,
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
    /// What people call it.
    pub name: String,
    /// As in "E:\", or "/Volumes/Big one".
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
            macos: system::macos(),
            processor: system::processor(),
            memory: system::memory(),
            packs: system::packs(),
            cards: system::cards(),
            built_in: vec![],
        })
        .await
        .unwrap_or_default();
        let (cards, built_in) = out.cards.into_iter().partition(|c| c.shared || c.memory >= OWN_MEMORY);
        (out.cards, out.built_in) = (cards, built_in);
        for card in &mut out.cards {
            card.pace = pace(&card.name);
        }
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

    /// Whether the graphics part and the programs use the same memory, as on a Mac.
    pub fn shares(&self) -> bool {
        self.cards.iter().any(|c| c.shared)
    }

    /// How many bytes of a model its graphics part reads in a second, if that is known.
    pub fn pace(&self) -> Option<f64> {
        self.cards.first().and_then(|c| c.pace)
    }
}

/// The drives of this computer that stay in it. Not the ones on a network or on a stick.
pub fn drives() -> Vec<Drive> {
    system::drives()
}

/// Whether this is a Windows PC in which something was made by Intel: the processor, or graphics in or beside it.
pub fn has_intel() -> bool {
    cfg!(all(windows, target_arch = "x86_64"))
        && (system::processor().name.to_ascii_lowercase().contains("intel")
            || system::cards().iter().any(|c| c.maker == Maker::Intel))
}

/// The second name that Windows has for most files and folders, with plain letters only.
pub fn short_name(path: &Path) -> Option<PathBuf> {
    system::short_name(path)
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
        ..Default::default()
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
        if cfg!(any(windows, target_os = "macos")) {
            assert!(machine.processor.cores >= 1 && !machine.processor.name.is_empty(), "{machine:?}");
            let (drives, inside) = (drives(), if cfg!(windows) { "C:\\" } else { "/" });
            assert!(drives.iter().any(|d| d.path == inside && d.total > d.free && d.free > 0), "{drives:?}");
        }
        assert_eq!(machine.macos >= 13, cfg!(target_os = "macos"), "{machine:?}");
        if cfg!(target_os = "macos") {
            assert!(
                machine.memory.free > 0 && machine.packs > 0 && machine.packs < machine.memory.total,
                "{machine:?}"
            );
            assert!(machine.processor.fast_cores >= 1, "{machine:?}");
            // A Mac that only exists in software may have no graphics part.
            let whole = |c: &Card| c.shared && c.memory > GIB && c.memory < machine.memory.total;
            assert!(machine.cards.iter().all(whole) && machine.cards.len() <= 1, "{machine:?}");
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
