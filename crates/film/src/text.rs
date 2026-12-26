//! A film as text, so that a model can read what it is made of, what is said in it and what can be seen.

use crate::change::{SHAPES, Wish, apply};
use crate::cut::{Cut, File, Kind};
use crate::lines::shown;
use crate::time::{Ms, plain};
use std::fmt::Write;

/// Clips, lines and scenes that stand in one answer. More can be read from another time on.
const MOST: usize = 120;
/// Letters of what is said in a clip.
const SAID: usize = 90;
/// A shorter silence is not worth a line.
const QUIET: Ms = 500;

fn cut_off(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.into(),
    }
}

fn percent(volume: u32) -> String {
    if volume == 100 { String::new() } else { format!(", at {volume} %") }
}

/// The clips, titles, sounds and subtitles between two moments.
pub fn timeline(name: &str, cut: &Cut, files: &[File], from: Ms, to: Ms) -> String {
    let mut out = String::new();
    let mut add = |line: String| {
        out.push_str(&line);
        out.push('\n');
    };
    let shape =
        SHAPES.iter().find(|s| (s.1, s.2) == (cut.width, cut.height)).map_or(String::new(), |s| format!(" ({})", s.0));
    add(format!(
        "\"{name}\": {} s long, {} × {}{shape}, {} pictures a second. All times are seconds.",
        plain(cut.long()),
        cut.width,
        cut.height,
        cut.fps
    ));
    add("\nFiles".into());
    for f in files {
        let what = match f.kind {
            Kind::Video => format!(
                "video, {} s, {} × {}{}",
                plain(f.long),
                f.width,
                f.height,
                if f.sound { "" } else { ", without sound" }
            ),
            Kind::Picture => format!("picture, {} × {}", f.width, f.height),
            Kind::Sound => format!("sound, {} s", plain(f.long)),
        };
        let words = match &f.spoken {
            Some(s) if s.lines.is_empty() => "; nobody speaks in it".into(),
            Some(s) => format!("; {} lines in {}", s.lines.len(), s.language),
            None if f.sound => "; its words are not written down yet".into(),
            None => String::new(),
        };
        add(format!("{} | {} | {what}{words}", f.letter, f.name));
    }
    if files.is_empty() {
        add("none yet".into());
    }
    add("\nClips: when in the film | id | part of the file | what is said".into());
    let lines = shown(
        cut,
        files,
        &files.iter().filter_map(|f| f.spoken.as_ref()).map(|s| s.language.clone()).collect::<Vec<_>>(),
    );
    let here: Vec<(usize, Ms)> =
        cut.starts().into_iter().enumerate().filter(|(n, s)| *s < to && s + cut.clips[*n].long() > from).collect();
    for (n, start) in here.iter().take(MOST) {
        let c = &cut.clips[*n];
        let end = start + c.long();
        let said: Vec<&str> = lines
            .iter()
            .filter(|l| l.from < end && l.to > *start && (l.from + l.to) / 2 >= *start)
            .take(4)
            .filter_map(|l| l.says.iter().find(|s| !s.is_empty()).map(String::as_str))
            .collect();
        let said = if said.is_empty() { String::new() } else { format!(" | {}", cut_off(&said.join(" "), SAID)) };
        let frame = match (c.whole, c.focus) {
            (true, _) => ", shown whole".to_string(),
            (_, Some(focus)) => format!(", view at {focus} %"),
            _ => String::new(),
        };
        add(format!(
            "{}–{} | {} | {} {}–{}{}{frame}{said}",
            plain(*start),
            plain(end),
            c.id,
            c.file,
            plain(c.from),
            plain(c.to),
            percent(c.volume)
        ));
    }
    if here.len() > MOST {
        let next = here[MOST].1;
        add(format!("{} more clips follow. Read on from {}.", here.len() - MOST, plain(next)));
    }
    if here.is_empty() {
        add("none".into());
    }
    if !cut.titles.is_empty() {
        add("\nTitles".into());
    }
    for t in &cut.titles {
        let style = format!("{:?}, {:?}, {:?}, {}", t.place, t.size, t.look, t.colour).to_lowercase();
        add(format!("{}–{} | {} | \"{}\" ({style})", plain(t.from), plain(t.to), t.id, t.text));
    }
    if !cut.sounds.is_empty() {
        add("\nSounds".into());
    }
    for s in &cut.sounds {
        let end = s.at + cut.heard(s, files);
        add(format!(
            "{}–{} | {} | {} from {} on{}",
            plain(s.at),
            plain(end),
            s.id,
            s.file,
            plain(s.from),
            percent(s.volume)
        ));
    }
    let s = &cut.subtitles;
    let there = if s.show.is_empty() {
        "none".into()
    } else {
        format!("{} ({:?}, {:?}, {:?})", s.show.join(" and "), s.place, s.size, s.look).to_lowercase()
    };
    let _ = write!(out, "\nSubtitles: {there}");
    out
}

/// What is said, line by line, with the pauses between. `each`: with the time of every single word.
pub fn words(cut: &Cut, files: &[File], languages: &[String], from: Ms, to: Ms, each: bool) -> String {
    let all = shown(cut, files, languages);
    let here: Vec<_> = all.iter().filter(|l| l.from < to && l.to > from).collect();
    let mut out = "When in the film (seconds) | line | what is said\n".to_string();
    let mut before = from;
    for l in here.iter().take(MOST) {
        if l.from - before >= QUIET {
            let _ = writeln!(out, "({:.1} s without words)", (l.from - before) as f64 / 1_000.0);
        }
        before = l.to;
        let _ = writeln!(
            out,
            "{}–{} | {} | {}",
            plain(l.from),
            plain(l.to),
            l.line,
            l.says.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" / ")
        );
        if each {
            let _ = writeln!(out, "    {}", single(cut, files, &l.line, l.from, l.to));
        }
    }
    if here.len() > MOST {
        let _ = writeln!(out, "{} more lines follow. Read on from {}.", here.len() - MOST, plain(here[MOST].from));
    }
    if here.is_empty() {
        out = "Nobody says anything there.\n".into();
    }
    // What the change would do is what is left to do.
    if let Ok((_, said)) = apply(cut, files, &[Wish { act: "tighten".into(), ..Default::default() }]) {
        let left =
            said.first().filter(|s| !s.starts_with("Found no")).map(|s| s.replace("Cut ", "").replace("Took out ", ""));
        if let Some(left) = left {
            let _ = write!(out, "\nWhat \"tighten\" would cut in the whole film: {left}");
        }
    }
    out
}

/// "2.00 Today, 3.48 I": the words of a line, with the moment in the film at which each begins.
fn single(cut: &Cut, files: &[File], name: &str, from: Ms, to: Ms) -> String {
    let Some((file, n)) = crate::lines::line_of(name, files) else { return String::new() };
    let Some(spoken) = &file.spoken else { return String::new() };
    let line = spoken.lines[n];
    let mut out = Vec::new();
    for (c, start) in cut
        .clips
        .iter()
        .zip(cut.starts())
        .filter(|(c, start)| c.file == file.letter && *start < to && start + c.long() > from)
    {
        for w in &spoken.words[line.first..line.end] {
            if (c.from..c.to).contains(&((w.from + w.to) / 2)) {
                out.push(format!(
                    "{} {}{}",
                    plain(start + w.from.max(c.from) - c.from),
                    w.text,
                    if w.um { " (um)" } else { "" }
                ));
            }
        }
    }
    out.join(" ")
}

/// What a model has seen, scene by scene.
pub fn scenes(cut: &Cut, files: &[File], from: Ms, to: Ms) -> String {
    let mut out =
        "When in the film (seconds) | clip | what can be seen | where the main thing is, in percent from the left\n"
            .to_string();
    let mut count = 0;
    for (c, start) in cut.clips.iter().zip(cut.starts()) {
        let Some(file) = files.iter().find(|f| f.letter == c.file) else { continue };
        for s in file.scenes.iter().filter(|s| s.from < c.to && s.to > c.from) {
            let (a, b) = (start + s.from.max(c.from) - c.from, start + s.to.min(c.to) - c.from);
            if a >= to || b <= from {
                continue;
            }
            count += 1;
            if count <= MOST {
                let seen = if s.seen.is_empty() { "not looked at yet" } else { &s.seen };
                let focus = s.focus.map_or(String::new(), |f| format!(" | {f}"));
                let _ = writeln!(out, "{}–{} | {} | {seen}{focus}", plain(a), plain(b), c.id);
            }
        }
    }
    if count > MOST {
        let _ = writeln!(out, "{} more scenes follow. Read them with a later from.", count - MOST);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cut::Scene;
    use crate::cut::tests::{cut, video};
    use crate::lines::Spoken;
    use crate::lines::tests::{talk, ums};
    use serde_json::json;

    #[test]
    fn a_model_can_read_all_of_it() {
        let (words_, quiet) = talk();
        let scenes_ = vec![
            Scene { from: 0, to: 3_000, seen: "A woman at a table".into(), focus: Some(40) },
            Scene { from: 3_000, to: 6_000, ..Default::default() },
        ];
        let files = [
            File {
                spoken: Some(Spoken::new("en", words_, &quiet, 6_000, &ums())),
                quiet,
                scenes: scenes_,
                ..video("a", 6_000)
            },
            File { kind: Kind::Sound, name: "song.mp3".into(), ..video("b", 90_000) },
        ];
        let wishes = json!([{ "do": "title", "text": "Hello", "to": 2 }, { "do": "sound", "file": "b" }, { "do": "volume", "id": "c1", "percent": 80 }, { "do": "subtitles", "languages": ["en"] }]);
        let film =
            apply(&cut(&[("a", 0, 6_000)]), &files, &serde_json::from_value::<Vec<Wish>>(wishes).unwrap()).unwrap().0;
        assert_eq!(
            timeline("Talk", &film, &files, 0, Ms::MAX),
            "\"Talk\": 6.00 s long, 1920 × 1080 (wide), 30 pictures a second. All times are seconds.

Files
a | a.mp4 | video, 6.00 s, 1920 × 1080; 2 lines in en
b | song.mp3 | sound, 90.00 s; its words are not written down yet

Clips: when in the film | id | part of the file | what is said
0.00–6.00 | c1 | a 0.00–6.00, at 80 % | Hi there. Today, I show you this.

Titles
0.00–2.00 | t2 | \"Hello\" (middle, large, plain, #ffffff)

Sounds
0.00–6.00 | s3 | b from 0.00 on, at 20 %

Subtitles: en (bottom, normal, plain)"
        );
        assert_eq!(
            words(&film, &files, &["en".into()], 0, Ms::MAX, true),
            "When in the film (seconds) | line | what is said
0.02–1.10 | a1 | Hi there.
    0.02 Hi 0.20 there.
(0.9 s without words)
2.00–5.20 | a2 | Today, I show you this.
    2.00 Today, 2.88 umm, (um) 3.48 I 3.60 show 3.90 you 4.10 this.

What \"tighten\" would cut in the whole film: 3 pauses and 1 um, 2.9 s in all"
        );
        let seen = scenes(&film, &files, 0, Ms::MAX);
        assert!(
            seen.contains("0.00–3.00 | c1 | A woman at a table | 40\n3.00–6.00 | c1 | not looked at yet\n"),
            "{seen}"
        );
        assert!(words(&film, &files, &["en".into()], 5_500, Ms::MAX, false).starts_with("Nobody says anything there."));
    }
}
