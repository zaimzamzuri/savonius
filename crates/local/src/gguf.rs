//! Reads the beginning of a model file: what the model is, how large its parts are and how much it remembers. The weights
//! themselves are never read. The file came from somewhere else, so no number in it is believed before it is checked.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use tools::{Failure, Result};

const MOST_KEYS: u64 = 100_000;
const MOST_TENSORS: u64 = 1_000_000;
const LONGEST_NAME: u64 = 1 << 16;
/// Real files have some 20 MB before their weights begin.
const LONGEST_HEAD: u64 = 1 << 29;
/// The rules by which a model reads a conversation are the longest text that matters here.
const LONGEST_TEXT: u64 = 1 << 22;
/// Longer lists, such as all the words a model knows, are passed over.
const LONGEST_LIST: u64 = 4_096;
/// Longer lists of words are what a model knows, not what it says about itself.
const FEW_WORDS: u64 = 64;
/// llama.cpp leaves a table in the file and reads it where needed if it is larger than this.
const LAZY_FROM: u64 = 4 << 30;
/// llama.cpp keeps each number of a conversation in two bytes, and those of a state in four.
const BYTES: u64 = 2;
const BYTES_OF_STATES: u64 = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// One that can be asked something.
    #[default]
    Model,
    /// Turns pictures into something its model understands.
    Eyes,
    /// Guesses the next words for its model, which only has to check them.
    Helper,
    /// Turns texts into numbers, to compare them.
    Embedding,
    /// Writes down what somebody says.
    Listener,
    /// Reads a text aloud.
    Reader,
    Other,
}

/// What a model file says about itself. Sizes are in bytes, lengths in tokens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    pub part: Part,
    pub name: String,
    pub architecture: String,
    pub licence: String,
    /// The longest text it was made for.
    pub context: u64,
    pub layers: u32,
    /// All weights together.
    pub weights: u64,
    /// The part of them that belongs to experts. Only a few experts work on each word, so they can stay in RAM.
    pub experts: u64,
    /// The part of them that stays in the file until a row of it is needed.
    pub lazy: u64,
    /// What every token of a conversation takes.
    pub per_token: u64,
    /// The same for the layers that only look back as far as `window`.
    pub per_token_in_window: u64,
    pub window: u64,
    /// What those layers take that carry one state along instead of remembering every token.
    pub carried: u64,
    pub tools: bool,
    pub thinks: bool,
    /// It guesses its own next words, without a helper.
    pub predicts: bool,
    /// It looks at pictures without a file beside it.
    pub sees: bool,
}

impl Facts {
    /// What the memory of a conversation takes at most. The real size is known once the model runs.
    pub fn memory(&self, context: u64) -> u64 {
        // llama.cpp adds a batch to the window.
        let near = context.min(self.window.saturating_add(1_024));
        self.per_token.saturating_mul(context).saturating_add(self.per_token_in_window.saturating_mul(near))
    }
    /// The weights that have to be in some memory while it runs.
    pub fn resident(&self) -> u64 {
        self.weights.saturating_sub(self.lazy)
    }
}

/// "Name-Q4_K_M-00002-of-00003.gguf" is part 2 of 3 of "Name-Q4_K_M".
pub fn split_name(file: &str) -> Option<(&str, u32, u32)> {
    let stem = file.strip_suffix(".gguf")?;
    let (rest, count) = stem.rsplit_once("-of-")?;
    let (name, number) = rest.rsplit_once('-')?;
    let digits = |t: &str| (t.len() == 5 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok()).flatten();
    let (number, count): (u32, u32) = (digits(number)?, digits(count)?);
    (!name.is_empty() && number >= 1 && number <= count).then_some((name, number, count))
}

/// Reads a model that consists of these files, in their order.
pub fn read(files: &[PathBuf]) -> Result<Facts> {
    let first = files.first().ok_or_else(|| Failure::failed("There is no file."))?;
    let mut head = Header::read(first)?;
    let count = head.number("split.count").unwrap_or(1).max(1);
    if count != files.len() as i64 {
        return Err(Failure::failed(format!("The model has {count} files, but {} are there.", files.len())));
    }
    let mut tensors = std::mem::take(&mut head.tensors);
    for file in &files[1..] {
        tensors.extend(Header::read(file)?.tensors);
    }
    Ok(head.facts(&tensors))
}

enum Value {
    Number(i64),
    Text(String),
    List(Vec<i64>),
    Words(Vec<String>),
    Passed,
}

struct Tensor {
    name: String,
    size: u64,
}

struct Header {
    keys: HashMap<String, Value>,
    tensors: Vec<Tensor>,
}

struct Reader {
    file: BufReader<File>,
    at: u64,
    length: u64,
}

fn cut() -> Failure {
    Failure::failed("The file is not complete. Download it again.")
}

impl Reader {
    fn open(path: &Path) -> Result<Self> {
        let problem = |e: std::io::Error| Failure::failed(format!("{} cannot be read: {e}", path.display()));
        let file = File::open(path).map_err(problem)?;
        let length = file.metadata().map_err(problem)?.len();
        Ok(Self { file: BufReader::with_capacity(1 << 16, file), at: 0, length })
    }

    /// Moves on, but never past the end of the file.
    fn step(&mut self, bytes: u64) -> Result<()> {
        self.at = self.at.checked_add(bytes).filter(|to| *to <= self.length).ok_or_else(cut)?;
        if self.at > LONGEST_HEAD {
            return Err(Failure::failed("The file is damaged: its beginning does not end."));
        }
        Ok(())
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.step(N as u64)?;
        let mut out = [0; N];
        self.file.read_exact(&mut out).map_err(|_| cut())?;
        Ok(out)
    }

    fn skip(&mut self, bytes: u64) -> Result<()> {
        self.step(bytes)?;
        self.file.seek_relative(bytes as i64).map_err(|_| cut())
    }

    fn short(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn long(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    /// None if it is longer than allowed; then it is passed over.
    fn text(&mut self, most: u64) -> Result<Option<String>> {
        let length = self.long()?;
        if length > most {
            self.skip(length)?;
            return Ok(None);
        }
        self.step(length)?;
        let mut out = vec![0; length as usize];
        self.file.read_exact(&mut out).map_err(|_| cut())?;
        Ok(Some(String::from_utf8_lossy(&out).into_owned()))
    }

    fn name(&mut self) -> Result<String> {
        self.text(LONGEST_NAME)?.ok_or_else(|| Failure::failed("The file is damaged: a name in it is too long."))
    }

    fn value(&mut self, kind: u32) -> Result<Value> {
        Ok(match kind {
            8 => self.text(LONGEST_TEXT)?.map_or(Value::Passed, Value::Text),
            9 => {
                let (kind, count) = (self.short()?, self.long()?);
                if kind == 8 && count <= FEW_WORDS {
                    return (0..count).map(|_| self.name()).collect::<Result<_>>().map(Value::Words);
                }
                if kind == 8 {
                    for _ in 0..count {
                        let length = self.long()?;
                        self.skip(length)?;
                    }
                    return Ok(Value::Passed);
                }
                let width = width(kind)?;
                if count > LONGEST_LIST || is_fraction(kind) {
                    self.skip(count.checked_mul(width).ok_or_else(cut)?)?;
                    return Ok(Value::Passed);
                }
                let mut list = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    list.push(self.number(kind)?);
                }
                Value::List(list)
            }
            _ if is_fraction(kind) => {
                self.skip(width(kind)?)?;
                Value::Passed
            }
            _ => Value::Number(self.number(kind)?),
        })
    }

    fn number(&mut self, kind: u32) -> Result<i64> {
        Ok(match kind {
            0 | 7 => self.bytes::<1>()?[0].into(),
            1 => i8::from_le_bytes(self.bytes()?).into(),
            2 => u16::from_le_bytes(self.bytes()?).into(),
            3 => i16::from_le_bytes(self.bytes()?).into(),
            4 => self.short()?.into(),
            5 => i32::from_le_bytes(self.bytes()?).into(),
            10 => i64::try_from(self.long()?).unwrap_or(i64::MAX),
            11 => i64::from_le_bytes(self.bytes()?),
            _ => return Err(unknown(kind)),
        })
    }
}

fn unknown(kind: u32) -> Failure {
    Failure::failed(format!("The file has a kind of value ({kind}) that this app does not know."))
}

/// The bytes one value of a kind takes. Text and lists have none of their own.
fn width(kind: u32) -> Result<u64> {
    match kind {
        0 | 1 | 7 => Ok(1),
        2 | 3 => Ok(2),
        4..=6 => Ok(4),
        10..=12 => Ok(8),
        _ => Err(unknown(kind)),
    }
}

fn is_fraction(kind: u32) -> bool {
    kind == 6 || kind == 12
}

impl Header {
    fn read(path: &Path) -> Result<Self> {
        let mut r = Reader::open(path)?;
        if r.length < 24 || &r.bytes::<4>()? != b"GGUF" {
            return Err(Failure::failed("This is not a model file for llama.cpp (GGUF)."));
        }
        let version = r.short()?;
        if !(2..=3).contains(&version) {
            // A file for computers that write their numbers the other way round has its version there too.
            return Err(Failure::failed(
                "The file has a form that this app does not know. Get a newer copy of the model.",
            ));
        }
        let (tensors, count) = (r.long()?, r.long()?);
        if tensors > MOST_TENSORS || count > MOST_KEYS {
            return Err(Failure::failed("The file is damaged: it promises more than a model can have."));
        }
        let mut keys = HashMap::new();
        for _ in 0..count {
            let name = r.name()?;
            let kind = r.short()?;
            let value = r.value(kind)?;
            keys.insert(name, value);
        }
        let mut places: Vec<(String, u64)> = Vec::new();
        for _ in 0..tensors {
            let name = r.name()?;
            let sides = r.short()?;
            if sides > 8 {
                return Err(Failure::failed("The file is damaged: a part of the model has too many sides."));
            }
            r.skip(u64::from(sides) * 8 + 4)?;
            places.push((name, r.long()?));
        }
        let mut head = Self { keys, tensors: vec![] };
        let line = head.number("general.alignment").filter(|n| (1..=1 << 20).contains(n)).unwrap_or(32) as u64;
        head.tensors = sizes(places, r.at.div_ceil(line) * line, r.length)?;
        Ok(head)
    }

    fn number(&self, key: &str) -> Option<i64> {
        match self.keys.get(key) {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        }
    }

    fn text(&self, key: &str) -> &str {
        match self.keys.get(key) {
            Some(Value::Text(t)) => t,
            _ => "",
        }
    }

    fn words(&self, key: &str) -> &[String] {
        match self.keys.get(key) {
            Some(Value::Words(all)) => all,
            _ => &[],
        }
    }

    /// Some values stand once for all layers, or in a list with one for each.
    fn at_layer(&self, key: &str, layer: usize) -> Option<i64> {
        match self.keys.get(key) {
            Some(Value::Number(n)) => Some(*n),
            Some(Value::List(list)) => list.get(layer).copied(),
            _ => None,
        }
    }

    fn facts(&self, tensors: &[Tensor]) -> Facts {
        let architecture = self.text("general.architecture").to_string();
        let sum = |f: &dyn Fn(&str) -> bool| tensors.iter().filter(|t| f(&t.name)).map(|t| t.size).sum::<u64>();
        let lazy = sum(&|name| name == "per_layer_token_embd.weight");
        let template = self.text("tokenizer.chat_template");
        let own = |key: &str| self.number(&format!("{architecture}.{key}")).unwrap_or(0).max(0) as u64;
        let (per_token, per_token_in_window, carried) = self.memory(&architecture);
        Facts {
            part: self.part(&architecture, tensors),
            name: self.text("general.name").trim().chars().take(120).collect(),
            licence: self.text("general.license").trim().chars().take(80).collect(),
            context: own("context_length"),
            layers: own("block_count").min(100_000) as u32,
            weights: sum(&|_| true),
            experts: sum(&|name| name.contains("_exps")),
            lazy: if lazy > LAZY_FROM { lazy } else { 0 },
            per_token,
            per_token_in_window,
            window: own("attention.sliding_window"),
            carried,
            tools: template.contains("tools"),
            thinks: template.contains("think") || template.contains("reasoning"),
            predicts: own("nextn_predict_layers") > 0,
            sees: false,
            architecture,
        }
    }

    fn part(&self, architecture: &str, tensors: &[Tensor]) -> Part {
        if architecture == "clip" || self.text("general.type") == "mmproj" {
            return Part::Eyes;
        }
        if ["adapter", "vocab", "imatrix"].contains(&self.text("general.type")) {
            return Part::Other;
        }
        if ["dflash", "dspark", "eagle"].iter().any(|kind| architecture.starts_with(kind))
            || architecture.ends_with("-assistant")
        {
            return Part::Helper;
        }
        if self.number(&format!("{architecture}.pooling_type")).is_some_and(|n| n > 0) {
            return Part::Embedding;
        }
        // Models that answer can also carry the tags of speech, but only these have such a template, or none for a chat.
        let template = self.text("tokenizer.chat_template");
        if template.contains("<asr_text>") {
            return Part::Listener;
        }
        let reads = self.keys.contains_key("tokenizer.chat_template.tts")
            || self.words("general.tags").iter().any(|t| t == "text-to-speech");
        if reads && template.is_empty() {
            return Part::Reader;
        }
        // The heads that guess the next words can come in a file of their own, with only the last layers of the model.
        let there: HashSet<&str> = tensors
            .iter()
            .filter_map(|t| t.name.strip_prefix("blk.")?.split_once('.'))
            .map(|(layer, _)| layer)
            .collect();
        if self.number(&format!("{architecture}.nextn_predict_layers")).is_some_and(|n| n > 0) && !there.contains("0") {
            return Part::Helper;
        }
        if there.is_empty() { Part::Other } else { Part::Model }
    }

    /// What a token takes in all layers that look back at the whole conversation and in those with a short view, and what
    /// the others take that carry a state along.
    fn memory(&self, architecture: &str) -> (u64, u64, u64) {
        let key = |name: &str| format!("{architecture}.{name}");
        let positive = |n: Option<i64>| n.filter(|n| *n > 0).map(|n| n as u64);
        let ahead = positive(self.number(&key("nextn_predict_layers"))).unwrap_or(0);
        let shared = positive(self.number(&key("attention.shared_kv_layers"))).unwrap_or(0);
        let layers = positive(self.number(&key("block_count"))).unwrap_or(0).min(10_000);
        let layers = layers.saturating_sub(ahead).saturating_sub(shared) as usize;
        let every = positive(self.number(&key("full_attention_interval")));
        let state = |name: &str| positive(self.number(&key(&format!("ssm.{name}")))).unwrap_or(0);
        let (inner, size) = (state("inner_size"), state("state_size"));
        let wide = inner.saturating_add(size.saturating_mul(state("group_count")).saturating_mul(2));
        let state =
            state("conv_kernel").saturating_sub(1).saturating_mul(wide).saturating_add(size.saturating_mul(inner));
        let (mut whole, mut near, mut carried) = (0u64, 0u64, 0u64);
        for layer in 0..layers {
            let heads = self.at_layer(&key("attention.head_count"), layer).unwrap_or(1).max(0);
            let kept = self.at_layer(&key("attention.head_count_kv"), layer).unwrap_or(heads).max(0) as u64;
            let carries = match self.at_layer(&key("attention.recurrent_layers"), layer) {
                Some(n) => n != 0,
                None => kept == 0 || every.is_some_and(|n| !(layer as u64 + 1).is_multiple_of(n)),
            };
            if carries {
                carried = carried.saturating_add(state.saturating_mul(BYTES_OF_STATES));
                continue;
            }
            let usual = positive(self.number(&key("embedding_length"))).unwrap_or(0) / heads.max(1) as u64;
            let short = match self.keys.get(&key("attention.sliding_window_pattern")) {
                Some(Value::List(list)) => list.get(layer).is_some_and(|n| *n != 0),
                // One of so many layers looks back at everything.
                Some(Value::Number(n)) if *n > 0 => (layer as i64 + 1) % n != 0,
                _ => false,
            };
            let long = |name: &str| {
                let own = if short { self.number(&key(&format!("attention.{name}_swa"))) } else { None };
                positive(own.or_else(|| self.number(&key(&format!("attention.{name}"))))).unwrap_or(usual)
            };
            let index = match self.number(&key("attention.indexer.head_count")) {
                Some(n) if n > 0 => n as u64 * positive(self.number(&key("attention.indexer.key_length"))).unwrap_or(0),
                _ => 0,
            };
            let one = kept
                .saturating_mul(long("key_length").saturating_add(long("value_length")))
                .saturating_add(index)
                .saturating_mul(BYTES);
            let into = if short { &mut near } else { &mut whole };
            *into = into.saturating_add(one);
        }
        (whole, near, carried)
    }
}

/// How large each part is: as far as the beginning of the next one.
fn sizes(mut places: Vec<(String, u64)>, begin: u64, length: u64) -> Result<Vec<Tensor>> {
    if places.is_empty() {
        return Ok(vec![]);
    }
    let room = length.checked_sub(begin).ok_or_else(cut)?;
    places.sort_by_key(|(_, at)| *at);
    let ends: Vec<u64> = places.iter().skip(1).map(|(_, at)| *at).chain([room]).collect();
    places
        .into_iter()
        .zip(ends)
        .map(|((name, at), end)| Ok(Tensor { name, size: end.checked_sub(at).ok_or_else(cut)? }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{Sample, folder};

    fn write(sample: &Sample, name: &str) -> (PathBuf, PathBuf) {
        let place = folder();
        let file = place.join(name);
        sample.write(&file);
        (place, file)
    }

    #[test]
    fn a_plain_model() {
        let sample = Sample::model("Small One 1B")
            .number("llama.attention.head_count", 8)
            .number("llama.attention.head_count_kv", 2)
            .text("tokenizer.chat_template", "{% if tools %}…{% endif %}<think>")
            .words("tokenizer.ggml.tokens", 5_000);
        let (place, file) = write(&sample, "small.gguf");
        let facts = read(&[file]).unwrap();
        assert_eq!((facts.part, facts.name.as_str(), facts.context), (Part::Model, "Small One 1B", 4_096));
        assert_eq!(facts.weights, 4_096 + 2 * 2_048);
        assert_eq!(
            facts.per_token,
            2 * 2 * (32 + 32) * 2,
            "2 layers, 2 of 8 heads kept, 256 / 8 = 32 numbers for each, twice"
        );
        assert_eq!(facts.memory(1_000), 256_000 * 2);
        assert!(facts.tools && facts.thinks && !facts.predicts);
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn layers_that_remember_less() {
        let sample = Sample::model("Windows")
            .number("llama.block_count", 6)
            .number("llama.attention.head_count", 4)
            .numbers("llama.attention.head_count_kv", &[4, 4, 1, 4, 4, 1])
            .number("llama.attention.key_length", 16)
            .number("llama.attention.value_length", 16)
            .number("llama.attention.key_length_swa", 8)
            .number("llama.attention.value_length_swa", 8)
            .number("llama.attention.sliding_window", 512)
            .flags("llama.attention.sliding_window_pattern", &[true, true, false, true, true, false])
            .number("llama.attention.shared_kv_layers", 3);
        let (place, file) = write(&sample, "windows.gguf");
        let facts = read(&[file]).unwrap();
        assert_eq!(facts.per_token, 32 * 2, "of the first three layers only the third looks back at everything");
        assert_eq!(facts.per_token_in_window, 2 * 4 * 16 * 2);
        assert_eq!(facts.memory(100_000), 64 * 100_000 + 256 * 1_536, "a window stops growing");
        std::fs::remove_dir_all(place).unwrap();

        // The numbers of Qwen3.5-0.8B, for which llama.cpp says that a place to go on from takes 19.266 MiB.
        let states = |layers: u32| {
            let sample = Sample::model("States").number("llama.block_count", layers);
            let sample = sample.number("llama.ssm.conv_kernel", 4).number("llama.ssm.inner_size", 2_048);
            sample.number("llama.ssm.group_count", 16).number("llama.ssm.state_size", 128)
        };
        let (place, file) = write(&states(24).number("llama.full_attention_interval", 4), "states.gguf");
        let facts = read(&[file]).unwrap();
        assert_eq!((facts.carried * 1_000) >> 20, 19_265, "18 layers of 3 x 6,144 + 128 x 2,048 numbers");
        std::fs::remove_dir_all(place).unwrap();
        let (place, file) = write(&states(3).numbers("llama.attention.head_count_kv", &[0, 2, 0]), "mixed.gguf");
        assert_eq!(
            read(&[file]).unwrap().carried * 9,
            facts.carried,
            "layers without heads for it carry a state as well"
        );
        std::fs::remove_dir_all(place).unwrap();
        let (place, file) = write(&states(8).number("llama.full_attention_interval", 4), "states.gguf");
        let few = read(&[file]).unwrap().per_token;
        std::fs::remove_dir_all(place).unwrap();
        let (place, file) = write(&Sample::model("All").number("llama.block_count", 2), "all.gguf");
        assert_eq!(few, read(&[file]).unwrap().per_token, "two of eight layers remember tokens");
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn experts_helpers_and_eyes() {
        let place = folder();
        let part = |name: &str, sample: Sample| {
            let file = place.join(name);
            sample.write(&file);
            read(&[file]).unwrap()
        };
        let experts = part("a.gguf", Sample::model("E").tensor("blk.0.ffn_down_exps.weight", 8_192));
        assert_eq!((experts.experts, experts.part), (8_192, Part::Model));
        let helper = Sample::empty("llama").number("llama.nextn_predict_layers", 1).tensor("blk.2.attn_q.weight", 64);
        assert_eq!(part("b.gguf", helper).part, Part::Helper, "only the last layer is there");
        let both = Sample::model("Both").number("llama.nextn_predict_layers", 1);
        assert_eq!(part("c.gguf", both).part, Part::Model);
        assert!(part("c.gguf", Sample::model("Both").number("llama.nextn_predict_layers", 1)).predicts);
        assert_eq!(part("d.gguf", Sample::empty("clip").tensor("v.blk.0.attn_q.weight", 64)).part, Part::Eyes);
        for kind in ["dflash", "dspark", "gemma4-assistant"] {
            assert_eq!(
                part("e.gguf", Sample::empty(kind).tensor("blk.0.attn_q.weight", 64)).part,
                Part::Helper,
                "{kind}"
            );
        }
        assert_eq!(part("f.gguf", Sample::model("N").number("llama.pooling_type", 3)).part, Part::Embedding);
        let listens = Sample::model("L").text("tokenizer.chat_template", "{{ message.content }}<asr_text>");
        assert_eq!(part("g.gguf", listens).part, Part::Listener);
        let reads = |s: Sample| s.tags("general.tags", &["text-to-speech"]);
        assert_eq!(part("h.gguf", reads(Sample::model("R"))).part, Part::Reader);
        assert_eq!(part("i.gguf", Sample::model("R").text("tokenizer.chat_template.tts", "x")).part, Part::Reader);
        let both = reads(Sample::model("B")).text("tokenizer.chat_template", "{{ messages }}");
        assert_eq!(
            part("j.gguf", both).part,
            Part::Model,
            "one that answers and also speaks is still one that answers"
        );
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_model_in_several_files() {
        assert_eq!(split_name("Big-Q4_K_M-00002-of-00003.gguf"), Some(("Big-Q4_K_M", 2, 3)));
        for other in [
            "Big-Q4_K_M.gguf",
            "a-00000-of-00003.gguf",
            "a-00004-of-00003.gguf",
            "-00001-of-00002.gguf",
            "a-1-of-2.gguf",
        ] {
            assert_eq!(split_name(other), None, "{other}");
        }
        let place = folder();
        let files = [place.join("a-00001-of-00002.gguf"), place.join("a-00002-of-00002.gguf")];
        let mut first = Sample::model("Two").number("split.count", 2);
        first.tensors.clear();
        first.write(&files[0]);
        Sample::empty("llama")
            .tensor("blk.0.attn_q.weight", 4_096)
            .tensor("blk.1.attn_q.weight", 4_096)
            .write(&files[1]);
        let facts = read(&files).unwrap();
        assert_eq!((facts.weights, facts.part), (8_192, Part::Model));
        assert!(read(&files[..1]).unwrap_err().message.contains("2 files, but 1"));
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_damaged_file_is_an_error_and_never_a_crash() {
        let place = folder();
        let file = place.join("x.gguf");
        let whole = Sample::model("Whole").words("tokenizer.ggml.tokens", 50).bytes();
        // What is missing of the last part itself, llama.cpp finds out: only it knows how large that has to be.
        for length in (0..whole.len() - 2_048).step_by(37) {
            std::fs::write(&file, &whole[..length]).unwrap();
            assert!(read(std::slice::from_ref(&file)).is_err(), "cut after {length} of {} bytes", whole.len());
        }
        // Every byte of the beginning once with another value: whatever comes out, it comes out quickly and without a crash.
        for at in 0..whole.len().min(1_500) {
            let mut wrong = whole.clone();
            wrong[at] ^= 0xff;
            std::fs::write(&file, &wrong).unwrap();
            let _ = read(std::slice::from_ref(&file));
        }
        std::fs::write(&file, b"<!doctype html>").unwrap();
        assert!(read(std::slice::from_ref(&file)).unwrap_err().message.contains("not a model file"));
        std::fs::remove_dir_all(place).unwrap();
    }
}
