//! Changes to a film, as the window and models ask for them. Several in one go are one step: all of them happen, or none.

use crate::cut::{Clip, Cut, File, Kind, LEAST, Look, Place, Size, Sound, Title, full, white};
use crate::lines::line_of;
use crate::time::{Ms, given, show};
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

/// A pause may be so long before it is cut, and so much of it stays.
const PAUSE: Ms = 500;
const LEAVE: Ms = 250;
const PICTURE: Ms = 4_000;
const TITLE: Ms = 3_000;
const LOUDEST: u32 = 200;
/// Music under somebody who speaks.
const UNDER: u32 = 20;
pub const RATES: [u32; 5] = [24, 25, 30, 50, 60];
pub const SHAPES: [(&str, u32, u32); 4] =
    [("wide", 1_920, 1_080), ("tall", 1_080, 1_920), ("square", 1_080, 1_080), ("portrait", 1_080, 1_350)];

/// Small models fill in every field that they see. What is empty counts as not said.
fn said<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    match Value::deserialize(from)? {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        value => serde_json::from_value(value).map(Some).map_err(D::Error::custom),
    }
}

/// "50", 50, "50 %" and 0.5 are all one half.
fn percent<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    let number = match Value::deserialize(from)? {
        Value::Null => return Ok(None),
        Value::Number(n) => n.as_f64(),
        Value::String(s) if s.trim().is_empty() => return Ok(None),
        Value::String(s) => s.trim().trim_end_matches('%').trim().parse().ok(),
        _ => None,
    };
    let number = number.filter(|n: &f64| n.is_finite() && *n >= 0.0);
    let number = number.ok_or_else(|| D::Error::custom("write a number of percent, such as 50"))?;
    Ok(Some(if number > 0.0 && number < 1.0 { number * 100.0 } else { number }.round() as u32))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Part {
    #[serde(deserialize_with = "given")]
    pub from: Option<Ms>,
    #[serde(deserialize_with = "given")]
    pub to: Option<Ms>,
}

/// How words stand in the picture.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Style {
    #[serde(deserialize_with = "said")]
    pub place: Option<Place>,
    #[serde(deserialize_with = "said")]
    pub size: Option<Size>,
    #[serde(deserialize_with = "said")]
    pub look: Option<Look>,
    #[serde(deserialize_with = "said")]
    pub colour: Option<String>,
}

/// One change.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Wish {
    #[serde(rename = "do")]
    pub act: String,
    #[serde(deserialize_with = "said")]
    pub id: Option<String>,
    #[serde(deserialize_with = "said")]
    pub file: Option<String>,
    #[serde(deserialize_with = "given")]
    pub from: Option<Ms>,
    #[serde(deserialize_with = "given")]
    pub to: Option<Ms>,
    #[serde(deserialize_with = "given")]
    pub at: Option<Ms>,
    #[serde(deserialize_with = "said")]
    pub parts: Option<Vec<Part>>,
    #[serde(deserialize_with = "given")]
    pub longer_than: Option<Ms>,
    #[serde(deserialize_with = "given")]
    pub leave: Option<Ms>,
    #[serde(deserialize_with = "said")]
    pub keep_ums: Option<bool>,
    #[serde(deserialize_with = "said")]
    pub text: Option<String>,
    #[serde(flatten)]
    pub style: Style,
    #[serde(deserialize_with = "percent")]
    pub percent: Option<u32>,
    #[serde(deserialize_with = "given")]
    pub fade: Option<Ms>,
    #[serde(deserialize_with = "percent")]
    pub focus: Option<u32>,
    #[serde(deserialize_with = "said")]
    pub whole: Option<bool>,
    #[serde(deserialize_with = "said")]
    pub shape: Option<String>,
    #[serde(deserialize_with = "said")]
    pub fps: Option<u32>,
    #[serde(deserialize_with = "said")]
    pub languages: Option<Vec<String>>,
    #[serde(deserialize_with = "said")]
    pub language: Option<String>,
    #[serde(deserialize_with = "said")]
    pub line: Option<String>,
}

/// What a model has to send.
pub fn schema() -> Value {
    let time = |what: &str| json!({ "type": "number", "description": format!("{what} In seconds, such as 62.5.") });
    let text = |what: &str| json!({ "type": "string", "description": what });
    let one_of = |what: &str, all: &[&str]| json!({ "type": "string", "enum": all, "description": what });
    let shapes: Vec<&str> = SHAPES.iter().map(|s| s.0).collect();
    json!({
        "type": "object",
        "properties": {
            "do": {
                "type": "string",
                "enum": ["keep", "remove", "tighten", "split", "trim", "move", "add", "title", "sound", "volume", "frame", "shape", "subtitles", "line"],
                "description": "keep: only from–to of the film stays, or only `parts`. remove: takes out from–to, or the thing with this id. tighten: cuts pauses and ums, everywhere or from–to. split: parts a clip at `at`. trim: gives the clip with this id another from–to of its file. move: puts a clip, title or sound at `at`. add: puts a file (from–to of it) into the film, at the end or at `at`. title: words over the film from–to; with the id of a title it changes that one. sound: music or a sound under the film from `at` on; with its id it changes that one. volume: `percent` for a clip or sound. frame: what stays in view of a clip when its sides are cut off. shape: the format of the film. subtitles: `languages` that are shown, none turns them off. line: corrects the text of a line."
            },
            "id": text("Of a clip (c1), title (t2) or sound (s3)."),
            "file": text("The letter of a file."),
            "from": time("The beginning."),
            "to": time("The end."),
            "at": time("A moment of the film."),
            "parts": { "type": "array", "items": { "type": "object", "properties": { "from": time("The beginning."), "to": time("The end.") }, "required": ["from", "to"] }, "description": "For keep." },
            "longer_than": { "type": "number", "description": "For tighten: pauses of more than so many seconds are cut. Usually 0.5." },
            "leave": { "type": "number", "description": "For tighten: so many seconds of a pause stay. Usually 0.25." },
            "keep_ums": { "type": "boolean", "description": "For tighten: true if only the pauses are to go. Otherwise ums are cut as well." },
            "text": text("The words of a title or of a line."),
            "place": one_of("Of a title or of the subtitles.", &["top", "middle", "bottom"]),
            "size": one_of("Of a title or of the subtitles.", &["small", "normal", "large"]),
            "look": one_of("Plain letters with a dark line around them, or on a dark box.", &["plain", "box"]),
            "colour": text("Of the letters, such as #ffd400."),
            "percent": { "type": "integer", "description": "How loud: 100 is as it was recorded, 0 is silent." },
            "fade": { "type": "number", "description": "So many seconds a sound takes to become quiet at its end." },
            "focus": { "type": "integer", "description": "Where the main thing is, in percent from the left. It stays in view." },
            "whole": { "type": "boolean", "description": "True: nothing is cut off, and the empty sides show the same picture blurred." },
            "shape": one_of("tall is for telephones (9:16).", &shapes),
            "fps": { "type": "integer", "enum": RATES, "description": "Pictures a second." },
            "languages": { "type": "array", "items": { "type": "string" }, "description": "Codes such as en or ms. One that is not there yet is translated." },
            "language": text("For line. Usually the one that is spoken."),
            "line": text("For line: its name, such as a3.")
        },
        "required": ["do"]
    })
}

/// The film before the changes: when each of its clips began.
struct Then(Vec<(Clip, Ms)>);

impl Then {
    /// The parts of the clips that were seen from here to there.
    fn pieces(&self, from: Ms, to: Ms) -> Vec<(String, Ms, Ms)> {
        let overlap = self.0.iter().filter_map(|(c, start)| {
            let (a, b) = (from.max(*start), to.min(start + c.long()));
            (a < b).then(|| (c.id.clone(), c.from + a - start, c.from + b - start))
        });
        overlap.collect()
    }
    /// Where this moment is now. If it is gone: where the film goes on after it.
    fn now(&self, cut: &Cut, time: Ms) -> Ms {
        let Some(n) = self.0.iter().rposition(|(_, start)| *start <= time) else { return 0 };
        let (clip, start) = &self.0[n];
        let inside = clip.from + time - start;
        let now: Vec<(&Clip, Ms)> = cut.clips.iter().zip(cut.starts()).collect();
        let of = |root: &str, from: Ms| {
            let mut all: Vec<&(&Clip, Ms)> = now.iter().filter(|(c, _)| c.root == root && c.to > from).collect();
            all.sort_by_key(|(c, _)| c.from);
            all.first().map(|(c, start)| start + (from - c.from).max(0))
        };
        of(&clip.id, inside)
            .or_else(|| self.0[n + 1..].iter().find_map(|(c, _)| of(&c.id, Ms::MIN / 2)))
            .unwrap_or_else(|| cut.long())
    }
}

/// Takes a part of a clip out, as it is numbered in its file.
fn take_piece(cut: &mut Cut, (root, from, to): &(String, Ms, Ms)) {
    for n in (0..cut.clips.len()).rev() {
        let start = cut.starts()[n];
        let c = &cut.clips[n];
        let (a, b) = ((*from).max(c.from), (*to).min(c.to));
        if c.root == *root && a < b {
            let (a, b) = (start + a - c.from, start + b - c.from);
            cut.take_out(a, b);
        }
    }
}

fn list<'a>(all: impl Iterator<Item = &'a String>) -> String {
    let all: Vec<&str> = all.map(String::as_str).collect();
    if all.is_empty() { "none".into() } else { all.join(", ") }
}

fn colour(text: &str) -> Result<String, String> {
    let digits = text.trim().trim_start_matches('#').to_lowercase();
    let known = [
        ("white", "ffffff"),
        ("yellow", "ffd400"),
        ("black", "000000"),
        ("red", "ff3b30"),
        ("green", "34c759"),
        ("blue", "0a84ff"),
        ("orange", "ff9500"),
        ("pink", "ff2d92"),
    ];
    let digits = known.iter().find(|k| k.0 == digits).map_or(digits, |k| k.1.to_string());
    if digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!("#{digits}"));
    }
    Err(format!("\"{text}\" is no colour. Write it like #ffd400"))
}

/// Whether so much would be cut off that it is better to show the whole picture.
pub fn better_whole(file: &File, width: u32, height: u32) -> bool {
    let of = |w: u32, h: u32| f64::from(w.max(1)) / f64::from(h.max(1));
    of(file.width, file.height) < of(width, height) * 0.75
}

struct Work<'a> {
    cut: Cut,
    files: &'a [File],
    then: Then,
}

type Said = Result<String, String>;

/// Does all of it, or says why something of it cannot be done. The sentences tell what has happened.
pub fn apply(cut: &Cut, files: &[File], wishes: &[Wish]) -> Result<(Cut, Vec<String>), String> {
    if wishes.is_empty() {
        return Err("There is no change in it.".into());
    }
    let mut cut = cut.clone();
    for clip in &mut cut.clips {
        clip.root.clone_from(&clip.id);
    }
    let then = Then(cut.clips.iter().cloned().zip(cut.starts()).collect());
    let mut work = Work { cut, files, then };
    // What is placed over the film is placed over the finished one.
    let placed = |w: &&Wish| matches!(w.act.as_str(), "title" | "sound");
    let (last, first): (Vec<&Wish>, Vec<&Wish>) = wishes.iter().partition(placed);
    let mut said = Vec::new();
    for wish in first.into_iter().chain(last) {
        said.push(work.one(wish).map_err(|e| {
            let n = wishes.iter().position(|w| std::ptr::eq(w, wish)).unwrap_or(0) + 1;
            if wishes.len() > 1 {
                format!("Change {n} ({}): {e}. Nothing was changed.", wish.act)
            } else {
                format!("{e}.")
            }
        })?);
    }
    work.cut.tidy(files);
    for clip in &mut work.cut.clips {
        clip.root.clear();
    }
    Ok((work.cut, said))
}

impl<'a> Work<'a> {
    fn file(&self, name: Option<&str>) -> Result<&'a File, String> {
        let name = name.ok_or("Say which file")?;
        let is = |f: &&File| f.letter == name || f.name.eq_ignore_ascii_case(name);
        self.files.iter().find(is).ok_or_else(|| {
            format!("There is no file {name}. The files are {}", list(self.files.iter().map(|f| &f.letter)))
        })
    }
    fn clip(&self, id: &str) -> Result<usize, String> {
        let found = self.cut.clips.iter().position(|c| c.id == id);
        found.ok_or_else(|| {
            format!("There is no clip {id}. The clips are {}", list(self.cut.clips.iter().map(|c| &c.id)))
        })
    }
    fn stretch(&self, wish: &Wish) -> Result<(Ms, Ms), String> {
        let end = self.then.0.last().map_or(0, |(c, start)| start + c.long());
        let (from, to) = (wish.from.unwrap_or(0), wish.to.unwrap_or(end).min(end));
        if from >= to {
            return Err(format!("From {} to {} is nothing. The film is {} long", show(from), show(to), show(end)));
        }
        Ok((from, to))
    }

    fn one(&mut self, w: &Wish) -> Said {
        match w.act.as_str() {
            "keep" => self.keep(w),
            "remove" => self.remove(w),
            "tighten" => self.tighten(w),
            "split" => self.split(w),
            "trim" => self.trim(w),
            "move" => self.shift(w),
            "add" => self.add(w),
            "title" => self.title(w),
            "sound" => self.sound(w),
            "volume" => self.volume(w),
            "frame" => self.frame(w),
            "shape" => self.shape(w),
            "subtitles" => self.subtitles(w),
            "line" => self.line(w),
            other => Err(format!("There is no change \"{other}\"")),
        }
    }

    fn keep(&mut self, w: &Wish) -> Said {
        let mut parts = Vec::new();
        let own = Part { from: w.from, to: w.to };
        let own = if own.from.is_some() || own.to.is_some() { std::slice::from_ref(&own) } else { &[] };
        for p in w.parts.as_deref().filter(|p| !p.is_empty()).unwrap_or(own) {
            parts.push(self.stretch(&Wish { from: p.from, to: p.to, ..Default::default() })?);
        }
        if parts.is_empty() {
            return Err("Say which parts stay (parts)".into());
        }
        parts.sort_unstable();
        let mut at = 0;
        for (from, to) in &parts {
            self.take(at, *from);
            at = at.max(*to);
        }
        self.take(at, Ms::MAX / 2);
        let parts: Vec<String> = parts.iter().map(|(a, b)| format!("{}–{}", show(*a), show(*b))).collect();
        Ok(format!("Left only {}", parts.join(" and ")))
    }

    fn take(&mut self, from: Ms, to: Ms) {
        for piece in self.then.pieces(from, to) {
            take_piece(&mut self.cut, &piece);
        }
    }

    fn remove(&mut self, w: &Wish) -> Said {
        if w.from.is_none() && w.to.is_none() {
            let id = w.id.as_deref().ok_or("Say from when to when, or the id of what is to go")?;
            if let Some(n) = self.cut.titles.iter().position(|t| t.id == id) {
                return Ok(format!("Took out the title \"{}\"", self.cut.titles.remove(n).text));
            }
            if let Some(n) = self.cut.sounds.iter().position(|s| s.id == id) {
                self.cut.sounds.remove(n);
                return Ok(format!("Took out the sound {id}"));
            }
            let n = self.clip(id)?;
            let start = self.cut.starts()[n];
            let long = self.cut.clips[n].long();
            self.cut.take_out(start, start + long);
            return Ok(format!("Took out the clip {id}, {}", show(long)));
        }
        let (from, to) = self.stretch(w)?;
        self.take(from, to);
        Ok(format!("Took out {}–{}", show(from), show(to)))
    }

    fn tighten(&mut self, w: &Wish) -> Said {
        let (longer, leave) = (w.longer_than.unwrap_or(PAUSE).max(LEAST), w.leave.unwrap_or(LEAVE));
        let half = leave.min(longer) / 2;
        let ums = !w.keep_ums.unwrap_or(false);
        let within = if w.from.is_some() || w.to.is_some() {
            let (from, to) = self.stretch(w)?;
            Some(self.then.pieces(from, to))
        } else {
            None
        };
        let before = self.cut.long();
        let (mut pauses, mut sounds, mut unread) = (0, 0, Vec::new());
        for n in (0..self.cut.clips.len()).rev() {
            let (clip, start) = (self.cut.clips[n].clone(), self.cut.starts()[n]);
            let Some(file) = self.files.iter().find(|f| f.letter == clip.file).filter(|f| f.sound) else { continue };
            if ums && file.spoken.is_none() && !unread.contains(&file.letter) {
                unread.push(file.letter.clone());
            }
            let words = file.spoken.iter().flat_map(|s| &s.words).filter(|w| ums && w.um).map(|w| (w.from, w.to, true));
            let mut silent: Vec<(Ms, Ms, bool)> = file.quiet.iter().map(|q| (q.0, q.1, false)).chain(words).collect();
            silent.retain_mut(|s| {
                (s.0, s.1) = (s.0.max(clip.from), s.1.min(clip.to));
                s.0 < s.1
            });
            silent.sort_unstable();
            // Silence, an "um" and silence again are one pause.
            let mut runs: Vec<Vec<(Ms, Ms, bool)>> = Vec::new();
            for s in silent {
                match runs.last_mut() {
                    Some(run) if s.0 - run.iter().map(|r| r.1).max().unwrap_or(0) <= 30 => run.push(s),
                    _ => runs.push(vec![s]),
                }
            }
            for run in runs.iter().rev() {
                let (a, b) = (run[0].0, run.iter().map(|r| r.1).max().unwrap_or(0));
                let um = |r: &&(Ms, Ms, bool)| r.2;
                let (first, last) = (run.iter().find(um).map(|r| r.0), run.iter().rfind(um).map(|r| r.1));
                let mut out = if b - a > longer {
                    // At the border of a clip nobody speaks on the other side.
                    let from = if a <= clip.from { a } else { a + half };
                    let to = if b >= clip.to { b } else { b - half };
                    (from.min(first.unwrap_or(from)), to.max(last.unwrap_or(to)))
                } else if let (Some(first), Some(last)) = (first, last) {
                    (first, last)
                } else {
                    continue;
                };
                if let Some(within) = &within {
                    let Some(p) = within.iter().find(|p| p.0 == clip.root && p.1 < out.1 && out.0 < p.2) else {
                        continue;
                    };
                    out = (out.0.max(p.1), out.1.min(p.2));
                }
                pauses += usize::from(b - a > longer);
                sounds += run.iter().filter(um).count();
                self.cut.take_out(start + out.0 - clip.from, start + out.1 - clip.from);
            }
        }
        let many = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        let mut said = match (pauses, sounds) {
            (0, 0) => "Found no pause and no um that would have to go".to_string(),
            (p, 0) => format!("Cut {}, {} s in all", many(p, "pause"), seconds(before - self.cut.long())),
            (0, s) => format!("Took out {}, {} s in all", many(s, "um"), seconds(before - self.cut.long())),
            (p, s) => format!(
                "Cut {} and {}, {} s in all",
                many(p, "pause"),
                many(s, "um"),
                seconds(before - self.cut.long())
            ),
        };
        if !unread.is_empty() {
            said.push_str(&format!(
                ". Ums were not looked for in {}, because its words are not written down yet",
                unread.join(", ")
            ));
        }
        Ok(said)
    }

    fn split(&mut self, w: &Wish) -> Said {
        let at = w.at.or(w.from).ok_or("Say where (at)")?;
        let now = self.then.now(&self.cut, at);
        if !self.cut.split(now) {
            return Err(format!("There is nothing to part at {}", show(at)));
        }
        Ok(format!("Parted the clip at {}", show(at)))
    }

    fn trim(&mut self, w: &Wish) -> Said {
        let id =
            w.id.as_deref().ok_or("Say the id of the clip. If only a part of the film is to stay, that is keep")?;
        if let Some(t) = self.cut.titles.iter_mut().find(|t| t.id == id) {
            (t.from, t.to) = (w.from.unwrap_or(t.from), w.to.unwrap_or(t.to));
            return if t.to - t.from >= LEAST {
                Ok(format!("The title stands from {} to {}", show(t.from), show(t.to)))
            } else {
                Err("The end has to come after the beginning".into())
            };
        }
        if let Some(s) = self.cut.sounds.iter_mut().find(|s| s.id == id) {
            (s.from, s.to) = (w.from.unwrap_or(s.from), w.to.or(s.to));
            return if s.to.is_none_or(|to| to - s.from >= LEAST) {
                Ok(format!("Changed which part of {id} is heard"))
            } else {
                Err("The end has to come after the beginning".into())
            };
        }
        let n = self.clip(id)?;
        let old = self.cut.clips[n].clone();
        let file = self.file(Some(&old.file))?;
        let end = if file.kind == Kind::Picture { Ms::MAX / 2 } else { file.long };
        let (from, to) = (w.from.unwrap_or(old.from), w.to.unwrap_or(old.to).min(end));
        if to - from < LEAST {
            return Err(format!(
                "From {} to {} is nothing. The file is {} long",
                show(from),
                show(to),
                show(file.long)
            ));
        }
        let start = self.cut.starts()[n];
        if from >= old.to || to <= old.from {
            self.cut.make_room(start + old.long(), to - from - old.long());
            (self.cut.clips[n].from, self.cut.clips[n].to) = (from, to);
        } else {
            if to < old.to {
                self.cut.take_out(start + to - old.from, start + old.long());
            } else {
                self.cut.clips[n].to = to;
                self.cut.make_room(start + old.long(), to - old.to);
            }
            if from > old.from {
                self.cut.take_out(start, start + from - old.from);
            } else {
                self.cut.clips[n].from = from;
                self.cut.make_room(start, old.from - from);
            }
        }
        Ok(format!("The clip {id} shows {}–{} of its file", show(from), show(to)))
    }

    fn shift(&mut self, w: &Wish) -> Said {
        let (id, at) =
            (w.id.as_deref().ok_or("Say the id of what is to move")?, w.at.or(w.from).ok_or("Say where to (at)")?);
        if let Some(t) = self.cut.titles.iter_mut().find(|t| t.id == id) {
            (t.from, t.to) = (at, at + t.to - t.from);
            return Ok(format!("The title stands from {} on", show(at)));
        }
        if let Some(s) = self.cut.sounds.iter_mut().find(|s| s.id == id) {
            s.at = at;
            return Ok(format!("The sound {id} begins at {}", show(at)));
        }
        let n = self.clip(id)?;
        let mut to = self.then.now(&self.cut, at);
        let (start, clip) = (self.cut.starts()[n], self.cut.clips[n].clone());
        let end = start + clip.long();
        // What lies over this clip goes with it.
        let mut titles: Vec<Title> = Vec::new();
        self.cut.titles.retain(|t| {
            let mine = t.from >= start && t.to <= end;
            if mine {
                titles.push(t.clone());
            }
            !mine
        });
        self.cut.take_out(start, end);
        if to >= end {
            to -= clip.long();
        } else if to > start {
            to = start;
        }
        let (n, at_now) = self.border(to);
        self.cut.make_room(at_now, clip.long());
        for t in &mut titles {
            (t.from, t.to) = (t.from - start + at_now, t.to - start + at_now);
        }
        self.cut.titles.extend(titles);
        self.cut.clips.insert(n, clip);
        Ok(format!("The clip {id} begins at {}", show(at_now)))
    }

    /// The place between two clips that is nearest to this moment: the number of the clip after it, and when that is.
    fn border(&self, time: Ms) -> (usize, Ms) {
        let mut all: Vec<Ms> = self.cut.starts();
        all.push(self.cut.long());
        let n = (0..all.len()).min_by_key(|n| (all[*n] - time).abs()).unwrap_or(0);
        (n, all[n])
    }

    fn add(&mut self, w: &Wish) -> Said {
        let file = self.file(w.file.as_deref())?.clone();
        if file.kind == Kind::Sound {
            return self.sound(w);
        }
        let end = if file.kind == Kind::Picture { Ms::MAX / 2 } else { file.long };
        let from = w.from.unwrap_or(0);
        let to = w.to.unwrap_or(if file.kind == Kind::Picture { from + PICTURE } else { file.long }).min(end);
        if to - from < LEAST {
            return Err(format!(
                "From {} to {} is nothing. The file is {} long",
                show(from),
                show(to),
                show(file.long)
            ));
        }
        let now = w.at.map_or_else(|| self.cut.long(), |at| self.then.now(&self.cut, at));
        self.cut.split(now);
        let (n, at) = self.border(now);
        self.cut.make_room(at, to - from);
        let id = self.cut.name('c');
        let whole = better_whole(&file, self.cut.width, self.cut.height);
        let said = format!("Put {} in at {} as {id}", file.name, show(at));
        let clip = Clip {
            id,
            file: file.letter,
            from,
            to,
            volume: full(),
            focus: w.focus,
            whole: w.whole.unwrap_or(whole),
            root: String::new(),
        };
        self.cut.clips.insert(n, clip);
        Ok(said)
    }

    fn title(&mut self, w: &Wish) -> Said {
        let known = w.id.as_ref().and_then(|id| self.cut.titles.iter().position(|t| t.id == *id));
        let long = self.cut.long();
        let tint = w.style.colour.as_deref().map(colour).transpose()?;
        let mut title = match known {
            Some(n) => self.cut.titles[n].clone(),
            None => {
                let from = w.from.or(w.at).unwrap_or(0);
                let text = w.text.clone().ok_or("Say what the title is (text)")?;
                Title {
                    id: String::new(),
                    text,
                    from,
                    to: from + TITLE,
                    place: Place::Middle,
                    size: Size::Large,
                    look: Look::Plain,
                    colour: white(),
                }
            }
        };
        title.text = w.text.clone().unwrap_or(title.text);
        title.from = w.from.unwrap_or(title.from);
        title.to = w.to.unwrap_or(title.to).min(long);
        title.place = w.style.place.unwrap_or(title.place);
        title.size = w.style.size.unwrap_or(title.size);
        title.look = w.style.look.unwrap_or(title.look);
        title.colour = tint.unwrap_or(title.colour);
        if title.to - title.from < LEAST {
            return Err(format!(
                "From {} to {} is nothing. The film is {} long",
                show(title.from),
                show(title.to),
                show(long)
            ));
        }
        let said = format!("The title \"{}\" stands from {} to {}", title.text, show(title.from), show(title.to));
        match known {
            Some(n) => self.cut.titles[n] = title,
            None => {
                title.id = self.cut.name('t');
                self.cut.titles.push(title);
            }
        }
        Ok(said)
    }

    fn sound(&mut self, w: &Wish) -> Said {
        let known = w.id.as_ref().and_then(|id| self.cut.sounds.iter().position(|s| s.id == *id));
        let mut sound = match known {
            Some(n) => self.cut.sounds[n].clone(),
            None => {
                let file = self.file(w.file.as_deref())?;
                let speaks = self
                    .cut
                    .clips
                    .iter()
                    .any(|c| c.volume > 0 && self.files.iter().any(|f| f.letter == c.file && f.sound));
                Sound {
                    id: String::new(),
                    file: file.letter.clone(),
                    at: 0,
                    from: 0,
                    to: None,
                    volume: if speaks { UNDER } else { full() },
                    fade: 0,
                }
            }
        };
        if known.is_some() && w.file.is_some() {
            sound.file = self.file(w.file.as_deref())?.letter.clone();
        }
        let file = self.file(Some(&sound.file))?;
        if !file.sound {
            return Err(format!("Nothing is heard in {}", file.name));
        }
        let name = file.name.clone();
        let long = file.long;
        sound.at = w.at.unwrap_or(sound.at);
        sound.from = w.from.unwrap_or(sound.from);
        sound.to = w.to.or(sound.to).filter(|to| *to < long);
        sound.volume = w.percent.unwrap_or(sound.volume).min(LOUDEST);
        sound.fade = w.fade.unwrap_or(sound.fade);
        if sound.to.unwrap_or(long) - sound.from < LEAST {
            return Err(format!(
                "From {} to {} is nothing. The file is {} long",
                show(sound.from),
                show(sound.to.unwrap_or(long)),
                show(long)
            ));
        }
        if sound.at >= self.cut.long() {
            return Err(format!("The film is over at {}", show(self.cut.long())));
        }
        let said = format!("{name} is heard from {} on, at {} %", show(sound.at), sound.volume);
        match known {
            Some(n) => self.cut.sounds[n] = sound,
            None => {
                sound.id = self.cut.name('s');
                self.cut.sounds.push(sound);
            }
        }
        Ok(said)
    }

    /// The clips that are meant: one, or all of them.
    fn meant(&self, id: Option<&str>) -> Result<Vec<usize>, String> {
        match id.filter(|id| *id != "all") {
            Some(id) => Ok(vec![self.clip(id)?]),
            None => Ok((0..self.cut.clips.len()).collect()),
        }
    }

    fn volume(&mut self, w: &Wish) -> Said {
        let percent = w.percent.ok_or("Say how loud (percent)")?.min(LOUDEST);
        if let Some(s) = self.cut.sounds.iter_mut().find(|s| w.id.as_ref() == Some(&s.id)) {
            s.volume = percent;
            return Ok(format!("{} is heard at {percent} %", s.id));
        }
        for n in self.meant(w.id.as_deref())? {
            self.cut.clips[n].volume = percent;
        }
        Ok(format!(
            "{} at {percent} %",
            w.id.as_ref().map_or("All clips are heard".into(), |id| format!("{id} is heard"))
        ))
    }

    fn frame(&mut self, w: &Wish) -> Said {
        if w.focus.is_none() && w.whole.is_none() {
            return Err("Say what stays in view (focus), or that it is shown whole".into());
        }
        for n in self.meant(w.id.as_deref())? {
            let clip = &mut self.cut.clips[n];
            if let Some(focus) = w.focus {
                (clip.focus, clip.whole) = (Some(focus.min(100)), false);
            }
            clip.whole = w.whole.unwrap_or(clip.whole);
        }
        Ok(format!("Changed what is seen of {}", w.id.as_deref().unwrap_or("all clips")))
    }

    fn shape(&mut self, w: &Wish) -> Said {
        if w.shape.is_none() && w.fps.is_none() {
            return Err("Say which shape".into());
        }
        if let Some(fps) = w.fps {
            if !RATES.contains(&fps) {
                return Err(format!("A film has {} pictures a second", RATES.map(|r| r.to_string()).join(", ")));
            }
            self.cut.fps = fps;
        }
        if let Some(name) = &w.shape {
            let found = SHAPES.iter().find(|s| s.0 == name || format!("{}x{}", s.1, s.2) == *name);
            let (_, width, height) = found.ok_or_else(|| {
                format!("There is no shape {name}. The shapes are {}", SHAPES.map(|s| s.0).join(", "))
            })?;
            (self.cut.width, self.cut.height) = (*width, *height);
            for clip in &mut self.cut.clips {
                if let Some(file) = self.files.iter().find(|f| f.letter == clip.file) {
                    clip.whole = better_whole(file, *width, *height);
                }
            }
        }
        Ok(format!("The film is {} × {} with {} pictures a second", self.cut.width, self.cut.height, self.cut.fps))
    }

    fn subtitles(&mut self, w: &Wish) -> Said {
        let tint = w.style.colour.as_deref().map(colour).transpose()?;
        if let Some(languages) = &w.languages {
            let mut show: Vec<String> = Vec::new();
            for language in languages.iter().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()) {
                let spoken = self.files.iter().filter_map(|f| f.spoken.as_ref()).any(|s| s.language == language);
                if !spoken && !self.cut.says.contains_key(&language) {
                    return Err(format!("There are no lines in \"{language}\" yet"));
                }
                if !show.contains(&language) {
                    show.push(language);
                }
            }
            self.cut.subtitles.show = show;
        }
        let s = &mut self.cut.subtitles;
        s.place = w.style.place.unwrap_or(s.place);
        s.size = w.style.size.unwrap_or(s.size);
        s.look = w.style.look.unwrap_or(s.look);
        s.colour = tint.unwrap_or_else(|| s.colour.clone());
        Ok(if s.show.is_empty() {
            "There are no subtitles".into()
        } else {
            format!("Subtitles in {}", s.show.join(" and "))
        })
    }

    fn line(&mut self, w: &Wish) -> Said {
        let name = w.line.as_ref().or(w.id.as_ref()).ok_or("Say which line")?;
        let (file, n) = line_of(name, self.files).ok_or_else(|| format!("There is no line {name}"))?;
        let Some(spoken) = &file.spoken else { return Err(format!("There is no line {name}")) };
        let language = w.language.clone().unwrap_or_else(|| spoken.language.clone());
        let text = w.text.as_deref().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let all = self.cut.says.entry(language.clone()).or_default();
        // A correction that says the same as the file, or nothing, is none.
        if text.is_empty() || (language == spoken.language && text == spoken.text(n)) {
            all.remove(name);
        } else {
            all.insert(name.clone(), text);
        }
        if all.is_empty() {
            self.cut.says.remove(&language);
        }
        Ok(format!("Corrected the line {name}"))
    }
}

/// "23.4"
fn seconds(t: Ms) -> String {
    format!("{:.1}", t as f64 / 1_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cut::tests::{cut, parts, video};
    use crate::lines::Spoken;
    use crate::lines::tests::{talk, ums};

    fn wishes(list: Value) -> Vec<Wish> {
        serde_json::from_value(list).unwrap()
    }
    fn done(cut: &Cut, files: &[File], list: Value) -> Cut {
        apply(cut, files, &wishes(list)).unwrap().0
    }
    fn files() -> Vec<File> {
        let (words, quiet) = talk();
        vec![
            File { spoken: Some(Spoken::new("en", words, &quiet, 6_000, &ums())), quiet, ..video("a", 6_000) },
            video("b", 60_000),
            File { kind: Kind::Sound, name: "Song.mp3".into(), ..video("c", 180_000) },
            File { kind: Kind::Picture, sound: false, width: 1_080, height: 1_920, ..video("d", 0) },
        ]
    }

    #[test]
    fn pauses_and_ums_are_cut() {
        let film = cut(&[("a", 0, 6_000)]);
        let (short, said) = apply(&film, &files(), &wishes(json!([{ "do": "tighten" }]))).unwrap();
        // Quiet: 700–2000, then 2480–2880 "umm" 2880–3200 quiet 3200–3480, and from 4800 to the end.
        assert_eq!(parts(&short), [("a", 0, 825), ("a", 1_875, 2_605), ("a", 3_355, 4_925)]);
        assert_eq!(said, ["Cut 3 pauses and 1 um, 2.9 s in all"]);
        assert_eq!(done(&short, &files(), json!([{ "do": "tighten" }])), short, "a second time changes nothing");
        // Only the sound itself, where pauses may stay.
        let ums = done(&film, &files(), json!([{ "do": "tighten", "longer_than": 30 }]));
        assert_eq!(parts(&ums), [("a", 0, 2_880), ("a", 3_200, 6_000)]);
        let left =
            done(&film, &files(), json!([{ "do": "tighten", "keep_ums": true, "from": 1, "to": "0:03", "leave": 0 }]));
        assert_eq!(parts(&left), [("a", 0, 1_000), ("a", 2_000, 6_000)], "only there, and the um stays");
        let (_, said) = apply(&cut(&[("b", 0, 5_000)]), &files(), &wishes(json!([{ "do": "tighten" }]))).unwrap();
        assert!(said[0].starts_with("Found no pause") && said[0].contains("not looked for in b"), "{said:?}");
    }

    #[test]
    fn times_mean_the_film_as_it_was_read() {
        let film = cut(&[("b", 0, 30_000), ("b", 40_000, 50_000)]);
        // Two parts go, and both are named as they stood before.
        let out = done(
            &film,
            &files(),
            json!([{ "do": "remove", "from": 5, "to": 10 }, { "do": "remove", "from": "0:20", "to": "0:35" }]),
        );
        assert_eq!(parts(&out), [("b", 0, 5_000), ("b", 10_000, 20_000), ("b", 45_000, 50_000)]);
        let out = done(
            &film,
            &files(),
            json!([{ "do": "keep", "parts": [{ "from": 28, "to": 32 }, { "from": 2, "to": 4 }] }, { "do": "split", "at": 3 }]),
        );
        assert_eq!(
            parts(&out),
            [("b", 2_000, 3_000), ("b", 3_000, 4_000), ("b", 28_000, 30_000), ("b", 40_000, 42_000)]
        );
        // What is new stays where it was put, also when something around it goes.
        let out = done(
            &film,
            &files(),
            json!([{ "do": "add", "file": "d", "at": 10 }, { "do": "remove", "from": 5, "to": 15 }]),
        );
        assert_eq!(parts(&out), [("b", 0, 5_000), ("d", 0, 4_000), ("b", 15_000, 30_000), ("b", 40_000, 50_000)]);
        assert!(out.clips[1].whole && !out.clips[0].whole, "a tall picture in a wide film");
        // A title belongs to the finished film, in whatever order it is said.
        let out = done(
            &film,
            &files(),
            json!([{ "do": "title", "text": "Best of", "from": 0, "to": 3 }, { "do": "keep", "from": 28, "to": 38 }]),
        );
        assert_eq!((out.long(), out.titles[0].from, out.titles[0].to), (10_000, 0, 3_000));
    }

    #[test]
    fn clips_are_moved_and_trimmed_with_what_lies_over_them() {
        let film = cut(&[("a", 0, 4_000), ("b", 0, 3_000), ("b", 10_000, 12_000)]);
        let film = done(
            &film,
            &files(),
            json!([{ "do": "title", "text": "Two", "from": 4.5, "to": 6 }, { "do": "title", "text": "Three", "from": 7, "to": 9 }, { "do": "sound", "file": "song.mp3" }]),
        );
        assert_eq!(film.sounds[0].volume, UNDER, "somebody speaks");
        let titles = |c: &Cut| c.titles.iter().map(|t| (t.text.clone(), t.from, t.to)).collect::<Vec<_>>();
        let out = done(&film, &files(), json!([{ "do": "move", "id": "c2", "at": 0 }]));
        assert_eq!(parts(&out), [("b", 0, 3_000), ("a", 0, 4_000), ("b", 10_000, 12_000)]);
        assert_eq!(titles(&out), [("Two".into(), 500, 2_000), ("Three".into(), 7_000, 9_000)]);
        let out = done(&film, &files(), json!([{ "do": "move", "id": "c1", "at": "0:09" }]));
        assert_eq!(parts(&out), [("b", 0, 3_000), ("b", 10_000, 12_000), ("a", 0, 4_000)]);
        assert_eq!(titles(&out), [("Two".into(), 500, 2_000), ("Three".into(), 3_000, 5_000)]);
        // Shorter, longer, and another part altogether.
        let out = done(&film, &files(), json!([{ "do": "trim", "id": "c1", "from": 1, "to": 3 }]));
        assert_eq!(
            (parts(&out)[0], titles(&out)),
            (("a", 1_000, 3_000), vec![("Two".into(), 2_500, 4_000), ("Three".into(), 5_000, 7_000)])
        );
        let out = done(
            &film,
            &files(),
            json!([{ "do": "trim", "id": "c3", "from": 9, "to": 14 }, { "do": "trim", "id": "c1", "to": 99 }]),
        );
        assert_eq!((parts(&out)[0], parts(&out)[2]), (("a", 0, 6_000), ("b", 9_000, 14_000)));
        let out = done(&film, &files(), json!([{ "do": "trim", "id": "c2", "from": 20, "to": 21 }]));
        assert_eq!((parts(&out)[1], titles(&out)[1].1), (("b", 20_000, 21_000), 5_000));
        let out = done(
            &film,
            &files(),
            json!([{ "do": "remove", "id": "c2" }, { "do": "remove", "id": "t5" }, { "do": "volume", "id": "s6", "percent": "35 %" }, { "do": "volume", "percent": 0.5 }]),
        );
        assert_eq!((out.clips.len(), out.titles.len(), out.sounds[0].volume, out.clips[0].volume), (2, 0, 35, 50));
    }

    #[test]
    fn shape_titles_subtitles_and_lines() {
        let film = cut(&[("a", 0, 6_000)]);
        let out = done(
            &film,
            &files(),
            json!([
                { "do": "shape", "shape": "tall", "fps": 60 }, { "do": "frame", "focus": 30 },
                { "do": "subtitles", "languages": ["EN", "en"], "place": "middle", "colour": "yellow" },
                { "do": "line", "line": "a1", "text": " Hello  there. " }, { "do": "line", "line": "a2", "language": "ms", "text": "Hari ini." },
                // Everything filled in, as small models do.
                { "do": "title", "id": "", "file": "", "text": "Hi", "from": "", "to": null, "place": "", "colour": "", "parts": [], "languages": [] }
            ]),
        );
        assert_eq!((out.width, out.height, out.fps, out.clips[0].focus), (1_080, 1_920, 60, Some(30)));
        assert_eq!(
            (out.subtitles.show.clone(), out.subtitles.place, out.subtitles.colour.as_str()),
            (vec!["en".to_string()], Place::Middle, "#ffd400")
        );
        assert_eq!((out.says["en"]["a1"].as_str(), out.says["ms"]["a2"].as_str()), ("Hello there.", "Hari ini."));
        assert_eq!((out.titles[0].from, out.titles[0].to, out.titles[0].size), (0, 3_000, Size::Large));
        let id = out.titles[0].id.clone();
        let out = done(
            &out,
            &files(),
            json!([{ "do": "title", "id": id, "look": "box" }, { "do": "line", "line": "a1", "text": "Hi there." }, { "do": "subtitles", "languages": ["ms", "en"] }]),
        );
        assert_eq!((out.titles.len(), out.titles[0].look, out.titles[0].text.as_str()), (1, Look::Box, "Hi"));
        assert!(!out.says.contains_key("en"), "as it was heard");
        assert_eq!(
            done(&out, &files(), json!([{ "do": "subtitles", "languages": [] }])).subtitles.show,
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_wrong_change_changes_nothing_and_says_why() {
        let film = cut(&[("a", 0, 6_000)]);
        for (list, why) in [
            (
                json!([{ "do": "remove", "from": 1, "to": 2 }, { "do": "move", "id": "c9", "at": 1 }]),
                "Change 2 (move): There is no clip c9. The clips are c1",
            ),
            (json!([{ "do": "remove" }]), "Say from when to when"),
            (json!([{ "do": "remove", "from": 8, "to": 9 }]), "The film is 0:06.00 long"),
            (json!([{ "do": "add", "file": "z" }]), "The files are a, b, c, d"),
            (json!([{ "do": "sound", "file": "d" }]), "Nothing is heard in d.mp4"),
            (json!([{ "do": "subtitles", "languages": ["fr"] }]), "no lines in \"fr\" yet"),
            (json!([{ "do": "title", "text": "x", "colour": "blurple" }]), "Write it like #ffd400"),
            (json!([{ "do": "shape", "shape": "round" }]), "wide, tall, square, portrait"),
            (json!([{ "do": "line", "line": "a7", "text": "x" }]), "There is no line a7"),
            (json!([{ "do": "dance" }]), "There is no change \"dance\""),
            (json!([]), "There is no change in it"),
        ] {
            let end = apply(&film, &files(), &wishes(list)).unwrap_err();
            assert!(end.contains(why), "{end}");
        }
        assert!(
            serde_json::from_value::<Wish>(json!({ "do": "remove", "from": "soon" }))
                .unwrap_err()
                .to_string()
                .contains("is no time")
        );
        let known = schema();
        for act in known["properties"]["do"]["enum"].as_array().unwrap() {
            let end = apply(&film, &files(), &wishes(json!([{ "do": act }])));
            assert!(!end.is_err_and(|e| e.contains("There is no change")), "{act}");
        }
    }
}
