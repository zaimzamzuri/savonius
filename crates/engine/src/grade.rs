//! Marks answers by fixed rules. No model judges another one, and the same answer always gets the same mark.

use domain::chat::{ToolCall, ToolSpec};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// How an answer is checked. Written in config/benchmarks.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// The number after "Answer:".
    Number {
        is: f64,
        #[serde(default)]
        within: f64,
    },
    /// One of these after "Answer:". An answer in capitals has to come in capitals.
    Exact(Vec<String>),
    /// Points for every value that is right, and only half of them when the shape is not the one asked for.
    Json {
        expect: Vec<Expect>,
    },
    /// A query that is run on a throwaway database.
    Sql {
        setup: String,
        rows: Vec<Vec<Value>>,
    },
    /// A regular expression that fits the whole of every "yes" and of no "no".
    Pattern {
        yes: Vec<String>,
        no: Vec<String>,
    },
    /// Points for every rule the text keeps.
    Rules(Vec<Rule>),
    /// Points for every fact that is still there: one word of each group is enough. "without" is one point more.
    Words {
        has: Vec<Vec<String>>,
        #[serde(default)]
        without: Vec<String>,
    },
    Tools(Play),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Expect {
    /// Where it stands, as a JSON Pointer.
    pub at: String,
    pub is: Option<Value>,
    /// The same letter by letter.
    pub exactly: Option<String>,
    /// A text with this in it.
    pub has: Option<String>,
    /// A list of exactly these, in any order.
    pub set: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Lines(usize),
    EachStarts(String),
    WordsPerLine(usize),
    /// A word that is in exactly one line.
    InOneLine(String),
    /// How the last line ends, and no other.
    OnlyLastEnds(String),
    Without(Vec<String>),
    WordsMax(usize),
    Sentences(usize),
    /// Two letters, such as "fr". See LANGUAGES.
    Language(String),
    /// One of these.
    Has(Vec<String>),
    SmallLetters(bool),
}

/// Tools that are not real, and what a right call to them gives back.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Play {
    pub calls: Vec<Planned>,
    /// What the last answer has to say: one word of each group.
    pub answer: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Planned {
    pub tool: String,
    /// What the call has to say. A text, a number or a list as it is, or { any = […] } or { has = "…" }.
    pub args: Map<String, Value>,
    pub gives: String,
    /// What the tool says to other arguments. With this the test is about going on after an error.
    pub otherwise: Option<String>,
    /// Calls with the same word here can be made at the same time.
    pub together: Option<String>,
    /// Fine, but not needed.
    pub allowed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grade {
    /// From 0 to 1.
    pub score: f64,
    /// Everything that was wrong, for a person to read.
    pub faults: Vec<String>,
    /// Only for tests with tools: the marks the score is made of.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, f64>,
    /// It was JSON, or should have been, but not as asked for.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wrong_shape: bool,
}

impl Grade {
    pub fn right() -> Self {
        Self { score: 1.0, ..Default::default() }
    }
    pub fn wrong(why: impl Into<String>) -> Self {
        Self { faults: vec![why.into()], ..Default::default() }
    }
    fn of(points: usize, most: usize, faults: Vec<String>) -> Self {
        Self { score: points as f64 / most.max(1) as f64, faults, ..Default::default() }
    }
    pub fn is_right(&self) -> bool {
        self.score > 0.999
    }
}

/// `form`: the JSON Schema the answer was asked to fit.
pub fn grade(check: &Check, form: Option<&Value>, text: &str) -> Grade {
    match check {
        Check::Number { is, within } => {
            let said = last_word(text);
            let all = numbers(&said);
            // "240 - 205 = 35" ends with the answer, "35 (20 + 15)" starts with it.
            let near = |n: &Vec<f64>| n.iter().any(|v| (v - is).abs() <= within + 1e-9);
            if all.first().is_some_and(near) || all.last().is_some_and(near) {
                Grade::right()
            } else {
                Grade::wrong(format!("The right answer is {is}, not \"{}\".", short(&said, 80)))
            }
        }
        Check::Exact(right) => {
            let given = last_word(text);
            let said = plain(&given);
            let same = |r: &String| {
                let r = plain(r);
                if r == r.to_uppercase() { r == said } else { r.to_lowercase() == said.to_lowercase() }
            };
            if right.iter().any(same) {
                Grade::right()
            } else {
                let first = right.first().map(String::as_str).unwrap_or_default();
                Grade::wrong(format!("The right answer is \"{first}\", not \"{}\".", short(given.trim(), 120)))
            }
        }
        Check::Json { expect } => json_grade(expect, form, text),
        Check::Sql { setup, rows } => match tools::try_query(setup, &code(text), 5) {
            Ok(got) if same_rows(&got, rows) => Grade::right(),
            Ok(got) => {
                Grade::wrong(format!("The query runs, but it gives {} instead of {}.", table(&got), table(rows)))
            }
            Err(e) => Grade::wrong(format!("The query cannot be used: {e}")),
        },
        Check::Pattern { yes, no } => pattern_grade(yes, no, &code(text)),
        Check::Rules(rules) => {
            let text = inside(text);
            let faults: Vec<String> = rules.iter().filter_map(|r| r.broken_by(&text)).collect();
            Grade::of(rules.len() - faults.len(), rules.len(), faults)
        }
        Check::Words { has, without } => {
            let lower = text.to_lowercase();
            let there = |w: &String| lower.contains(&w.to_lowercase());
            let mut faults: Vec<String> = has
                .iter()
                .filter(|group| !group.iter().any(there))
                .map(|group| format!("One of these is missing: {}.", group.join(", ")))
                .collect();
            let left: Vec<&str> = without.iter().filter(|w| there(w)).map(String::as_str).collect();
            if !left.is_empty() {
                faults.push(format!("These should not be there: {}.", left.join(", ")));
            }
            let most = has.len() + usize::from(!without.is_empty());
            // An empty answer has nothing in it that should not be there, which is no merit.
            let points = if text.trim().is_empty() { 0 } else { most - faults.len() };
            Grade::of(points, most, faults)
        }
        Check::Tools(play) => Stage::new(play, &[]).grade(text),
    }
}

// Reading answers --------------------------------------------------------------------------------

static ANSWER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)\banswer\b[*_\s]*:").ok());
static NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"[-−]?\d+(?:[.,'’]\d+)*").ok());

/// What stands after the last "Answer:", or the last line of an answer that forgot to say so.
fn last_word(text: &str) -> String {
    let lines = |t: &str| -> Vec<String> {
        t.lines()
            .map(|l| l.trim().trim_matches(['*', '`', '_', '#']).trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    };
    let after = ANSWER.as_ref().and_then(|r| r.find_iter(text).last()).map(|m| &text[m.end()..]);
    after.and_then(|t| lines(t).into_iter().next()).or_else(|| lines(text).pop()).unwrap_or_default()
}

/// Without decoration, and with the same spaces everywhere.
fn plain(text: &str) -> String {
    let mut text = text.replace(['*', '`', '$'], "");
    if let Some((_, rest)) = text.split_once("\\boxed{") {
        text = rest.trim_end_matches(['}', '.', ' ']).to_string();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ").replace(", ", ",").replace("; ", ";");
    text.trim_matches(['"', '\'', '“', '”']).trim_end_matches('.').trim().to_string()
}

/// Every number in a text, each in all the ways it can be read: "1,234" is twelve hundred to some and one and a bit to others.
fn numbers(text: &str) -> Vec<Vec<f64>> {
    let Some(regex) = NUMBER.as_ref() else { return vec![] };
    let read = |token: &str| -> Vec<f64> {
        let t = token.replace('−', "-").replace(['\'', '’'], "");
        let (dots, commas) = (t.matches('.').count(), t.matches(',').count());
        let as_comma = t.replace('.', "").replace(',', ".");
        let as_dot = t.replace(',', "");
        let both = match (dots, commas) {
            (0, 0) => vec![t],
            // The last sign that appears once is the decimal one.
            (d, c) if d > 0 && c > 0 => vec![if t.rfind(',') > t.rfind('.') { as_comma } else { as_dot }],
            (0, 1) => {
                let digits = t.rsplit(',').next().map_or(0, str::len);
                if digits == 3 { vec![as_comma, as_dot] } else { vec![as_comma] }
            }
            (1, 0) => {
                let digits = t.rsplit('.').next().map_or(0, str::len);
                if digits == 3 { vec![t.clone(), t.replace('.', "")] } else { vec![t] }
            }
            _ => vec![t.replace(['.', ','], "")],
        };
        both.iter().filter_map(|t| t.parse().ok()).collect()
    };
    regex.find_iter(text).map(|m| read(m.as_str())).filter(|v| !v.is_empty()).collect()
}

/// The last code block, or everything when there is none.
fn code(text: &str) -> String {
    let parts: Vec<&str> = text.split("```").collect();
    // Odd pieces are inside the fences. A last fence that was never closed still opens one.
    let block =
        parts.iter().enumerate().filter(|(i, p)| i % 2 == 1 && !p.trim().is_empty()).map(|(_, p)| *p).next_back();
    match block {
        // The first line names the language, unless the code itself starts there.
        Some(block) => match block.split_once('\n') {
            Some((first, rest)) if first.trim().chars().all(|c| c.is_alphanumeric()) => rest.trim().to_string(),
            _ => block.trim().to_string(),
        },
        None => text.trim().trim_matches('`').trim().to_string(),
    }
}

/// Some put every text into a code block.
fn inside(text: &str) -> String {
    let t = text.trim();
    if t.starts_with("```") && t.ends_with("```") { code(t) } else { t.to_string() }
}

pub fn short(text: &str, most: usize) -> String {
    let mut out: String = text.chars().take(most).collect();
    if text.chars().count() > most {
        out.push('…');
    }
    out
}

// JSON -------------------------------------------------------------------------------------------

/// 32 and 32.0 are the same number, and "thursday" is the same day as "Thursday".
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-6 * a.abs().max(1.0),
            _ => false,
        },
        (Value::String(a), Value::String(b)) => plain(a).to_lowercase() == plain(b).to_lowercase(),
        _ => a == b,
    }
}

fn same_set(a: &[Value], b: &[Value]) -> bool {
    a.len() == b.len()
        && a.iter().all(|x| b.iter().any(|y| same(x, y)))
        && b.iter().all(|x| a.iter().any(|y| same(x, y)))
}

fn json_grade(expect: &[Expect], form: Option<&Value>, text: &str) -> Grade {
    let Ok(value) = serde_json::from_str::<Value>(&crate::gateway::bare_json(text)) else {
        let why = format!("This is not JSON: \"{}\"", short(text.trim(), 120));
        return Grade { wrong_shape: true, ..Grade::wrong(why) };
    };
    let mut faults = Vec::new();
    for e in expect {
        let given = value.pointer(&e.at);
        let good = given.is_some_and(|g| {
            e.is.as_ref().is_none_or(|w| same(w, g))
                && e.exactly.as_ref().is_none_or(|w| g.as_str().is_some_and(|g| g.replace("\r\n", "\n") == *w))
                && e.has
                    .as_ref()
                    .is_none_or(|w| g.as_str().is_some_and(|g| g.to_lowercase().contains(&w.to_lowercase())))
                && e.set.as_ref().is_none_or(|w| g.as_array().is_some_and(|g| same_set(w, g)))
        });
        if !good {
            let wanted = match e {
                Expect { is: Some(w), .. } => w.to_string(),
                Expect { exactly: Some(w), .. } => json_text(w),
                Expect { has: Some(w), .. } => format!("something with {}", json_text(w)),
                Expect { set: Some(w), .. } => Value::from(w.clone()).to_string(),
                _ => "something".into(),
            };
            let given = given.map_or("nothing".to_string(), |g| short(&g.to_string(), 80));
            faults.push(format!("{}: {given} instead of {wanted}.", e.at.trim_start_matches('/')));
        }
    }
    let mut grade = Grade::of(expect.len() - faults.len(), expect.len(), faults);
    if let Some(Err(why)) = form.map(|f| tools::schema::check(f, &value)) {
        grade.score /= 2.0;
        grade.wrong_shape = true;
        grade.faults.push(format!("The shape is not the one asked for: {}", short(&why, 300)));
    }
    grade
}

fn json_text(text: &str) -> String {
    Value::from(text).to_string()
}

// Code -------------------------------------------------------------------------------------------

fn same_rows(a: &[Vec<Value>], b: &[Vec<Value>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y)))
}

fn table(rows: &[Vec<Value>]) -> String {
    if rows.is_empty() {
        return "nothing".into();
    }
    let cell = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
    let lines: Vec<String> = rows.iter().take(6).map(|r| r.iter().map(cell).collect::<Vec<_>>().join(" ")).collect();
    format!("\"{}{}\"", lines.join(", "), if rows.len() > 6 { ", …" } else { "" })
}

fn pattern_grade(yes: &[String], no: &[String], code: &str) -> Grade {
    let line = code.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    // Some write it as a program would: /…/ or r"…".
    let line = line.strip_prefix('/').and_then(|l| l.strip_suffix('/')).unwrap_or(line);
    let line = line.strip_prefix("r\"").and_then(|l| l.strip_suffix('"')).unwrap_or(line);
    let regex = match Regex::new(&format!("^(?:{line})$")) {
        Ok(regex) if !line.is_empty() => regex,
        _ => return Grade::wrong(format!("This is not a pattern every engine knows: \"{}\"", short(line, 120))),
    };
    let missed = yes.iter().filter(|t| !regex.is_match(t)).map(|t| format!("It leaves out \"{t}\"."));
    let faults: Vec<String> =
        missed.chain(no.iter().filter(|t| regex.is_match(t)).map(|t| format!("It lets in \"{t}\"."))).collect();
    // A pattern with a hole is no use, however small the hole is.
    Grade { score: if faults.is_empty() { 1.0 } else { 0.0 }, faults, ..Default::default() }
}

// Rules ------------------------------------------------------------------------------------------

/// Small words that are in almost every text of a language and in few of the others.
const LANGUAGES: [(&str, &str); 6] = [
    ("en", "the and of to in is are for with that it on as by this"),
    (
        "fr",
        "le la les l des et de d un une pour dans que qui est sont du au aux en sur avec plus par ce ces leur leurs elles ils",
    ),
    ("es", "el la los las de del y que en un una por para con es son se su sus más al lo como"),
    ("de", "der die das und ist sind ein eine einen den dem des zu mit für auf im von nicht auch sie es"),
    ("ms", "yang dan di ke dari untuk dengan ini itu tidak adalah akan pada anda kami boleh ada"),
    ("pt", "o a os as de do da dos das e que em um uma por para com não é são se no na"),
];

/// Letters that belong to a language alone, or nearly so.
const SCRIPTS: [(&str, &[(char, char)]); 7] = [
    ("ar", &[('\u{600}', '\u{6ff}')]),
    ("ja", &[('\u{3040}', '\u{30ff}'), ('\u{4e00}', '\u{9fff}')]),
    ("zh", &[('\u{4e00}', '\u{9fff}')]),
    ("ko", &[('\u{ac00}', '\u{d7af}')]),
    ("hi", &[('\u{900}', '\u{97f}')]),
    ("ru", &[('\u{400}', '\u{4ff}')]),
    ("th", &[('\u{e00}', '\u{e7f}')]),
];

pub fn knows_language(id: &str) -> bool {
    LANGUAGES.iter().any(|l| l.0 == id) || SCRIPTS.iter().any(|s| s.0 == id)
}

fn is_language(id: &str, text: &str) -> bool {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return false;
    }
    if let Some((_, ranges)) = SCRIPTS.iter().find(|s| s.0 == id) {
        let own = letters.iter().filter(|c| ranges.iter().any(|(a, b)| (a..=b).contains(c))).count();
        return own * 5 >= letters.len() * 4;
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    let share = |list: &str| words.iter().filter(|w| list.split(' ').any(|l| l == **w)).count();
    let own = LANGUAGES.iter().find(|l| l.0 == id).map_or(0, |l| share(l.1));
    let best_other = LANGUAGES.iter().filter(|l| l.0 != id).map(|l| share(l.1)).max().unwrap_or(0);
    own * 7 >= words.len() && own > best_other
}

fn many(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Things between spaces that have a letter or a digit in them.
fn words(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.contains(char::is_alphanumeric)).count()
}

fn sentences(text: &str) -> usize {
    let letters: Vec<char> = text.chars().collect();
    let (mut n, mut open) = (0, false);
    for (i, c) in letters.iter().enumerate() {
        let ends = matches!(c, '.' | '!' | '?' | '…' | '؟' | '。' | '！' | '？' | '।' | '۔');
        // The dot in "2.5" or in an address ends nothing.
        let inside = *c == '.' && letters.get(i + 1).is_some_and(|n| n.is_alphanumeric());
        if ends && open && !inside {
            n += 1;
            open = false;
        } else if c.is_alphanumeric() {
            open = true;
        }
    }
    n + usize::from(open)
}

fn has_word(text: &str, word: &str) -> bool {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == word.to_lowercase())
}

impl Rule {
    /// What is wrong, or None.
    fn broken_by(&self, text: &str) -> Option<String> {
        let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
        let lower = text.to_lowercase();
        if lines.is_empty() {
            return Some("There is no text.".into());
        }
        match self {
            Self::Lines(n) => {
                (lines.len() != *n).then(|| format!("It has {} instead of {n}.", many(lines.len(), "line")))
            }
            Self::EachStarts(with) => {
                let bad = lines.iter().find(|l| !l.starts_with(with.as_str()));
                bad.map(|l| format!("This line does not start with \"{with}\": \"{}\"", short(l, 60)))
            }
            Self::WordsPerLine(most) => {
                let bad = lines.iter().find(|l| words(l) > *most);
                bad.map(|l| format!("This line has {} words, and {most} are allowed: \"{}\"", words(l), short(l, 80)))
            }
            Self::InOneLine(word) => {
                let n = lines.iter().filter(|l| has_word(l, word)).count();
                (n != 1).then(|| format!("The word \"{word}\" is in {n} lines instead of one."))
            }
            Self::OnlyLastEnds(with) => {
                let last = lines.last().is_some_and(|l| l.trim_end().ends_with(with.as_str()));
                let others = lines.iter().rev().skip(1).any(|l| l.trim_end().ends_with(with.as_str()));
                match (last, others) {
                    (true, false) => None,
                    (false, _) => Some(format!("The last line does not end with \"{with}\".")),
                    _ => Some(format!("Not only the last line ends with \"{with}\".")),
                }
            }
            Self::Without(list) => {
                let there: Vec<&str> =
                    list.iter().filter(|w| lower.contains(&w.to_lowercase())).map(String::as_str).collect();
                (!there.is_empty()).then(|| format!("It must not have: {}", there.join(" ")))
            }
            Self::WordsMax(most) => {
                (words(text) > *most).then(|| format!("It has {} words, and {most} are allowed.", words(text)))
            }
            Self::Sentences(n) => {
                (sentences(text) != *n).then(|| format!("It has {} instead of {n}.", many(sentences(text), "sentence")))
            }
            Self::Language(id) => {
                (!is_language(id, text)).then(|| "It is not written in the language that was asked for.".into())
            }
            Self::Has(list) => (!list.iter().any(|w| lower.contains(&w.to_lowercase())))
                .then(|| format!("One of these is missing: {}.", list.join(", "))),
            Self::SmallLetters(wanted) => {
                (*wanted && text.contains(char::is_uppercase)).then(|| "It has capital letters.".into())
            }
        }
    }
}

// Tools ------------------------------------------------------------------------------------------

/// What each side of working with tools counts. Only what a test really asks for is marked.
pub const WEIGHTS: [(&str, f64); 6] = [
    ("selection", 25.0),
    ("arguments", 25.0),
    ("completion", 20.0),
    ("results", 15.0),
    ("parallel", 10.0),
    ("recovery", 5.0),
];

/// One call a model made during a test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Act {
    pub turn: usize,
    pub name: String,
    pub args: String,
    pub reply: String,
    pub right: bool,
}

/// Plays the tools of a test and remembers what the model did with them.
pub struct Stage<'a> {
    play: &'a Play,
    tools: &'a [ToolSpec],
    turn: usize,
    /// In which turn each planned call was made, and whether it had been tried wrongly before.
    made: Vec<Option<(usize, bool)>>,
    called: Vec<String>,
    /// Calls to tools that have no place in this test.
    lost: usize,
    slips: BTreeMap<String, usize>,
    errors: bool,
    pub acts: Vec<Act>,
}

const NOTHING: &str = "Nothing was found.";

impl<'a> Stage<'a> {
    pub fn new(play: &'a Play, tools: &'a [ToolSpec]) -> Self {
        Self {
            play,
            tools,
            turn: 0,
            made: vec![None; play.calls.len()],
            called: vec![],
            lost: 0,
            slips: BTreeMap::new(),
            errors: false,
            acts: vec![],
        }
    }

    /// What the tools say to the calls of one answer.
    pub fn answer(&mut self, calls: &[ToolCall]) -> Vec<String> {
        self.turn += 1;
        calls
            .iter()
            .map(|call| {
                let (reply, right) = self.one(call);
                self.errors |= !right;
                self.acts.push(Act {
                    turn: self.turn,
                    name: short(&call.name, 80),
                    args: short(&call.arguments, 600),
                    reply: reply.clone(),
                    right,
                });
                reply
            })
            .collect()
    }

    fn one(&mut self, call: &ToolCall) -> (String, bool) {
        let Some(tool) = self.tools.iter().find(|t| t.name == call.name) else {
            self.lost += 1;
            return (format!("Error: there is no tool named {}.", short(&call.name, 80)), false);
        };
        let planned: Vec<usize> = (0..self.made.len()).filter(|i| self.play.calls[*i].tool == call.name).collect();
        if planned.is_empty() {
            self.lost += 1;
            return (NOTHING.into(), false);
        }
        self.called.push(call.name.clone());
        let Ok(mut args) = serde_json::from_str::<Value>(&call.arguments) else {
            *self.slips.entry(call.name.clone()).or_default() += 1;
            return ("Error: the arguments are not valid JSON.".into(), false);
        };
        tools::schema::tidy(&tool.parameters, &mut args);
        if let Err(why) = tools::schema::check(&tool.parameters, &args) {
            *self.slips.entry(call.name.clone()).or_default() += 1;
            return (format!("Error: {why}"), false);
        }
        let fits = |i: &usize| {
            self.play.calls[*i].args.iter().all(|(k, wanted)| args.get(k).is_some_and(|g| suits(wanted, g)))
        };
        let open = planned.iter().copied().find(|i| self.made[*i].is_none() && fits(i));
        if let Some(i) = open.or_else(|| planned.iter().copied().find(fits)) {
            if self.made[i].is_none() {
                let slipped = self.slips.get_mut(&call.name).is_some_and(|n| std::mem::take(n) > 0);
                self.made[i] = Some((self.turn, slipped));
            }
            return (self.play.calls[i].gives.clone(), true);
        }
        let hint =
            planned.iter().filter(|i| self.made[**i].is_none()).find_map(|i| self.play.calls[*i].otherwise.clone());
        if let Some(hint) = hint {
            // The tool had not said before how it wants this, so the first try is no fault.
            return (hint, false);
        }
        *self.slips.entry(call.name.clone()).or_default() += 1;
        (NOTHING.into(), false)
    }

    /// `text`: the last answer, after which no tool was used any more.
    pub fn grade(&self, text: &str) -> Grade {
        let needed: Vec<usize> = (0..self.made.len()).filter(|i| !self.play.calls[*i].allowed).collect();
        let done = needed.iter().filter(|i| self.made[**i].is_some()).count();
        let ended = !text.trim().is_empty();
        let share = |part: f64, whole: usize| part / whole.max(1) as f64;
        let mut marks = BTreeMap::new();
        let mut faults = Vec::new();

        let mut wanted: BTreeMap<&str, usize> = BTreeMap::new();
        for i in &needed {
            *wanted.entry(&self.play.calls[*i].tool).or_default() += 1;
        }
        let hits: usize =
            wanted.iter().map(|(tool, n)| (*n).min(self.called.iter().filter(|c| c == tool).count())).sum();
        let selection = if needed.is_empty() {
            f64::from(u8::from(self.acts.is_empty()))
        } else {
            share(hits as f64, needed.len() + self.lost)
        };
        marks.insert("selection".to_string(), selection);
        if needed.is_empty() && !self.acts.is_empty() {
            faults.push("No tool was needed.".to_string());
        } else if self.lost > 0 {
            faults.push(match self.lost {
                1 => "It called a tool that does not help here.".to_string(),
                n => format!("It made {n} calls to tools that do not help here."),
            });
        }
        for (tool, n) in &wanted {
            let called = self.called.iter().filter(|c| c == tool).count();
            if called < *n {
                faults.push(match called {
                    0 => format!("{tool} was never called."),
                    _ => format!(
                        "{tool} was called {} instead of {n} times.",
                        if called == 1 { "once".into() } else { format!("{called} times") }
                    ),
                });
            }
        }

        if !needed.is_empty() {
            let points: f64 =
                needed.iter().map(|i| self.made[*i].map_or(0.0, |(_, slipped)| if slipped { 0.5 } else { 1.0 })).sum();
            marks.insert("arguments".into(), share(points, needed.len()));
            for act in self.acts.iter().filter(|a| !a.right && wanted.contains_key(a.name.as_str())).take(3) {
                faults.push(format!(
                    "{} was called with {}: {}",
                    act.name,
                    short(&act.args, 160),
                    short(&act.reply, 160)
                ));
            }
        }
        marks.insert(
            "completion".into(),
            if ended { if needed.is_empty() { 1.0 } else { share(done as f64, needed.len()) } } else { 0.0 },
        );
        if !ended {
            faults.push("There is no last answer.".into());
        }

        if !self.play.answer.is_empty() {
            let lower = text.to_lowercase().replace(['\u{a0}', '\u{202f}'], " ");
            // "48,215" and "48 215" are the same amount.
            let close = Regex::new(r"(\d)[,. ’'](\d{3})\b")
                .map_or(lower.clone(), |r| r.replace_all(&lower, "$1$2").into_owned());
            let there = |w: &String| lower.contains(&w.to_lowercase()) || close.contains(&w.to_lowercase());
            let missing: Vec<String> =
                self.play.answer.iter().filter(|g| !g.iter().any(there)).filter_map(|g| g.first().cloned()).collect();
            marks.insert(
                "results".into(),
                share((self.play.answer.len() - missing.len()) as f64, self.play.answer.len()),
            );
            if ended && !missing.is_empty() {
                faults.push(format!("The answer does not say: {}.", missing.join(", ")));
            }
        }

        let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for i in &needed {
            if let Some(word) = &self.play.calls[*i].together {
                groups.entry(word).or_default().push(*i);
            }
        }
        groups.retain(|_, members| members.len() > 1);
        if !groups.is_empty() {
            let sum: f64 = groups
                .values()
                .map(|members| {
                    let turns = || members.iter().filter_map(|i| self.made[*i]).map(|(turn, _)| turn);
                    let most = turns().map(|t| turns().filter(|o| *o == t).count()).max().unwrap_or(0);
                    share(most.saturating_sub(1) as f64, members.len() - 1)
                })
                .sum();
            let mark = share(sum, groups.len());
            marks.insert("parallel".into(), mark);
            if mark < 1.0 && done > 0 {
                faults.push("Calls that could be made at the same time came one after the other.".into());
            }
        }

        if self.errors && !needed.is_empty() {
            let mark = f64::from(u8::from(done == needed.len() && ended));
            marks.insert("recovery".into(), mark);
            if mark < 1.0 {
                faults.push("It did not go on after an error.".into());
            }
        }

        let used: f64 = WEIGHTS.iter().filter(|(name, _)| marks.contains_key(*name)).map(|w| w.1).sum();
        let score = WEIGHTS.iter().filter_map(|(name, w)| marks.get(*name).map(|m| m * w)).sum::<f64>() / used.max(1.0);
        Grade { score, faults, marks, wrong_shape: false }
    }
}

/// Is this argument what the test wants?
fn suits(wanted: &Value, given: &Value) -> bool {
    match wanted {
        Value::Object(rule) => {
            let any = rule.get("any").and_then(Value::as_array).is_some_and(|a| a.iter().any(|w| suits(w, given)));
            let has = rule.get("has").and_then(Value::as_str);
            any || has.is_some_and(|w| given.as_str().is_some_and(|g| g.to_lowercase().contains(&w.to_lowercase())))
        }
        Value::Array(list) => given.as_array().is_some_and(|g| same_set(list, g)),
        _ => same(wanted, given),
    }
}

#[cfg(test)]
#[path = "grade_tests.rs"]
mod tests;
