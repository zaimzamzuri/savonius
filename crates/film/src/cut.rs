//! The film itself: its clips one after the other, titles, sounds and subtitles.

use crate::lines::Spoken;
use crate::time::Ms;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Shorter than this nobody sees a clip.
pub const LEAST: Ms = 40;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Video,
    Picture,
    Sound,
}

/// A file that a film uses, and what the app has found out about it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    /// How the film names it: a, b, c …
    pub letter: String,
    pub name: String,
    pub kind: Kind,
    /// 0 for a picture.
    pub long: Ms,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub sound: bool,
    /// Its colours are made for a bright screen (HDR) and have to be brought down.
    pub bright: bool,
    /// From when to when nothing is heard.
    pub quiet: Vec<(Ms, Ms)>,
    /// What is said in it. None: nobody has written it down yet.
    pub spoken: Option<Spoken>,
    pub scenes: Vec<Scene>,
}

/// A part of a video without a cut in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub from: Ms,
    pub to: Ms,
    /// What a model has seen there.
    pub seen: String,
    /// Where the main thing is, in percent from the left.
    pub focus: Option<u32>,
}

/// A part of a file. Clips follow each other without a gap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: String,
    pub file: String,
    pub from: Ms,
    pub to: Ms,
    /// In percent.
    #[serde(default = "full")]
    pub volume: u32,
    /// What stays in view when the sides are cut off, in percent from the left. None: what the scene says, or the middle.
    #[serde(default)]
    pub focus: Option<u32>,
    /// Nothing is cut off. What is left empty shows the same picture, large and blurred.
    #[serde(default)]
    pub whole: bool,
    /// The clip that it was before a change. Times in a change mean the film as it was then.
    #[serde(skip)]
    pub root: String,
}

pub(crate) fn full() -> u32 {
    100
}

impl Clip {
    pub fn long(&self) -> Ms {
        self.to - self.from
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Top,
    Middle,
    #[default]
    Bottom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Small,
    #[default]
    Normal,
    Large,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// With a dark line around each letter.
    #[default]
    Plain,
    /// On a dark box.
    Box,
}

/// Words that stand over the film for a while.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Title {
    pub id: String,
    pub text: String,
    pub from: Ms,
    pub to: Ms,
    #[serde(default)]
    pub place: Place,
    #[serde(default)]
    pub size: Size,
    #[serde(default)]
    pub look: Look,
    #[serde(default = "white")]
    pub colour: String,
}

pub(crate) fn white() -> String {
    "#ffffff".into()
}

/// Music or another sound under the film.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: String,
    pub file: String,
    /// When it begins in the film.
    pub at: Ms,
    /// The part of the file. Without an end it goes on until the film or the file ends.
    pub from: Ms,
    pub to: Option<Ms>,
    #[serde(default = "full")]
    pub volume: u32,
    /// So long it takes to become quiet at its end.
    #[serde(default)]
    pub fade: Ms,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Subtitles {
    /// Languages, one below the other. Empty: there are none.
    pub show: Vec<String>,
    pub place: Place,
    pub size: Size,
    pub look: Look,
    pub colour: String,
}

impl Default for Subtitles {
    fn default() -> Self {
        Self { show: vec![], place: Place::Bottom, size: Size::Normal, look: Look::Plain, colour: white() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cut {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub clips: Vec<Clip>,
    pub titles: Vec<Title>,
    pub sounds: Vec<Sound>,
    pub subtitles: Subtitles,
    /// Lines in other languages, and those of the spoken one that somebody has corrected: language, line, text.
    pub says: BTreeMap<String, BTreeMap<String, String>>,
    /// The last number that something was given. None is given twice.
    pub last: u32,
}

impl Default for Cut {
    fn default() -> Self {
        Self {
            width: 1_920,
            height: 1_080,
            fps: 30,
            clips: vec![],
            titles: vec![],
            sounds: vec![],
            subtitles: Subtitles::default(),
            says: BTreeMap::new(),
            last: 0,
        }
    }
}

impl Cut {
    pub fn long(&self) -> Ms {
        self.clips.iter().map(Clip::long).sum()
    }
    /// When each clip begins.
    pub fn starts(&self) -> Vec<Ms> {
        let mut next = 0;
        let begins = |c: &Clip| {
            let at = next;
            next += c.long();
            at
        };
        self.clips.iter().map(begins).collect()
    }
    /// The clip that is seen at this time, and how far it is by then.
    pub fn at(&self, time: Ms) -> Option<(usize, Ms)> {
        let starts = self.starts();
        let n = starts.iter().rposition(|s| *s <= time)?;
        (time < starts[n] + self.clips[n].long()).then(|| (n, time - starts[n]))
    }
    /// Whether anything of this file is seen or heard.
    pub fn uses(&self, letter: &str) -> bool {
        self.clips.iter().any(|c| c.file == letter) || self.sounds.iter().any(|s| s.volume > 0 && s.file == letter)
    }
    pub(crate) fn name(&mut self, kind: char) -> String {
        self.last += 1;
        format!("{kind}{}", self.last)
    }
    /// How long a sound is heard. It never goes on after the film.
    pub fn heard(&self, sound: &Sound, files: &[File]) -> Ms {
        let file = files.iter().find(|f| f.letter == sound.file).map_or(0, |f| f.long);
        let own = sound.to.map_or(file, |to| to.min(file)) - sound.from;
        own.min(self.long() - sound.at).max(0)
    }

    /// Two clips out of one. False: there is nothing to part at this place.
    pub fn split(&mut self, time: Ms) -> bool {
        let Some((n, inside)) = self.at(time) else { return false };
        if inside < LEAST || self.clips[n].long() - inside < LEAST {
            return false;
        }
        let mut second = self.clips[n].clone();
        second.id = self.name('c');
        second.from += inside;
        self.clips[n].to = second.from;
        self.clips.insert(n + 1, second);
        true
    }

    /// Takes a part of the film out, and what follows moves up. A title moves along, and music that has begun before plays on.
    pub fn take_out(&mut self, from: Ms, to: Ms) {
        let (from, to) = (from.max(0), to.min(self.long()));
        if to <= from {
            return;
        }
        let mut at = 0;
        let mut left = Vec::with_capacity(self.clips.len() + 1);
        for mut clip in std::mem::take(&mut self.clips) {
            let (begins, ends) = (at, at + clip.long());
            at = ends;
            if ends <= from || begins >= to {
                left.push(clip);
                continue;
            }
            let (before, after) = (from - begins, ends - to);
            if after >= LEAST {
                let mut rest = clip.clone();
                rest.from = clip.to - after;
                if before >= LEAST {
                    rest.id = self.name('c');
                }
                clip.to = clip.from + before;
                if before >= LEAST {
                    left.push(clip);
                }
                left.push(rest);
            } else if before >= LEAST {
                clip.to = clip.from + before;
                left.push(clip);
            }
        }
        self.clips = left;
        let moved = |t: Ms| if t >= to { t - (to - from) } else { t.min(from) };
        for title in &mut self.titles {
            (title.from, title.to) = (moved(title.from), moved(title.to));
        }
        self.titles.retain(|t| t.to - t.from >= LEAST);
        for sound in &mut self.sounds {
            sound.at = moved(sound.at);
        }
    }

    /// Makes room, so that what is added in the middle does not end up under another title.
    pub(crate) fn make_room(&mut self, at: Ms, long: Ms) {
        for title in self.titles.iter_mut().filter(|t| t.from >= at) {
            title.from += long;
            title.to += long;
        }
        for sound in self.sounds.iter_mut().filter(|s| s.at >= at && s.at > 0) {
            sound.at += long;
        }
    }

    /// Whatever somebody has set: nothing reaches over the end of its file or of the film.
    pub fn tidy(&mut self, files: &[File]) {
        let of = |letter: &str| files.iter().find(|f| f.letter == letter);
        self.clips.retain_mut(|c| {
            let Some(file) = of(&c.file).filter(|f| f.kind != Kind::Sound) else { return false };
            c.from = c.from.max(0);
            if file.kind == Kind::Video {
                c.to = c.to.min(file.long);
            }
            c.long() >= LEAST
        });
        let long = self.long();
        self.titles.retain_mut(|t| {
            t.to = t.to.min(long);
            t.to - t.from >= LEAST && !t.text.trim().is_empty()
        });
        self.sounds.retain(|s| of(&s.file).is_some_and(|f| f.sound) && s.at < long.max(1));
        self.titles.sort_by_key(|t| t.from);
        self.sounds.sort_by_key(|s| s.at);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn video(letter: &str, long: Ms) -> File {
        File {
            letter: letter.into(),
            name: format!("{letter}.mp4"),
            long,
            width: 1_920,
            height: 1_080,
            fps: 30.0,
            sound: true,
            ..Default::default()
        }
    }

    pub fn cut(parts: &[(&str, Ms, Ms)]) -> Cut {
        let mut cut = Cut::default();
        for (file, from, to) in parts {
            let id = cut.name('c');
            cut.clips.push(Clip {
                id,
                file: (*file).into(),
                from: *from,
                to: *to,
                volume: 100,
                focus: None,
                whole: false,
                root: String::new(),
            });
        }
        cut
    }

    pub fn parts(cut: &Cut) -> Vec<(&str, Ms, Ms)> {
        cut.clips.iter().map(|c| (c.file.as_str(), c.from, c.to)).collect()
    }

    fn title(from: Ms, to: Ms) -> Title {
        Title {
            id: format!("t{from}"),
            text: "x".into(),
            from,
            to,
            place: Place::Top,
            size: Size::Normal,
            look: Look::Plain,
            colour: white(),
        }
    }

    #[test]
    fn what_is_taken_out_closes_up_and_titles_move_along() {
        let mut film = cut(&[("a", 0, 10_000), ("b", 5_000, 8_000)]);
        film.titles = vec![title(0, 2_000), title(3_500, 5_000), title(4_200, 4_800), title(11_000, 12_000)];
        film.sounds = vec![
            Sound { id: "s1".into(), file: "m".into(), at: 0, from: 0, to: None, volume: 20, fade: 0 },
            Sound { id: "s2".into(), file: "m".into(), at: 11_000, from: 0, to: None, volume: 100, fade: 0 },
        ];
        film.take_out(4_000, 6_000);
        assert_eq!(parts(&film), [("a", 0, 4_000), ("a", 6_000, 10_000), ("b", 5_000, 8_000)]);
        let ids: Vec<&str> = film.clips.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["c1", "c3", "c2"], "the first part keeps its name");
        let titles: Vec<(Ms, Ms)> = film.titles.iter().map(|t| (t.from, t.to)).collect();
        assert_eq!(titles, [(0, 2_000), (3_500, 4_000), (9_000, 10_000)], "one was only seen in what is gone");
        assert_eq!([film.sounds[0].at, film.sounds[1].at], [0, 9_000], "music plays on");
        // Over the border between two clips, up to the end, and more than there is.
        film.take_out(7_000, 9_000);
        assert_eq!(parts(&film), [("a", 0, 4_000), ("a", 6_000, 9_000), ("b", 6_000, 8_000)]);
        film.take_out(8_990, 99_000);
        assert_eq!(film.long(), 8_990);
        film.take_out(0, 99_000);
        assert!(film.clips.is_empty() && film.titles.is_empty() && film.at(0).is_none());
    }

    #[test]
    fn a_clip_is_parted_where_the_film_is() {
        let mut film = cut(&[("a", 1_000, 3_000), ("b", 0, 1_000)]);
        assert_eq!(
            (film.at(0), film.at(1_999), film.at(2_000), film.at(3_000)),
            (Some((0, 0)), Some((0, 1_999)), Some((1, 0)), None)
        );
        assert!(film.split(500) && !film.split(500) && !film.split(2_990) && !film.split(9_000));
        assert_eq!(parts(&film), [("a", 1_000, 1_500), ("a", 1_500, 3_000), ("b", 0, 1_000)]);
        assert_eq!(film.starts(), [0, 500, 2_000]);
    }

    #[test]
    fn nothing_reaches_over_an_end() {
        let mut film = cut(&[("a", -500, 99_000), ("gone", 0, 1_000), ("m", 0, 1_000), ("p", 0, 4_000)]);
        film.titles = vec![title(13_000, 99_000), title(15_000, 16_000)];
        film.sounds =
            vec![Sound { id: "s1".into(), file: "m".into(), at: 2_000, from: 1_000, to: None, volume: 100, fade: 0 }];
        let files = [
            video("a", 10_000),
            File { kind: Kind::Sound, ..video("m", 60_000) },
            File { kind: Kind::Picture, long: 0, sound: false, ..video("p", 0) },
        ];
        film.tidy(&files);
        assert_eq!(parts(&film), [("a", 0, 10_000), ("p", 0, 4_000)], "a picture has no end");
        assert_eq!((film.titles.len(), film.titles[0].to), (1, 14_000));
        assert_eq!(film.heard(&film.sounds[0], &files), 12_000, "it ends with the film");
    }
}
