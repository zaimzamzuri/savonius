//! Plays FFmpeg, and the model that writes down words. A video for it is a small text file that says what is in it: how long it
//! is, when somebody speaks, and where its scenes change. What it makes says what it was told.

use super::SLOWLY;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;
use std::time::Duration;

const RATE: usize = 16_000;
/// A video of this name cannot be read.
pub const DAMAGED: &str = "damaged";

/// What a pretend video holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Reel {
    /// "video", "picture" or "sound".
    pub kind: String,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    /// From when to when somebody speaks. A short sound by itself is an "um".
    pub speaks: Vec<(f64, f64)>,
    pub cuts: Vec<f64>,
    /// Added to its name, so that a test can have it take long.
    pub note: String,
}

impl Default for Reel {
    fn default() -> Self {
        Self {
            kind: "video".into(),
            seconds: 10.0,
            width: 1_920,
            height: 1_080,
            speaks: vec![(0.5, 2.0), (3.5, 3.8), (4.5, 7.0)],
            cuts: vec![4.0],
            note: String::new(),
        }
    }
}

impl Reel {
    pub fn put(&self, path: &Path) {
        std::fs::write(path, serde_json::to_vec(self).unwrap_or_default())
            .expect("the folder of a test can be written");
    }
    fn read(path: &str) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(path.trim_start_matches("file:")).ok()?).ok()
    }
}

pub(super) fn is_meant(args: &[String]) -> bool {
    args.iter().any(|a| ["-version", "-show_entries", "-progress"].contains(&a.as_str()))
}

fn after<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    args.windows(2).filter(|w| w[0] == name).map(|w| w[1].as_str()).collect()
}

/// The code with which it ends.
pub(super) fn play(args: &[String]) -> i32 {
    println!();
    if args.iter().any(|a| a == "-version") {
        println!("ffmpeg version pretend");
        return 0;
    }
    let inputs = after(args, "-i");
    let first = inputs.iter().find(|i| i.starts_with("file:")).copied().unwrap_or_default();
    let reel = Reel::read(first);
    if first.contains(DAMAGED) || (!first.is_empty() && reel.is_none()) {
        eprintln!("{first}: Invalid data found when processing input");
        return 1;
    }
    let reel = reel.unwrap_or_default();
    if args.iter().any(|a| a == "-show_entries") {
        let seen =
            json!({ "codec_type": "video", "width": reel.width, "height": reel.height, "avg_frame_rate": "30/1" });
        let heard = json!({ "codec_type": "audio" });
        let (streams, format) = match reel.kind.as_str() {
            "picture" => (json!([seen]), json!({ "format_name": "png_pipe" })),
            "sound" => (json!([heard]), json!({ "duration": reel.seconds.to_string(), "format_name": "mp3" })),
            _ if reel.speaks.is_empty() => {
                (json!([seen]), json!({ "duration": reel.seconds.to_string(), "format_name": "mov,mp4" }))
            }
            _ => (json!([seen, heard]), json!({ "duration": reel.seconds.to_string(), "format_name": "mov,mp4" })),
        };
        println!("{}", json!({ "streams": streams, "format": format }));
        return 0;
    }
    println!("out_time_us=500000\nprogress=continue");
    if reel.note.contains(SLOWLY) {
        std::thread::sleep(Duration::from_secs(60));
    }
    // Every file that it is to write holds what it was told.
    let told = args.join(" ");
    let is_file = |a: &&String| {
        let name = a.rsplit(['/', '\\']).next().unwrap_or_default();
        [".mp4", ".jpg", ".m4a", ".nut"].iter().any(|e| name.ends_with(e))
    };
    for (n, file) in args.iter().enumerate().filter(|(_, a)| is_file(a)) {
        if n > 0 && args[n - 1] != "-i" && std::fs::write(file, &told).is_err() {
            eprintln!("{file}: Permission denied");
            return 1;
        }
    }
    if args.iter().any(|a| a == "sound.pcm") {
        let _ = std::fs::write("sound.pcm", sound_of(&reel));
    }
    if told.contains("scenes.txt") {
        let lines = reel
            .cuts
            .iter()
            .enumerate()
            .map(|(n, t)| format!("frame:{n}    pts:1   pts_time:{t}\nlavfi.scene_score=0.5\n"));
        let _ = std::fs::write("scenes.txt", lines.collect::<String>());
    }
    println!("out_time_us={}\nprogress=end", (reel.seconds * 1_000_000.0) as i64);
    0
}

/// A tone wherever somebody speaks, and nothing in between.
fn sound_of(reel: &Reel) -> Vec<u8> {
    let mut out = Vec::new();
    for n in 0..(reel.seconds * RATE as f64) as usize {
        let t = n as f64 / RATE as f64;
        let loud = reel.speaks.iter().any(|s| s.0 <= t && t < s.1);
        let value = if loud { ((t * 2_000.0).sin() * 9_000.0) as i16 } else { 0 };
        out.extend(value.to_le_bytes());
    }
    out
}

/// Every stretch of sound becomes words of 0.3 seconds, such as "en1 en2 en3.", and a short one an "um".
pub(super) fn words_of(wav: &[u8], language: &str) -> String {
    let language = language.trim_start_matches("language=");
    let loud: Vec<bool> =
        wav.get(44..).unwrap_or_default().chunks(RATE / 50).map(|c| c.iter().any(|b| *b != 0)).collect();
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    for (n, on) in loud.iter().enumerate().filter(|(_, on)| **on) {
        debug_assert!(on);
        match stretches.last_mut() {
            Some(s) if s.1 == n => s.1 = n + 1,
            _ => stretches.push((n, n + 1)),
        }
    }
    let mut out = Vec::new();
    // One piece is a hundredth of a second: 160 numbers of two bytes.
    let mut add = |from: usize, to: usize, word: String| {
        out.push(
            json!({ "start_sample": from * RATE / 100, "end_sample": to * RATE / 100, "word": word, "confidence": 0 }),
        )
    };
    let mut count = 0;
    for (from, to) in stretches {
        if to - from <= 35 {
            add(from, to, "Um,".into());
            continue;
        }
        let words = (to - from).div_ceil(30);
        for n in 0..words {
            count += 1;
            let end = if n + 1 == words { "." } else { "" };
            add(from + n * 30, (from + (n + 1) * 30).min(to), format!("{language}{count}{end}"));
        }
    }
    json!(out).to_string()
}
