//! What is said in a file: its words and when, the lines that subtitles are made of, and which words are only an "um".

use crate::cut::{Cut, File};
use crate::time::Ms;
use serde::{Deserialize, Serialize};

/// Two rows of a subtitle. A sign that is a whole word or a part of one takes the room of two and a half letters.
const WIDEST: f64 = 64.0;
const LONGEST: Ms = 5_500;
/// Two sentences of together no more than this stand in one line.
const SHORT: f64 = 30.0;
/// Whoever is quiet for so long has ended a sentence.
const BREATH: Ms = 700;
/// So much earlier than its word a sound may begin. The times that a model writes down are a little late now and then.
const EARLY: Ms = 500;
/// Where it is quiet for so long before and after, nobody has said anything. A model that hears nothing sometimes writes down
/// what people usually say.
const FAR: Ms = 500;
/// A word lasts no longer than this after its beginning. What is heard then is something else.
const WORD: Ms = 1_500;
/// A line stays for a moment after its last word, and can be read even if it is short.
const LINGERS: Ms = 400;
const READABLE: Ms = 900;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub from: Ms,
    pub to: Ms,
    pub text: String,
    /// Nothing but a sound of thinking.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub um: bool,
}

/// One line of the subtitles: its first word, and the one after its last.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub first: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spoken {
    /// Such as "en" or "ms".
    pub language: String,
    pub words: Vec<Word>,
    pub lines: Vec<Line>,
}

/// Languages that are written without spaces between the words.
fn is_dense(c: char) -> bool {
    matches!(c, '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{2e80}'..='\u{a4cf}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}')
}

fn width(text: &str) -> f64 {
    text.chars()
        .map(|c| {
            if matches!(c, '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{ffef}') {
                2.5
            } else {
                1.0
            }
        })
        .sum()
}

fn join<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for word in words.filter(|w| !w.is_empty()) {
        let close = out.chars().last().is_some_and(is_dense) && word.chars().next().is_some_and(is_dense);
        if !out.is_empty() && !close {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// "Ummm," is written like "umm".
fn plain(word: &str) -> String {
    let mut out: Vec<char> = Vec::new();
    for c in word.to_lowercase().chars().filter(|c| c.is_alphanumeric()) {
        if !out.ends_with(&[c, c]) {
            out.push(c);
        }
    }
    out.into_iter().collect()
}

impl Spoken {
    /// `ums`: what people of this language say while they think.
    pub fn new(language: &str, mut words: Vec<Word>, quiet: &[(Ms, Ms)], long: Ms, ums: &[String]) -> Self {
        let invented = |w: &Word| quiet.iter().any(|q| w.from >= q.0 + FAR && w.to <= q.1 - FAR);
        words.retain(|w| !w.text.trim().is_empty() && !invented(w));
        for w in &mut words {
            w.text = w.text.trim().into();
            let plain = plain(&w.text);
            w.um = !plain.is_empty() && ums.contains(&plain);
        }
        set_right(&mut words, quiet, long);
        let lines = divide(&words);
        Self { language: language.into(), words, lines }
    }
    /// The words of a line as they were said, but without an "um".
    pub fn text(&self, line: usize) -> String {
        self.lines.get(line).map(|l| said(&self.words[l.first..l.end])).unwrap_or_default()
    }
}

fn said(line: &[Word]) -> String {
    join(without_ums(line).iter().map(|w| w.text.as_str()))
}

/// The words of a whole line, with nothing where an "um" was. If one began or ended a sentence, the word beside it does so
/// now: "Um, today" would leave a small letter, and "today, um." no point at the end.
fn without_ums(line: &[Word]) -> Vec<Word> {
    let ends = |text: &str| text.ends_with(['.', '?', '!']);
    let small = |w: &Word| !w.text.starts_with(char::is_uppercase);
    let mut out = line.to_vec();
    let mut before: Option<usize> = None;
    let mut begins = false;
    for n in 0..out.len() {
        if !out[n].um {
            if std::mem::take(&mut begins) {
                let mut all = out[n].text.chars();
                out[n].text = all.next().map(|c| c.to_uppercase().chain(all).collect()).unwrap_or_default();
            }
            before = Some(n);
            continue;
        }
        let um = std::mem::take(&mut out[n].text);
        begins |= um.starts_with(char::is_uppercase) && before.is_none_or(|b| ends(&out[b].text));
        // "So, um... let me see" is one sentence.
        let goes_on = line[n + 1..].iter().find(|w| !w.um).is_some_and(|w| um.ends_with("..") || small(w));
        if let Some(b) = before.filter(|b| ends(&um) && !goes_on && !ends(&out[*b].text)) {
            let bare = out[b].text.trim_end_matches(',').len();
            out[b].text.replace_range(bare.., &um[um.len() - 1..]);
        }
    }
    out
}

/// The model hears words well and their borders less so. Where it is quiet is exact, so a word reaches to the next one or to
/// where it becomes quiet, and the first one after a silence begins where the silence ends.
fn set_right(words: &mut [Word], quiet: &[(Ms, Ms)], long: Ms) {
    words.sort_by_key(|w| w.from);
    let mut before = 0;
    for w in words.iter_mut() {
        let mut from = w.from.clamp(0, long);
        if let Some(q) = quiet.iter().find(|q| q.0 <= from && from < q.1) {
            // It cannot begin in the middle of a silence: it is the sound after it, or the end of the one before.
            from = if q.1 - from <= from - q.0 || q.0 <= before { q.1 } else { from.min(q.0 - 1).max(before) };
        } else if let Some(q) = quiet.iter().rev().find(|q| q.1 <= from)
            && q.0 >= before
            && from - q.1 <= EARLY
        {
            from = q.1;
        }
        w.from = from.max(before).min(long);
        before = w.from + 1;
    }
    for n in 0..words.len() {
        let from = words[n].from;
        let next = words.get(n + 1).map_or(long, |w| w.from);
        let silence = quiet.iter().find(|q| q.0 >= from).map_or(long, |q| q.0);
        let most = words[n].to.max(from + WORD);
        words[n].to = next.min(silence).min(most).max(from + 1);
    }
}

/// Makes lines that one can read: whole sentences, and long ones in parts of about the same length.
fn divide(words: &[Word]) -> Vec<Line> {
    let text = |a: usize, b: usize| width(&join(words[a..b].iter().map(|w| w.text.as_str())));
    let ends = |w: &Word, with: &str| w.text.chars().last().is_some_and(|c| with.contains(c));
    let mut sentences: Vec<Line> = Vec::new();
    let mut first = 0;
    for n in 0..words.len() {
        let pause = words.get(n + 1).map(|next| next.from - words[n].to);
        if pause.is_none_or(|p| p >= BREATH) || ends(&words[n], ".?!。？！…؟।") {
            let one = Line { first, end: n + 1 };
            first = n + 1;
            match sentences.last_mut() {
                Some(l)
                    if words[one.first].from - words[l.end - 1].to < BREATH
                        && text(l.first, one.end) <= SHORT
                        && words[n].to - words[l.first].from <= LONGEST =>
                {
                    l.end = one.end;
                }
                _ => sentences.push(one),
            }
        }
    }
    let mut out = Vec::new();
    for s in sentences {
        let all = text(s.first, s.end);
        let time = words[s.end - 1].to - words[s.first].from;
        let parts = (all / WIDEST).ceil().max((time as f64 / LONGEST as f64).ceil()).max(1.0) as usize;
        let mut first = s.first;
        for left in (2..=parts).rev() {
            // The place that comes nearest to an even share, and one after a comma is worth a detour.
            let share = text(first, s.end) / left as f64;
            let cost = |n: &usize| {
                (text(first, *n) - share).abs()
                    - if ends(&words[*n - 1], ",;:，、；：،") { share / 3.0 } else { 0.0 }
            };
            let Some(at) = (first + 1..s.end).min_by(|a, b| cost(a).total_cmp(&cost(b))) else { break };
            out.push(Line { first, end: at });
            first = at;
        }
        out.push(Line { first, end: s.end });
    }
    out
}

/// A line as it stands in the film, in every language that was asked for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub from: Ms,
    pub to: Ms,
    /// Such as "a3": the third line of the file a.
    pub line: String,
    /// Empty where a language does not have it.
    pub says: Vec<String>,
}

/// The number of the file's line behind a name such as "a3".
pub fn line_of<'a>(name: &str, files: &'a [File]) -> Option<(&'a File, usize)> {
    let digits = name.find(|c: char| c.is_ascii_digit())?;
    let n = name[digits..].parse::<usize>().ok()?.checked_sub(1)?;
    let file = files.iter().find(|f| f.letter == name[..digits])?;
    (n < file.spoken.as_ref()?.lines.len()).then_some((file, n))
}

/// What can be read in the film and when. After a cut only what is still heard is left of a line.
pub fn shown(cut: &Cut, files: &[File], languages: &[String]) -> Vec<Shown> {
    let mut out: Vec<(Shown, Vec<Word>)> = Vec::new();
    for (clip, start) in cut.clips.iter().zip(cut.starts()) {
        let Some(file) = files.iter().find(|f| f.letter == clip.file) else { continue };
        let Some(spoken) = &file.spoken else { continue };
        for (n, line) in spoken.lines.iter().enumerate() {
            // A word belongs to the part of the film in which its middle is.
            let here = |w: &Word| (clip.from..clip.to).contains(&((w.from + w.to) / 2));
            let mut words = without_ums(&spoken.words[line.first..line.end]);
            words.retain(here);
            let (Some(a), Some(b)) = (words.first(), words.last()) else { continue };
            let from = start + a.from.max(clip.from) - clip.from;
            let to = start + b.to.min(clip.to) - clip.from;
            let name = format!("{}{}", file.letter, n + 1);
            match out.last_mut().filter(|(s, _)| s.line == name) {
                // Only something in its middle was cut out.
                Some((s, all)) if all.last().is_some_and(|w| w.from < a.from) => {
                    s.to = to;
                    all.extend(words);
                }
                _ => out.push((Shown { from, to, line: name, says: vec![] }, words)),
            }
        }
    }
    let ends = cut.long();
    let starts: Vec<Ms> = out.iter().skip(1).map(|(s, _)| s.from).chain([ends]).collect();
    let done = out.into_iter().zip(starts).map(|((mut s, words), next)| {
        s.to = (s.to + LINGERS).max(s.from + READABLE).min(next.max(s.from + 1)).min(ends);
        let own = line_of(&s.line, files).and_then(|(f, _)| f.spoken.as_ref()).map(|s| s.language.clone());
        let text = |language: &String| match cut.says.get(language).and_then(|all| all.get(&s.line)) {
            Some(text) => text.clone(),
            None if own.as_ref() == Some(language) => join(words.iter().map(|w| w.text.as_str())),
            None => String::new(),
        };
        s.says = languages.iter().map(text).collect();
        s
    });
    done.filter(|s| s.says.iter().any(|t| !t.trim().is_empty())).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::cut::tests::{cut, video};

    pub fn word(from: Ms, to: Ms, text: &str) -> Word {
        Word { from, to, text: text.into(), um: false }
    }

    pub fn ums() -> Vec<String> {
        ["um", "umm", "uh"].map(String::from).to_vec()
    }

    /// "Hi there. (pause) Today, um, I show you this." with what is quiet around it.
    pub fn talk() -> (Vec<Word>, Vec<(Ms, Ms)>) {
        let words = vec![
            word(20, 200, "Hi"),
            word(200, 420, "there."),
            word(2_160, 2_180, "Today,"),
            word(2_900, 2_950, "umm,"),
            word(3_500, 3_600, "I"),
            word(3_600, 3_900, "show"),
            word(3_900, 4_100, "you"),
            word(4_100, 4_500, "this."),
        ];
        (words, vec![(700, 2_000), (2_480, 2_880), (3_200, 3_480), (4_800, 6_000)])
    }

    #[test]
    fn words_that_nobody_said_are_left_out() {
        let (mut words, quiet) = talk();
        // Into the silence at the end, and into one that is too short to be sure.
        words.extend([word(5_400, 5_450, "Thanks"), word(5_450, 5_480, "for"), word(5_480, 5_500, "watching.")]);
        words.insert(3, word(2_600, 2_700, "well,"));
        let spoken = Spoken::new("en", words, &quiet, 6_000, &ums());
        let said: Vec<&str> = spoken.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(said, ["Hi", "there.", "Today,", "well,", "umm,", "I", "show", "you", "this."]);
    }

    #[test]
    fn words_begin_and_end_with_their_sound() {
        let (words, quiet) = talk();
        let spoken = Spoken::new("en", words, &quiet, 6_000, &ums());
        let times: Vec<(Ms, Ms, bool)> = spoken.words.iter().map(|w| (w.from, w.to, w.um)).collect();
        assert_eq!(
            times,
            [
                (20, 200, false),
                (200, 700, false),
                (2_000, 2_480, false),
                (2_880, 3_200, true),
                (3_480, 3_600, false),
                (3_600, 3_900, false),
                (3_900, 4_100, false),
                (4_100, 4_800, false)
            ]
        );
        // One that is written down in the middle of a silence belongs to the sound that is nearer.
        let late = Spoken::new(
            "en",
            vec![word(100, 900, "One"), word(1_100, 1_200, "two"), word(1_900, 1_950, "three")],
            &[(1_000, 2_000)],
            9_000,
            &[],
        );
        let times: Vec<(Ms, Ms)> = late.words.iter().map(|w| (w.from, w.to)).collect();
        assert_eq!(times, [(100, 999), (999, 1_000), (2_000, 3_500)], "and music after the last word is not a word");
    }

    #[test]
    fn lines_can_be_read() {
        let (words, quiet) = talk();
        let spoken = Spoken::new("en", words, &quiet, 6_000, &ums());
        assert_eq!([spoken.text(0), spoken.text(1), spoken.text(2)], ["Hi there.", "Today, I show you this.", ""]);
        // A long sentence becomes parts of the same length, and one ends at the comma.
        let long = "If you have ever wondered how bread gets its crust, then this is the video for you because we bake three of them today and compare what comes out.";
        let words: Vec<Word> =
            long.split(' ').enumerate().map(|(n, w)| word(n as Ms * 250, n as Ms * 250 + 250, w)).collect();
        let spoken = Spoken::new("en", words, &[], 60_000, &[]);
        let lines: Vec<String> = (0..spoken.lines.len()).map(|n| spoken.text(n)).collect();
        assert_eq!(lines.join(" "), long);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].ends_with("crust,") && lines.iter().all(|l| (30..=64).contains(&l.len())), "{lines:?}");
        // No spaces where a language has none, and its signs need more room.
        let signs: Vec<Word> = "今天 我们 来 做 面包 。 然后 比较 一下"
            .split(' ')
            .enumerate()
            .map(|(n, w)| word(n as Ms * 300, n as Ms * 300 + 300, w))
            .collect();
        let spoken = Spoken::new("zh", signs, &[], 60_000, &[]);
        assert_eq!([spoken.text(0), spoken.text(1)], ["今天我们来做面包。", "然后比较一下"]);
        assert_eq!(
            said(&[Word { um: true, ..word(0, 1, "Um,") }, word(1, 2, "so,"), Word { um: true, ..word(2, 3, "uh.") }]),
            "So."
        );
    }

    #[test]
    fn an_um_in_the_middle_leaves_whole_sentences() {
        for (heard, reads) in [
            ("Hi there. Um, today we bake.", "Hi there. Today we bake."),
            ("We bake, um. Then we eat.", "We bake. Then we eat."),
            ("So, um... let me see.", "So, let me see."),
            ("So, Um, let me see.", "So, let me see."),
            ("Really? Um. Yes, umm, uh!", "Really? Yes!"),
            ("Um, uh, we bake", "We bake"),
            ("Um. Uh.", ""),
        ] {
            let words =
                heard.split(' ').enumerate().map(|(n, w)| word(n as Ms * 200, n as Ms * 200 + 200, w)).collect();
            let spoken = Spoken::new("en", words, &[], 9_000, &ums());
            let lines: Vec<String> = (0..spoken.lines.len()).map(|n| spoken.text(n)).collect();
            assert_eq!(lines.join(" ").trim(), reads, "{heard}");
        }
    }

    #[test]
    fn subtitles_follow_the_cuts() {
        let (words, quiet) = talk();
        let files =
            [File { spoken: Some(Spoken::new("en", words, &quiet, 6_000, &ums())), quiet, ..video("a", 6_000) }];
        let mut film = cut(&[("a", 0, 6_000)]);
        film.says.entry("ms".into()).or_default().insert("a2".into(), "Hari ini saya tunjukkan ini.".into());
        let all = |film: &Cut| -> Vec<(Ms, Ms, String, Vec<String>)> {
            shown(film, &files, &["en".into(), "ms".into()])
                .into_iter()
                .map(|s| (s.from, s.to, s.line, s.says))
                .collect()
        };
        let two = |en: &str, ms: &str| vec![en.to_string(), ms.to_string()];
        assert_eq!(
            all(&film),
            [
                (20, 1_100, "a1".into(), two("Hi there.", "")),
                (2_000, 5_200, "a2".into(), two("Today, I show you this.", "Hari ini saya tunjukkan ini."))
            ]
        );
        // The pause and the "um" are out: one line goes on over the cut.
        film.take_out(2_480, 3_480);
        film.take_out(900, 1_900);
        assert_eq!(film.clips.len(), 3);
        assert_eq!(
            all(&film)[1],
            (1_000, 3_200, "a2".into(), two("Today, I show you this.", "Hari ini saya tunjukkan ini."))
        );
        // Of a line that is cut off only what is heard is left.
        film.take_out(1_700, 99_000);
        assert_eq!(all(&film)[1].3[0], "Today, I");
        // A sentence that began or ended with an "um" is still whole when that is cut out.
        let words = ["Um,", "open", "it", "now,", "uh."];
        let words = words.iter().enumerate().map(|(n, w)| word(n as Ms * 500, n as Ms * 500 + 500, w)).collect();
        let spoken = Some(Spoken::new("en", words, &[], 2_500, &ums()));
        let file = [File { spoken, ..video("a", 2_500) }];
        let en = ["en".to_string()];
        let read = |a, b| shown(&cut(&[("a", a, b)]), &file, &en).remove(0).says.remove(0);
        assert_eq!([read(0, 2_500), read(500, 2_000), read(1_000, 1_500)], ["Open it now.", "Open it now.", "it"]);
        // The same part twice is said twice.
        let mut twice = cut(&[("a", 0, 1_000), ("a", 0, 1_000)]);
        assert_eq!(all(&twice).len(), 2);
        twice.says.entry("en".into()).or_default().insert("a1".into(), "Hello.".into());
        assert_eq!(all(&twice)[0].3[0], "Hello.", "somebody has corrected it");
        assert_eq!(line_of("a2", &files).map(|(f, n)| (f.letter.as_str(), n)), Some(("a", 1)));
        assert!(["a3", "a0", "b1", "a", "", "3"].iter().all(|n| line_of(n, &files).is_none()));
    }
}
