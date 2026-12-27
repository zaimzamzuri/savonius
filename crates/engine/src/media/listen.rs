//! Writing down what is said in a long recording, for the video editor.

use super::{Makes, Media, Side};
use local::media::{HEARS, Heard, Listen, listen};
use local::wav;
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tools::{Failure, Result};

/// Thousandths of a second that are listened to at once. So one sees how far it is, and can stop it.
const PIECE: i64 = 5 * 60 * 1_000;
/// Within so much before that one looks for a pause.
const LOOK: i64 = 60 * 1_000;

/// Where to part a recording: in the middle of the longest pause near the end of each piece.
fn pieces(long: i64, quiet: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut at = 0;
    while long - at > PIECE {
        let (from, to) = (at + PIECE - LOOK, at + PIECE);
        let near = quiet.iter().map(|q| (q.0.max(from), q.1.min(to))).filter(|q| q.0 < q.1);
        let end = near.max_by_key(|q| q.1 - q.0).map_or(to, |q| (q.0 + q.1) / 2);
        out.push((at, end));
        at = end;
    }
    out.push((at, long));
    out
}

impl Media {
    /// The languages that can be written down.
    pub fn hears(&self, language: &str) -> bool {
        let model = self.usual_or_suggested(Makes::Words);
        model.is_some_and(|m| m.languages.iter().any(|l| l == language))
    }

    /// Whether what is said can be written down at all.
    pub fn writes_words(&self) -> bool {
        self.engine(Side::Sounds).is_ok() && self.model(Makes::Words, None).is_ok()
    }

    /// `sound`: plain numbers as the models hear them, without a head. `work`: an empty folder for it.
    pub(crate) async fn write_words(
        self: &Arc<Self>,
        sound: &Path,
        quiet: &[(i64, i64)],
        language: &str,
        work: &Path,
        cancel: &CancellationToken,
        hears: &(dyn Fn(f64) + Send + Sync),
    ) -> Result<Vec<Heard>> {
        let engine = self.engine(Side::Sounds)?;
        let model = self.model(Makes::Words, None)?;
        if !model.languages.iter().any(|l| l == language) {
            return Err(Failure::invalid(format!(
                "{} does not know the language \"{language}\". Take a code such as en, ms or zh.",
                model.name
            )));
        }
        let own = |e: std::io::Error| Failure::failed(tools::path::explain(&e, sound, "The sound of the video"));
        let numbers = std::fs::read(sound).map_err(own)?;
        // Two bytes for each number.
        let at = |t: i64| ((t * i64::from(HEARS) / 1_000 * 2) as usize).min(numbers.len());
        let long = numbers.len() as i64 / 2 * 1_000 / i64::from(HEARS);
        let _lent = self.local.lend(model.memory, "the words of the video", cancel).await?;
        let models = self.local.folder();
        let title = &self.builds(Side::Sounds).title;
        let mut out = Vec::new();
        for (from, to) in pieces(long, quiet) {
            hears(from as f64 / long.max(1) as f64);
            if quiet.iter().any(|q| q.0 <= from && to <= q.1) {
                continue;
            }
            let file = work.join("speech.wav");
            std::fs::write(&file, wav::of(&numbers[at(from)..at(to)], HEARS)).map_err(own)?;
            let what = Listen {
                model: &model,
                backend: &engine.backend,
                device: engine.device,
                models: &models,
                work,
                sound: &file,
                language,
            };
            let heard = listen(&engine.program, title, &what, cancel).await?;
            out.extend(heard.into_iter().map(|w| Heard { from: w.from + from, to: w.to + from, ..w }));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_recording_is_parted_where_nobody_speaks() {
        assert_eq!(pieces(200_000, &[]), [(0, 200_000)]);
        assert_eq!(pieces(700_000, &[]), [(0, 300_000), (300_000, 600_000), (600_000, 700_000)]);
        let quiet =
            [(100_000, 200_000), (250_000, 251_000), (280_000, 282_000), (299_500, 310_000), (560_000, 561_000)];
        assert_eq!(pieces(700_000, &quiet), [(0, 281_000), (281_000, 560_500), (560_500, 700_000)]);
    }
}
