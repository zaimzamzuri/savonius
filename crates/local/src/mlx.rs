//! MLX, the way in which Apple itself runs models on its chips. It is a second program beside llama.cpp and only exists on Macs
//! with such a chip. A model for it is not one file but a folder: the weights, what the model is, and its words.
//!
//! The app brings a Python of its own for it, and starts [`SERVE`] with that instead of the server that comes with MLX, which
//! would answer everybody.

use crate::gguf::{Facts, Part};
use crate::program::{Builds, Installed, Runs};
use crate::server::Program;
use crate::tuning::{Exact, Start, Tuning};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tools::{Failure, Result};

const OWN: &str = include_str!("../../../config/mlx.toml");
/// What stands between the app and MLX.
const SERVE: &str = include_str!("mlx/serve.py");
const NAME: &str = "serve.py";

/// Lists of all parts of a model, and texts about it. Real ones have some megabytes.
const LONGEST: u64 = 64 << 20;
/// MLX keeps each number of a conversation in two bytes.
const BYTES: u64 = 2;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mlx {
    pub program: Builds,
    pub models: Kinds,
}

/// What this version of MLX can do.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kinds {
    /// The kinds of models that it can run, as they call themselves.
    pub knows: HashSet<String>,
}

impl Mlx {
    pub fn own() -> std::result::Result<Self, String> {
        let out: Self = toml::from_str(OWN).map_err(|e| format!("config/mlx.toml: {e}"))?;
        Ok(Self { program: out.program.whole(), ..out })
    }
}

impl Kinds {
    /// Why a model of this kind cannot run here.
    pub fn lacks(&self, kind: &str) -> Option<String> {
        if self.knows.contains(kind) {
            return None;
        }
        let kind = if kind.is_empty() { "it does not say which".into() } else { crate::server::short(kind) };
        Some(format!(
            "The MLX of this app does not know this kind of model ({kind}). A coming version of the app may know it. Until then take the same model as GGUF, for llama.cpp."
        ))
    }
}

/// The Python that was installed, told to play our server. The file is written again whenever this app has a newer one.
pub fn program(there: &Installed) -> Result<Program> {
    // The program lies in python/bin below the folder of the installation.
    let home = there.program.ancestors().nth(3).ok_or_else(|| Failure::failed("MLX lies in no folder."))?;
    let file = home.join(NAME);
    if std::fs::read_to_string(&file).ok().as_deref() != Some(SERVE) {
        std::fs::write(&file, SERVE)
            .map_err(|e| Failure::failed(format!("{} cannot be written: {e}.", file.display())))?;
    }
    // Nothing that the user has set up for their own Python counts here.
    let before = vec!["-I".into(), file.into()];
    Ok(Program { exe: there.program.clone(), before, runs: Runs::Mlx, ..Default::default() })
}

// The settings ------------------------------------------------------------------------------------

/// The settings that mean something to MLX. It always uses the whole graphics part, so there is little to choose.
pub fn known(tuning: &Tuning) -> Tuning {
    Tuning {
        context: tuning.context,
        at_once: tuning.at_once,
        exact: tuning.exact,
        remember: tuning.remember,
        idle_minutes: tuning.idle_minutes,
        ..Default::default()
    }
}

/// The words behind the name of the program.
pub fn command(tuning: &Tuning, start: &Start) -> Result<Vec<OsString>> {
    tuning.check()?;
    // Each answer has its share, as with llama.cpp.
    let each = u64::from(tuning.context(start.facts)) / tuning.answers();
    // What is said right now and what was said before lie in the same place, and share it.
    let talk = tuning.exactly(start.facts.memory(tuning.context(start.facts).into()));
    let all = (talk >> 20) + u64::from(tuning.remember.unwrap_or(start.remember));
    let folder = start.model.parent().unwrap_or(Path::new("."));
    let mut out: Vec<OsString> = vec!["--model".into(), folder.into()];
    for (name, value) in
        [("--port", start.port.into()), ("--context", each), ("--answers", tuning.answers()), ("--conversations", all)]
    {
        out.extend([name.into(), value.to_string().into()]);
    }
    let bits = match tuning.exact {
        Some(Exact::Q8) => Some("8"),
        Some(Exact::Q4) => Some("4"),
        _ => None,
    };
    if let Some(bits) = bits {
        out.extend(["--exact".into(), bits.into()]);
    }
    Ok(out)
}

// The models --------------------------------------------------------------------------------------

/// Whether a file of this name belongs to such a model. Programs are not among them: none from a stranger runs here.
pub fn belongs(name: &str) -> bool {
    // Other texts can be the user's own notes, and what belongs to a model is deleted with it.
    is_weights(name)
        || ["merges.txt", "vocab.txt"].contains(&name)
        || name.rsplit_once('.').is_some_and(|(_, end)| ["json", "jinja", "model", "tiktoken"].contains(&end))
}

pub fn is_weights(name: &str) -> bool {
    name.starts_with("model") && name.ends_with(".safetensors")
}

/// The file that says what a model is.
pub const ABOUT: &str = "config.json";

static ROUNDED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[-_.](?:mlx[-_.]?)?(\d+(?:\.\d+)?[-_]?bit(?:[-_.][\w.-]+)?|bf16|fp16|f16|mlx)$")
        .expect("a fixed pattern")
});

/// "Qwen3-0.6B-4bit" is the model "Qwen3-0.6B", rounded as "MLX 4bit".
pub fn named(folder: &str) -> (&str, String) {
    match ROUNDED.captures(folder).and_then(|c| Some((c.get(0)?, c.get(1)?))) {
        Some((all, own)) if all.start() > 0 => {
            let own = own.as_str();
            let label = if own.eq_ignore_ascii_case("mlx") { "MLX".into() } else { format!("MLX {own}") };
            (&folder[..all.start()], label)
        }
        _ => (folder, "MLX".into()),
    }
}

fn text_of(file: &Path) -> Result<String> {
    let mut out = String::new();
    let read = File::open(file).and_then(|f| f.take(LONGEST).read_to_string(&mut out));
    read.map_err(|e| Failure::failed(format!("{} cannot be read: {e}.", file.display())))?;
    Ok(out)
}

fn json_of(file: &Path) -> Result<Value> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    serde_json::from_str(&text_of(file)?).map_err(|_| {
        Failure::failed(format!("{name} is damaged or not complete. Delete the model and download it again."))
    })
}

/// The files with weights that the list beside them names, if there is one. Without it one file is all there is.
pub fn all_weights(folder: &Path) -> Option<Vec<String>> {
    let list = json_of(&folder.join("model.safetensors.index.json")).ok()?;
    let names: HashSet<&str> = list["weight_map"].as_object()?.values().filter_map(Value::as_str).collect();
    let mut names: Vec<String> = names.into_iter().map(String::from).collect();
    names.sort();
    Some(names)
}

/// What the beginning of a file with weights says: how many bytes each part takes, and who made the file.
struct Head {
    parts: HashMap<String, u64>,
    format: String,
}

fn head(file: &Path) -> Result<Head> {
    let cut = || Failure::failed("The file is not complete. Download it again.");
    let open = |e: std::io::Error| Failure::failed(format!("{} cannot be read: {e}.", file.display()));
    let mut from = File::open(file).map_err(open)?;
    let size = from.metadata().map_err(open)?.len();
    let mut length = [0; 8];
    from.read_exact(&mut length).map_err(|_| cut())?;
    let length = u64::from_le_bytes(length);
    if length > LONGEST || length > size {
        return Err(cut());
    }
    let mut text = vec![0; length as usize];
    from.read_exact(&mut text).map_err(|_| cut())?;
    let all: serde_json::Map<String, Value> = serde_json::from_slice(&text).map_err(|_| cut())?;
    let format = all.get("__metadata__").and_then(|m| m["format"].as_str()).unwrap_or_default().to_string();
    let (mut parts, mut end) = (HashMap::new(), 0);
    for (name, part) in all.into_iter().filter(|(name, _)| name != "__metadata__") {
        let at = |n: usize| part["data_offsets"][n].as_u64().ok_or_else(cut);
        let (from, to) = (at(0)?, at(1)?);
        end = end.max(to);
        parts.insert(name, to.checked_sub(from).ok_or_else(cut)?);
    }
    if size < 8 + length + end {
        return Err(cut());
    }
    Ok(Head { parts, format })
}

/// Reads what the files of a folder say about the model in it. None: this one was not made for MLX.
pub fn read(folder: &Path, weights: &[PathBuf]) -> Result<Option<Facts>> {
    let about = json_of(&folder.join(ABOUT))?;
    let mut parts: HashMap<String, u64> = HashMap::new();
    let mut ours = about["quantization"]["group_size"].is_u64();
    for file in weights {
        let head = head(file)?;
        ours |= head.format == "mlx";
        parts.extend(head.parts);
    }
    if !ours {
        return Ok(None);
    }
    if about["model_file"].is_string() {
        return Err(Failure::refused(
            "This model needs a program of its own that comes with it. The app runs no programs of strangers.",
        ));
    }
    let number = |key: &str| about["text_config"][key].as_u64().or(about[key].as_u64());
    let template = template(folder);
    let (per_token, per_token_in_window, carried) = memory(&about, &number);
    let is_expert = |name: &str| name.contains("switch_mlp") || name.contains(".experts.");
    let experts = parts.iter().filter(|(name, _)| is_expert(name)).map(|(_, size)| size).sum();
    Ok(Some(Facts {
        part: Part::Model,
        architecture: about["model_type"].as_str().unwrap_or_default().chars().take(80).collect(),
        context: number("max_position_embeddings").or(number("max_seq_len")).or(number("n_positions")).unwrap_or(0),
        layers: layers(&number).min(100_000) as u32,
        weights: parts.values().sum(),
        experts,
        per_token,
        per_token_in_window,
        window: number("sliding_window").unwrap_or(0),
        carried,
        tools: template.contains("tools"),
        thinks: template.contains("think") || template.contains("reasoning"),
        ..Default::default()
    }))
}

/// The rules by which a model reads a conversation. They can stand in three places.
fn template(folder: &Path) -> String {
    if let Ok(text) = text_of(&folder.join("chat_template.jinja")) {
        return text;
    }
    let from = |file: &str| match json_of(&folder.join(file)).ok()?["chat_template"].take() {
        Value::String(text) => Some(text),
        Value::Array(all) => Some(all.iter().filter_map(|t| t["template"].as_str()).collect::<Vec<_>>().join("\n")),
        _ => None,
    };
    from("chat_template.json").or_else(|| from("tokenizer_config.json")).unwrap_or_default()
}

fn layers(number: &impl Fn(&str) -> Option<u64>) -> u64 {
    number("num_hidden_layers").or(number("n_layer")).or(number("num_layers")).unwrap_or(0).min(10_000)
}

/// What a token takes in all layers that look back at the whole conversation and in those with a short view, and what the
/// others take that carry a state along. What is not known counts as the first kind: too much is better than too little.
fn memory(about: &Value, number: &impl Fn(&str) -> Option<u64>) -> (u64, u64, u64) {
    let heads = number("num_attention_heads").or(number("n_head")).unwrap_or(1).max(1);
    let kept = number("num_key_value_heads").unwrap_or(heads);
    let wide = number("head_dim").unwrap_or(number("hidden_size").or(number("n_embd")).unwrap_or(0) / heads);
    let one = kept.saturating_mul(wide).saturating_mul(2 * BYTES);
    let state = number("linear_num_value_heads")
        .unwrap_or(0)
        .saturating_mul(number("linear_key_head_dim").unwrap_or(0))
        .saturating_mul(number("linear_value_head_dim").unwrap_or(0))
        .saturating_mul(2 * BYTES);
    let kinds = about["text_config"]["layer_types"].as_array().or(about["layer_types"].as_array());
    let (mut whole, mut near, mut carried) = (0u64, 0u64, 0u64);
    for layer in 0..layers(number).saturating_sub(number("num_kv_shared_layers").unwrap_or(0)) {
        match kinds.and_then(|k| k.get(layer as usize)?.as_str()).unwrap_or_default() {
            kind if kind.contains("sliding") => near = near.saturating_add(one),
            kind if ["linear", "mamba", "conv", "recurrent"].iter().any(|k| kind.contains(k)) => {
                carried = carried.saturating_add(state);
            }
            _ => whole = whole.saturating_add(one),
        }
    }
    (whole, near, carried)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library, sample};
    use serde_json::json;

    fn change(folder: &Path, how: impl FnOnce(&mut Value)) {
        let file = folder.join(ABOUT);
        let mut about = json_of(&file).unwrap();
        how(&mut about);
        std::fs::write(file, about.to_string()).unwrap();
    }

    fn weights(folder: &Path) -> Vec<PathBuf> {
        vec![folder.join("model.safetensors")]
    }

    #[test]
    fn what_a_folder_says_about_its_model() {
        let root = sample::folder();
        sample::mlx(&root, "qwen3");
        let facts = read(&root, &weights(&root)).unwrap().unwrap();
        assert_eq!((facts.architecture.as_str(), facts.context, facts.layers), ("qwen3", 65_536, 2));
        assert_eq!((facts.weights, facts.experts), (8_192, 2_048));
        // Two layers, 256 numbers twice, two bytes each.
        assert_eq!((facts.per_token, facts.per_token_in_window, facts.carried), (2 * 256 * 2 * 2, 0, 0));
        assert!(facts.tools && facts.thinks);

        // Some keep everything about the texts in a place of its own, and look at most of a conversation only from near by.
        change(&root, |about| {
            *about = json!({
                "model_type": "gemma4", "quantization": { "group_size": 64, "bits": 4 }, "text_config": {
                    "hidden_size": 256, "head_dim": 128, "num_attention_heads": 4, "num_key_value_heads": 1, "num_hidden_layers": 6,
                    "num_kv_shared_layers": 1, "sliding_window": 512, "max_position_embeddings": 131_072,
                    "layer_types": ["sliding_attention", "sliding_attention", "sliding_attention", "full_attention", "linear_attention", "full_attention"]
                }
            });
        });
        let facts = read(&root, &weights(&root)).unwrap().unwrap();
        assert_eq!(
            (facts.per_token, facts.per_token_in_window, facts.window),
            (512, 3 * 512, 512),
            "one layer has no memory"
        );
        assert_eq!(facts.context, 131_072);

        change(&root, |about| about["model_file"] = "own.py".into());
        assert!(read(&root, &weights(&root)).unwrap_err().message.contains("programs of strangers"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_is_damaged_or_not_for_mlx() {
        let root = sample::folder();
        sample::mlx(&root, "qwen3");
        let file = &weights(&root)[0];
        let whole = std::fs::read(file).unwrap();
        for cut in [4, 40, whole.len() - 1] {
            std::fs::write(file, &whole[..cut]).unwrap();
            assert!(read(&root, &weights(&root)).unwrap_err().message.contains("not complete"), "{cut}");
        }
        std::fs::write(file, [&u64::MAX.to_le_bytes()[..], &whole].concat()).unwrap();
        assert!(read(&root, &weights(&root)).is_err(), "nobody gets that much memory");
        // The same model as its makers publish it, for other programs.
        let theirs = String::from_utf8_lossy(&whole).replace(r#""format":"mlx""#, r#""format":"pt!""#).into_bytes();
        std::fs::write(file, theirs).unwrap();
        assert!(read(&root, &weights(&root)).unwrap().is_some(), "rounded as only MLX does it");
        change(&root, |about| about["quantization"] = Value::Null);
        assert_eq!(read(&root, &weights(&root)).unwrap(), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_is_one_model_beside_the_others() {
        let root = sample::folder();
        let at = root.join("mlx-community").join("Qwen3-0.6B-4bit");
        sample::mlx(&at, "qwen3");
        sample::mlx(&root.join("new").join("Next-1B-MLX-6bit"), "tomorrow");
        sample::Sample::model("A").write(&at.join("A-Q4_0.gguf"));
        std::fs::write(at.join("notes.txt"), "x").unwrap();
        std::fs::write(at.join("run.py"), "x").unwrap();
        std::fs::write(root.join("list.json"), "{}").unwrap();
        let (library, kinds) = (library::Library::default(), Kinds { knows: ["qwen3".to_string()].into() });
        assert_eq!(library.list(&root, None).len(), 1, "elsewhere only what llama.cpp can run");
        let list = library.list(&root, Some(&kinds));
        let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["a:q4_0", "next-1b:mlx-6bit", "qwen3-0.6b:mlx-4bit"]);
        let ours = &list[2];
        assert_eq!((ours.title().as_str(), ours.runs, &ours.problem), ("Qwen3-0.6B MLX 4bit", Runs::Mlx, &None));
        assert_eq!(ours.place(), "mlx-community/Qwen3-0.6B-4bit/model.safetensors", "the weights come first");
        assert_eq!(ours.files.len(), 4, "{:?}", ours.files);
        assert!(list[1].problem.as_ref().unwrap().contains("does not know this kind of model (tomorrow)"));
        assert_eq!(library.list(&root, Some(&kinds)), list, "the same again from memory");
        assert!(library::holds_models(&root));

        // One of two files has not come.
        let index = json!({ "weight_map": { "a": "model.safetensors", "b": "model-2.safetensors" } });
        std::fs::write(at.join("model.safetensors.index.json"), index.to_string()).unwrap();
        let list = library.list(&root, Some(&kinds));
        assert!(list[2].problem.as_ref().unwrap().starts_with("1 of its files are missing"), "{:?}", list[2].problem);

        // Only what belongs to the model goes with it.
        library::remove(&root, &list[2], &list).unwrap();
        let left: HashSet<_> =
            std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(left, ["A-Q4_0.gguf", "notes.txt", "run.py"].map(String::from).into());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_of_models() {
        for (folder, name, label) in [
            ("Qwen3-0.6B-4bit", "Qwen3-0.6B", "MLX 4bit"),
            ("Qwen3-4B-4bit-DWQ-053125", "Qwen3-4B", "MLX 4bit-DWQ-053125"),
            ("Qwen3-4B-MLX-8bit", "Qwen3-4B", "MLX 8bit"),
            ("Llama-3.2-3B-Instruct-bf16", "Llama-3.2-3B-Instruct", "MLX bf16"),
            ("Phi-5-mini-MLX", "Phi-5-mini", "MLX"),
            ("gpt-oss-20b-MXFP4-Q8", "gpt-oss-20b-MXFP4-Q8", "MLX"),
            ("4bit", "4bit", "MLX"),
        ] {
            assert_eq!(named(folder), (name, label.to_string()), "{folder}");
        }
        for (name, ours) in [
            ("model.safetensors", true),
            ("chat_template.jinja", true),
            ("tokenizer.model", true),
            ("model.py", false),
            ("README.md", false),
        ] {
            assert_eq!(belongs(name), ours, "{name}");
        }
    }

    #[test]
    fn the_words_behind_the_name_of_the_program() {
        let root = sample::folder();
        sample::mlx(&root, "qwen3");
        let facts = read(&root, &weights(&root)).unwrap().unwrap();
        let file = weights(&root).remove(0);
        let start = Start {
            id: "x",
            model: &file,
            eyes: None,
            helper: None,
            facts: &facts,
            port: 7,
            has_card: true,
            spare: 0,
            remember: 100,
        };
        let words = |tuning: Tuning| {
            let all: Vec<String> =
                command(&tuning, &start).unwrap().into_iter().map(|w| w.into_string().unwrap()).collect();
            all[2..].join(" ")
        };
        assert_eq!(command(&Tuning::default(), &start).unwrap()[1], root.as_os_str());
        // 32,768 tokens of 2 KB each are 64 MB, and 100 are for those before.
        let usual = words(Tuning { context: Some(32_768), ..Default::default() });
        assert_eq!(usual, "--port 7 --context 32768 --answers 1 --conversations 164");
        let two = Tuning {
            context: Some(32_768),
            at_once: Some(2),
            exact: Some(Exact::Q8),
            remember: Some(0),
            ..Default::default()
        };
        let said = words(two.clone());
        assert_eq!(said, "--port 7 --context 16384 --answers 2 --conversations 32 --exact 8");
        assert_eq!(known(&two), two);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_this_version_knows() {
        let own = Mlx::own().unwrap();
        for kind in ["llama", "qwen3", "qwen3_moe", "gemma4", "gpt_oss", "mistral"] {
            assert_eq!(own.models.lacks(kind), None, "{kind}");
        }
        assert!(own.models.lacks("").unwrap().contains("does not say"));
        assert!(own.program.address.starts_with("https://"));
    }

    /// The server is written beside the program, and again when the app has a newer one.
    #[test]
    fn our_server_lies_beside_it() {
        let root = sample::folder();
        let there = Installed { version: "1".into(), build: "x".into(), program: root.join("python/bin/python3") };
        let file = root.join(NAME);
        for before in [None, Some("an older one")] {
            if let Some(text) = before {
                std::fs::write(&file, text).unwrap();
            }
            let program = program(&there).unwrap();
            assert_eq!(program.before, ["-I".into(), file.clone().into_os_string()]);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), SERVE);
            assert_eq!(program.runs, Runs::Mlx);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
