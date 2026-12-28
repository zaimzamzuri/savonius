//! Models that are a whole folder instead of one file: those for MLX on a Mac, and those for OpenVINO on a PC with a chip by
//! Intel. No computer has both. What they have in common is here, and what is special about each in `mlx` and `openvino`.

use crate::gguf::Facts;
use crate::program::{Builds, Runs};
use crate::{mlx, openvino};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use tools::{Failure, Result};

const MLX: &str = include_str!("../../../config/mlx.toml");
const OPENVINO: &str = include_str!("../../../config/openvino.toml");

/// The file that says what a model is.
pub const ABOUT: &str = "config.json";
/// Lists of all parts of a model, and texts about it. Real ones have some megabytes.
pub(crate) const LONGEST: u64 = 64 << 20;

/// The program beside llama.cpp that this computer can have, and what it can run.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Other {
    pub program: Builds,
    pub models: Kinds,
}

/// What this version of it can do.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kinds {
    #[serde(skip)]
    pub runs: Runs,
    /// The kinds of models that it knows, as they call themselves. OpenVINO needs that only for those that see pictures: the
    /// files of all others say everything themselves.
    pub knows: HashSet<String>,
}

impl Other {
    pub fn mlx() -> std::result::Result<Self, String> {
        Self::read(Runs::Mlx, MLX)
    }

    pub fn openvino() -> std::result::Result<Self, String> {
        Self::read(Runs::OpenVino, OPENVINO)
    }

    fn read(runs: Runs, text: &str) -> std::result::Result<Self, String> {
        let out: Self = toml::from_str(text).map_err(|e| format!("the list of versions of {}: {e}", runs.title()))?;
        Ok(Self { program: out.program.whole(), models: Kinds { runs, ..out.models } })
    }
}

impl Kinds {
    /// Why a model of this kind cannot run here. `sees`: it was made to look at pictures as well.
    pub fn lacks(&self, kind: &str, sees: bool) -> Option<String> {
        if self.knows.contains(kind) || (self.runs == Runs::OpenVino && !sees) {
            return None;
        }
        let kind = if kind.is_empty() { "it does not say which".into() } else { crate::server::short(kind) };
        let title = self.runs.title();
        Some(format!(
            "The {title} of this app does not know this kind of model ({kind}). A coming version of the app may know it. Until then take the same model as GGUF, for llama.cpp."
        ))
    }

    /// The tag that such a model has on Hugging Face.
    pub fn tag(&self) -> &'static str {
        if self.runs == Runs::OpenVino { "openvino" } else { "mlx" }
    }

    /// Whether a file of this name belongs to such a model. Programs are not among them: none from a stranger runs here.
    pub fn belongs(&self, name: &str) -> bool {
        // Other texts can be the user's own notes, and what belongs to a model is deleted with it.
        let words = ["merges.txt", "vocab.txt"].contains(&name)
            || name.rsplit_once('.').is_some_and(|(_, end)| ["json", "jinja", "model", "tiktoken"].contains(&end));
        let orders = self.runs == Runs::OpenVino && name == openvino::ORDERS;
        (words && !orders)
            || match self.runs {
                Runs::OpenVino => openvino::is_part(name),
                _ => mlx::is_weights(name),
            }
    }

    /// The files that such a folder is known by.
    pub fn is_weights(&self, name: &str) -> bool {
        match self.runs {
            Runs::OpenVino => openvino::is_weights(name),
            _ => mlx::is_weights(name),
        }
    }

    /// The names of files without which the model in this folder cannot run, as far as something says so.
    pub fn needs(&self, folder: &Path) -> Vec<String> {
        match self.runs {
            Runs::OpenVino => openvino::needs(folder.join(openvino::SEES).is_file()),
            _ => mlx::all_weights(folder).unwrap_or_default(),
        }
    }

    /// "Qwen3-0.6B-4bit" is the model "Qwen3-0.6B", rounded as "MLX 4bit".
    pub fn named<'a>(&self, folder: &'a str) -> (&'a str, String) {
        match self.runs {
            Runs::OpenVino => openvino::named(folder),
            _ => mlx::named(folder),
        }
    }

    /// Reads what the files of a folder say about the model in it. None: this one was made for another program.
    pub fn read(&self, folder: &Path, weights: &[PathBuf]) -> Result<Option<Facts>> {
        match self.runs {
            Runs::OpenVino => openvino::read(folder).map(Some),
            _ => mlx::read(folder, weights),
        }
    }
}

// What all of them write in the same way ----------------------------------------------------------

pub(crate) fn text_of(file: &Path) -> Result<String> {
    let mut out = String::new();
    let read = File::open(file).and_then(|f| f.take(LONGEST).read_to_string(&mut out));
    read.map_err(|e| Failure::failed(format!("{} cannot be read: {e}.", file.display())))?;
    Ok(out)
}

pub(crate) fn json_of(file: &Path) -> Result<Value> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    serde_json::from_str(&text_of(file)?).map_err(|_| {
        Failure::failed(format!("{name} is damaged or not complete. Delete the model and download it again."))
    })
}

/// The rules by which a model reads a conversation. They can stand in three places.
pub(crate) fn template(folder: &Path) -> String {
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

pub(crate) fn thinks(template: &str) -> bool {
    template.contains("think") || template.contains("reasoning")
}

/// What the file about a model says of its size. A model that does more than read and write keeps this in a place of its own.
/// `bytes`: how many the program takes for each number of a conversation.
pub(crate) fn size(about: &Value, bytes: u64) -> Facts {
    let number = |key: &str| about["text_config"][key].as_u64().or(about[key].as_u64());
    let layers = number("num_hidden_layers").or(number("n_layer")).or(number("num_layers")).unwrap_or(0).min(10_000);
    let (per_token, per_token_in_window, carried) = memory(about, &number, layers, bytes);
    Facts {
        architecture: about["model_type"].as_str().unwrap_or_default().chars().take(80).collect(),
        context: number("max_position_embeddings").or(number("max_seq_len")).or(number("n_positions")).unwrap_or(0),
        layers: layers as u32,
        per_token,
        per_token_in_window,
        window: number("sliding_window").unwrap_or(0),
        carried,
        ..Default::default()
    }
}

/// What a token takes in all layers that look back at the whole conversation and in those with a short view, and what the
/// others take that carry a state along. What is not known counts as the first kind: too much is better than too little.
fn memory(about: &Value, number: &impl Fn(&str) -> Option<u64>, layers: u64, bytes: u64) -> (u64, u64, u64) {
    let heads = number("num_attention_heads").or(number("n_head")).unwrap_or(1).max(1);
    let kept = number("num_key_value_heads").unwrap_or(heads);
    let wide = number("head_dim").unwrap_or(number("hidden_size").or(number("n_embd")).unwrap_or(0) / heads);
    let one = kept.saturating_mul(wide).saturating_mul(2 * bytes);
    let state = number("linear_num_value_heads")
        .unwrap_or(0)
        .saturating_mul(number("linear_key_head_dim").unwrap_or(0))
        .saturating_mul(number("linear_value_head_dim").unwrap_or(0))
        .saturating_mul(2 * bytes);
    let kinds = about["text_config"]["layer_types"].as_array().or(about["layer_types"].as_array());
    let (mut whole, mut near, mut carried) = (0u64, 0u64, 0u64);
    for layer in 0..layers.saturating_sub(number("num_kv_shared_layers").unwrap_or(0)) {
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
