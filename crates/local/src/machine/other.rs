//! For the computers the tests run on. A version of the app for them comes later.

use super::{Card, Drive, Memory, Processor};
use std::path::{Path, PathBuf};

pub fn processor() -> Processor {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    Processor { threads, ..Default::default() }
}

pub fn memory() -> Memory {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| {
        let line = text.lines().find_map(|l| l.strip_prefix(name)).unwrap_or_default();
        line.trim().trim_end_matches("kB").trim().parse::<u64>().unwrap_or(0) * 1024
    };
    Memory { total: of("MemTotal:"), free: of("MemAvailable:") }
}

/// Only Windows has a second name for a file.
pub fn short_name(_: &Path) -> Option<PathBuf> {
    None
}

pub fn packs() -> u64 {
    0
}

pub fn macos() -> u32 {
    0
}

pub fn cards() -> Vec<Card> {
    vec![]
}

pub fn nvidia_tool() -> Option<PathBuf> {
    None
}

/// Not looked up yet: a drive that is large enough for everything.
pub fn room(_folder: &Path) -> Option<(u64, u64)> {
    Some((1 << 42, 1 << 42))
}

pub fn drives() -> Vec<Drive> {
    vec![]
}
