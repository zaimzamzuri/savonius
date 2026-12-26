//! WAV files, as far as the app has to know them: how long one is, and how several become one.

/// What such a file holds: how its numbers are to be read, and the numbers.
struct Wav<'a> {
    form: &'a [u8],
    sound: &'a [u8],
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

impl<'a> Wav<'a> {
    fn read(file: &'a [u8]) -> Option<Self> {
        if file.get(..4)? != b"RIFF" || file.get(8..12)? != b"WAVE" {
            return None;
        }
        let (mut at, mut form) = (12, None);
        loop {
            let (name, size) = (file.get(at..at + 4)?, number(file, at + 4)? as usize);
            let inside = &file[at + 8..];
            match name {
                b"fmt " => form = Some(inside.get(..size)?),
                // A program that writes while it works may not know yet how much it will be.
                b"data" => return Some(Self { form: form?, sound: &inside[..size.min(inside.len())] }),
                _ => {}
            }
            at = at.checked_add(8 + size.next_multiple_of(2))?;
        }
    }
    /// Bytes a second.
    fn rate(&self) -> Option<u32> {
        number(self.form, 8).filter(|rate| *rate > 0)
    }
}

/// How long it is.
pub fn seconds(file: &[u8]) -> Option<f64> {
    let wav = Wav::read(file)?;
    Some(wav.sound.len() as f64 / f64::from(wav.rate()?))
}

/// One file with all of them, and after each one so many seconds of silence. They have to be of the same kind.
pub fn join(files: &[(Vec<u8>, f64)]) -> Option<Vec<u8>> {
    let read: Vec<(Wav, f64)> = files.iter().map(|(f, pause)| Some((Wav::read(f)?, *pause))).collect::<Option<_>>()?;
    let form = read.first()?.0.form;
    let whole = u16::from_le_bytes(form.get(12..14)?.try_into().ok()?).max(1) as usize;
    let mut sound = Vec::new();
    for (wav, pause) in &read {
        if wav.form != form {
            return None;
        }
        sound.extend(wav.sound);
        let silence = (f64::from(wav.rate()?) * pause.max(0.0)) as usize;
        // Every moment has its bytes for each channel, and is never cut in two.
        sound.resize((sound.len() + silence).next_multiple_of(whole), 0);
    }
    let mut out = Vec::with_capacity(sound.len() + 64);
    let mut add = |parts: &[&[u8]]| parts.iter().for_each(|p| out.extend(*p));
    let size = |n: usize| u32::try_from(n).ok().map(u32::to_le_bytes);
    add(&[b"RIFF", &size(sound.len() + form.len() + 20)?, b"WAVEfmt ", &size(form.len())?, form]);
    add(&[b"data", &size(sound.len())?, &sound]);
    Some(out)
}

/// A file around plain numbers of 16 bits, one channel, so many a second.
pub fn of(sound: &[u8], rate: u32) -> Vec<u8> {
    let size = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    let mut out = Vec::with_capacity(sound.len() + 44);
    let mut add = |parts: &[&[u8]]| parts.iter().for_each(|p| out.extend(*p));
    add(&[b"RIFF", &size(sound.len() + 36), b"WAVEfmt ", &size(16), &[1, 0, 1, 0], &rate.to_le_bytes()]);
    add(&[&(rate * 2).to_le_bytes(), &[2, 0, 16, 0], b"data", &size(sound.len()), sound]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend::spoken;

    #[test]
    fn how_long_a_sound_is() {
        let wav = spoken(&"x".repeat(32_000));
        assert_eq!(seconds(&wav), Some(1.0), "one channel, 16,000 numbers of two bytes a second");
        assert_eq!(seconds(&wav[..16_044]), Some(0.5), "cut off");
        assert_eq!(of("x".repeat(32_000).as_bytes(), 16_000), wav);
        for nonsense in [&b"RIFF"[..], b"\x1aE\xdf\xa3 something else", &wav[..30], b"RIFF\x04\0\0\0WAVE"] {
            assert_eq!(seconds(nonsense), None);
        }
    }

    #[test]
    fn several_become_one() {
        let one = join(&[(spoken("ab"), 0.0), (spoken("cd"), 0.001), (spoken("ef"), 0.0)]).unwrap();
        let expected = spoken(&format!("abcd{}ef", "\0".repeat(32)));
        assert_eq!(one, expected);
        let mut other = spoken("gh");
        other[24] = 1;
        assert_eq!(join(&[(spoken("ab"), 0.0), (other, 0.0)]), None, "they are not of the same kind");
        assert_eq!(join(&[]), None);
    }
}
