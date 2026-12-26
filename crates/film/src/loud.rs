//! How loud a file is from moment to moment: the wave below a clip, and the places where nothing is heard.

use crate::time::Ms;
use serde::{Deserialize, Serialize};
use std::io::Read;

/// What FFmpeg is asked for: one channel, 16 bits, so many numbers a second.
pub const RATE: u32 = 16_000;
/// Every hundredth of a second counts.
const STEP: Ms = 10;
const NUMBERS: usize = (RATE as usize) * STEP as usize / 1_000;
/// One point of the wave.
pub const POINT: Ms = 50;
/// A shorter silence belongs to speaking.
const SHORTEST: Ms = 150;
/// A shorter sound in the middle of a silence is a click.
const CLICK: Ms = 40;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Loud {
    /// From 0 to 100, one for every `POINT`.
    pub wave: Vec<u8>,
    pub quiet: Vec<(Ms, Ms)>,
}

/// Reads plain numbers without a head.
pub fn listen(mut from: impl Read) -> std::io::Result<Loud> {
    let (mut bytes, mut loud, mut most) = ([0u8; NUMBERS * 2], Vec::new(), Vec::new());
    loop {
        let mut have = 0;
        while have < bytes.len() {
            match from.read(&mut bytes[have..])? {
                0 => break,
                n => have += n,
            }
        }
        if have < 2 {
            break;
        }
        let numbers = bytes[..have].as_chunks().0.iter().map(|b| f64::from(i16::from_le_bytes(*b)));
        let (mut sum, mut top, mut count) = (0.0, 0.0f64, 0.0);
        for n in numbers {
            sum += n * n;
            top = top.max(n.abs());
            count += 1.0;
        }
        loud.push((sum / f64::max(count, 1.0)).sqrt());
        most.push(top);
    }
    let points = (POINT / STEP) as usize;
    let wave = most.chunks(points).map(|c| (c.iter().copied().fold(0.0, f64::max) / 327.68).round() as u8).collect();
    Ok(Loud { wave, quiet: quiet(&loud) })
}

/// Where it is much softer than where somebody speaks. How soft that is depends on the room and the microphone.
fn quiet(loud: &[f64]) -> Vec<(Ms, Ms)> {
    if loud.is_empty() {
        return vec![];
    }
    let mut sorted = loud.to_vec();
    sorted.sort_by(f64::total_cmp);
    let of = |share: f64| sorted[((sorted.len() - 1) as f64 * share) as usize];
    let (speech, room) = (of(0.95), of(0.1));
    // Without a clear difference everything counts as heard.
    let limit = (room * 2.0).clamp(speech * 0.03, speech * 0.12).max(1.0);
    let mut runs: Vec<(Ms, Ms)> = Vec::new();
    for (n, value) in loud.iter().enumerate().filter(|(_, v)| **v < limit || speech < 1.0) {
        let _ = value;
        let at = n as Ms * STEP;
        match runs.last_mut() {
            Some(last) if at - last.1 <= CLICK => last.1 = at + STEP,
            _ => runs.push((at, at + STEP)),
        }
    }
    runs.retain(|r| r.1 - r.0 >= SHORTEST);
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// So many thousandths of a second with a tone of this strength.
    fn tone(parts: &[(Ms, f64)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (ms, strength) in parts {
            for n in 0..(ms * Ms::from(RATE) / 1_000) {
                let value = (f64::from(n as i32) * 0.2).sin() * strength;
                out.extend((value as i16).to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn silence_is_found_in_every_room() {
        let spoken = [
            (1_000, 12_000.0),
            (500, 60.0),
            (1_000, 9_000.0),
            (100, 60.0),
            (900, 12_000.0),
            (400, 60.0),
            (30, 9_000.0),
            (400, 60.0),
        ];
        let heard = listen(tone(&spoken).as_slice()).unwrap();
        assert_eq!(
            heard.quiet,
            [(1_000, 1_500), (3_500, 4_330)],
            "a short one belongs to speaking, and a click is no word"
        );
        assert_eq!(heard.wave.len(), 87);
        assert!((35..=38).contains(&heard.wave[2]) && heard.wave[25] == 0, "{:?}", &heard.wave[..30]);
        // A fan that runs all the time.
        let noisy = [(2_000, 12_000.0), (700, 500.0), (2_000, 12_000.0), (700, 500.0)];
        assert_eq!(listen(tone(&noisy).as_slice()).unwrap().quiet, [(2_000, 2_700), (4_700, 5_400)]);
        assert!(listen(tone(&[(3_000, 8_000.0)]).as_slice()).unwrap().quiet.is_empty(), "music");
        assert_eq!(listen(tone(&[(2_000, 0.0)]).as_slice()).unwrap().quiet, [(0, 2_000)], "nothing at all");
        assert_eq!(listen(&b""[..]).unwrap(), Loud::default());
    }
}
