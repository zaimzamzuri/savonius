//! The models in the user's folder. The folder itself is the truth: what was put there by hand, or by another program, is
//! there as well, and what was taken away is gone.

use crate::gguf::{self, Facts, Part, split_name};
use crate::huggingface::{Use, label, use_of};
use crate::program::Runs;
use crate::strata;
use crate::tuning::{Ahead, Tuning};
use crate::whole::{ABOUT, Kinds};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;
use tools::{Failure, Result};

/// Maker, model, and one folder for each way it was rounded.
const DEEPEST: usize = 4;
const MOST_FILES: usize = 5_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    /// As in "qwen3.5-9b:q4_k_m". It stays the same as long as the file keeps its name.
    pub id: String,
    pub name: String,
    pub label: String,
    /// Below the folder for models, with "/" between the steps.
    pub files: Vec<String>,
    /// Bytes on the drive, without the files that help it.
    pub size: u64,
    pub facts: Facts,
    pub eyes: Vec<Extra>,
    pub helpers: Vec<Extra>,
    /// Which program runs it.
    pub runs: Runs,
    /// Why it cannot be used.
    pub problem: Option<String>,
}

/// A file that belongs to a model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extra {
    pub label: String,
    pub path: String,
    pub size: u64,
}

impl Model {
    pub fn paths(&self, folder: &Path) -> Vec<PathBuf> {
        self.files.iter().map(|f| below(folder, f)).collect()
    }
    /// Its first file. What is known about a model is kept under this.
    pub fn place(&self) -> &str {
        self.files.first().map(String::as_str).unwrap_or_default()
    }
    /// As people read it: "Qwen3.5-9B Q4_K_M".
    pub fn title(&self) -> String {
        format!("{} {}", self.name, self.label).trim_end().to_string()
    }
    /// The file with which it sees pictures.
    pub fn eyes_for(&self, tuning: &Tuning) -> Option<&Extra> {
        chosen(&self.eyes, tuning.eyes.as_deref())
    }
    /// The small model that would guess its next words.
    pub fn helper_for(&self, tuning: &Tuning) -> Option<&Extra> {
        chosen(&self.helpers, tuning.helper.as_deref())
    }
    /// Bytes of the files that are loaded together with it.
    pub fn beside(&self, tuning: &Tuning) -> u64 {
        let helper = self.helper_for(tuning).filter(|_| tuning.ahead.contains(&Ahead::Helper));
        self.eyes_for(tuning).into_iter().chain(helper).map(|e| e.size).sum()
    }
}

/// The one the user chose, or the smallest. An empty choice means none, and one that is gone by now is no choice.
fn chosen<'a>(all: &'a [Extra], wish: Option<&str>) -> Option<&'a Extra> {
    match wish {
        Some("") => None,
        Some(path) => all.iter().find(|e| e.path == path).or(all.first()),
        None => all.first(),
    }
}

pub fn below(folder: &Path, path: &str) -> PathBuf {
    path.split('/').fold(folder.to_path_buf(), |at, step| at.join(step))
}

/// Such a model is here for something else than answers.
pub const LISTENS: &str =
    "This one writes down what you say. The microphone in the chat uses it, see Settings > Voice.";
pub const READS: &str = "This one reads answers aloud, see Settings > Voice.";

type State = Vec<(u64, Option<SystemTime>)>;

/// Remembers what stands in each file, so that a file is read again only when it has changed.
#[derive(Default)]
pub struct Library {
    seen: Mutex<HashMap<Vec<PathBuf>, (State, std::result::Result<Facts, String>)>>,
}

struct File {
    path: PathBuf,
    name: String,
    size: u64,
    changed: Option<SystemTime>,
}

impl Library {
    /// `kinds`: what the program beside llama.cpp knows, if this computer can have one. Models for the others are passed over:
    /// nothing here could run them.
    pub fn list(&self, folder: &Path, kinds: Option<&Kinds>) -> Vec<Model> {
        let mut folders: BTreeMap<PathBuf, Vec<File>> = BTreeMap::new();
        collect(folder, 0, &mut 0, kinds, &mut folders);
        let mut out = Vec::new();
        for (at, files) in folders {
            let (models, others): (Vec<File>, Vec<File>) = files.into_iter().partition(|f| is_gguf(&f.name));
            self.models(folder, models, &mut out);
            out.extend(kinds.and_then(|kinds| self.whole(folder, &at, &others, kinds)));
        }
        // The same model from two makers.
        let mut ids: HashSet<String> = HashSet::new();
        for m in &mut out {
            if !ids.insert(m.id.clone()) {
                let maker = m.files.first().and_then(|f| f.split('/').next()).unwrap_or_default();
                m.id = format!("{}@{}", m.id, plain(maker));
                while !ids.insert(m.id.clone()) {
                    m.id.push('+');
                }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.size.cmp(&b.size)));
        let beside =
            |m: &Model| m.eyes.iter().chain(&m.helpers).map(|e| vec![below(folder, &e.path)]).collect::<Vec<_>>();
        let there: HashSet<Vec<PathBuf>> =
            out.iter().flat_map(|m| std::iter::once(m.paths(folder)).chain(beside(m))).collect();
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).retain(|files, _| there.contains(files));
        out
    }

    /// A model for MLX or OpenVINO is a whole folder.
    fn whole(&self, root: &Path, at: &Path, files: &[File], kinds: &Kinds) -> Option<Model> {
        let (mut weights, mut others): (Vec<&File>, Vec<&File>) = files.iter().partition(|f| kinds.is_weights(&f.name));
        if weights.is_empty() || !files.iter().any(|f| f.name == ABOUT) {
            return None;
        }
        let missing = kinds.needs(at).iter().filter(|name| !files.iter().any(|f| f.name == **name)).count();
        weights.sort_by(|a, b| a.name.cmp(&b.name));
        others.sort_by(|a, b| a.name.cmp(&b.name));
        let read = self.known(weights.iter().chain(&others).copied(), || {
            let paths: Vec<PathBuf> = weights.iter().map(|f| f.path.clone()).collect();
            // Models for other programs look just the same from outside.
            kinds.read(at, &paths).map(|facts| facts.unwrap_or(Facts { part: Part::Other, ..Default::default() }))
        });
        let (facts, problem) = match read {
            Ok(facts) if facts.part == Part::Other => return None,
            Ok(facts) if missing > 0 => {
                (facts, Some(format!("{missing} of its files are missing. Download the model again.")))
            }
            Ok(facts) => {
                let lacks = kinds.lacks(&facts.architecture, facts.sees);
                (facts, lacks)
            }
            Err(why) => (Facts::default(), Some(why)),
        };
        let folder = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (name, label) = kinds.named(&folder);
        Some(Model {
            id: format!("{}:{}", plain(name), plain(&label)),
            name: name.to_string(),
            label,
            size: files.iter().map(|f| f.size).sum(),
            files: weights.into_iter().chain(others).map(|f| place(root, f)).collect(),
            facts,
            runs: kinds.runs,
            problem,
            ..Default::default()
        })
    }

    /// The models of one folder, with the files there that help them.
    fn models(&self, root: &Path, files: Vec<File>, out: &mut Vec<Model>) {
        let place = |f: &File| place(root, f);
        let mut groups: BTreeMap<String, Vec<(u32, u32, &File)>> = BTreeMap::new();
        let mut extras: Vec<(Use, &File)> = Vec::new();
        for f in &files {
            // Not every name tells what a file is for, but the file itself does.
            let what = match use_of(&f.name) {
                Use::Model if split_name(&f.name).is_none() => match self.facts(&[f]).map(|facts| facts.part) {
                    Ok(Part::Eyes) => Use::Eyes,
                    Ok(Part::Helper) => Use::Helper,
                    _ => Use::Model,
                },
                told => told,
            };
            match what {
                Use::Model => {
                    let (stem, number, count) = split_name(&f.name).unwrap_or((stem(&f.name), 1, 1));
                    groups.entry(stem.to_string()).or_default().push((number, count, f));
                }
                Use::None => {}
                other => extras.push((other, f)),
            }
        }
        let bases: HashSet<String> = groups.keys().map(|s| named(s).0.to_lowercase()).collect();
        for (stem, mut parts) in groups {
            parts.sort_by_key(|(number, ..)| *number);
            let (name, rounded) = named(&stem);
            let of = |what: Use| -> Vec<Extra> {
                let own = extras.iter().filter(|(u, f)| {
                    // With several models in one folder only the name tells what belongs to which.
                    *u == what && (bases.len() == 1 || f.name.to_lowercase().contains(&name.to_lowercase()))
                });
                let mut list: Vec<Extra> = own
                    .map(|(_, f)| Extra {
                        label: label(self::stem(&f.name)).unwrap_or_default().into(),
                        path: place(f),
                        size: f.size,
                    })
                    .collect();
                list.sort_by_key(|e| e.size);
                list
            };
            let count = parts[0].1;
            let missing: Vec<String> =
                (1..=count).filter(|n| !parts.iter().any(|(number, ..)| number == n)).map(|n| n.to_string()).collect();
            let read = if missing.is_empty() {
                self.facts(&parts.iter().map(|(.., f)| *f).collect::<Vec<_>>())
            } else {
                Err(format!("Part {} of {count} is missing. Download the model again.", missing.join(", ")))
            };
            let (facts, problem) = match read {
                Ok(facts) => {
                    let why = match facts.part {
                        Part::Model => None,
                        Part::Embedding => Some("This one turns texts into numbers. It cannot answer."),
                        Part::Listener => Some(LISTENS),
                        Part::Reader => Some(READS),
                        Part::Eyes | Part::Helper => Some("This file only helps another model."),
                        Part::Other => Some("There is no model in this file."),
                    };
                    (facts, why.map(String::from))
                }
                Err(why) => (Facts::default(), Some(why)),
            };
            out.push(Model {
                id: id_of(&stem),
                name: name.to_string(),
                label: rounded.to_string(),
                files: parts.iter().map(|(.., f)| place(f)).collect(),
                size: parts.iter().map(|(.., f)| f.size).sum(),
                facts,
                eyes: of(Use::Eyes),
                helpers: of(Use::Helper),
                runs: Runs::Llama,
                problem,
            });
        }
    }

    fn facts(&self, files: &[&File]) -> std::result::Result<Facts, String> {
        self.known(files.iter().copied(), || gguf::read(&files.iter().map(|f| f.path.clone()).collect::<Vec<_>>()))
    }

    /// What was read before, if none of these files has changed since then.
    fn known<'a>(
        &self,
        files: impl IntoIterator<Item = &'a File>,
        read: impl FnOnce() -> Result<Facts>,
    ) -> std::result::Result<Facts, String> {
        let (paths, state): (Vec<PathBuf>, State) =
            files.into_iter().map(|f| (f.path.clone(), (f.size, f.changed))).unzip();
        if let Some((before, facts)) = self.seen.lock().unwrap_or_else(PoisonError::into_inner).get(&paths)
            && *before == state
        {
            return facts.clone();
        }
        let facts = read().map_err(|e| e.message);
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).insert(paths, (state, facts.clone()));
        facts
    }
}

/// "Qwen3.5-9B-Q4_K_M" is the model "Qwen3.5-9B", rounded as "Q4_K_M".
fn named(stem: &str) -> (&str, &str) {
    match label(stem) {
        Some(l) => (&stem[..stem.len() - l.len() - 1], l),
        None => (stem, ""),
    }
}

/// The id a model gets here, from the name of its first file without its ending and number.
pub fn id_of(stem: &str) -> String {
    match named(stem) {
        (name, "") => plain(name),
        (name, rounded) => format!("{}:{}", plain(name), plain(rounded)),
    }
}

fn is_gguf(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".gguf")
}

/// Below the folder for models, with "/" between the steps.
fn place(root: &Path, file: &File) -> String {
    let steps = file.path.strip_prefix(root).unwrap_or(&file.path).iter().map(|s| s.to_string_lossy());
    steps.collect::<Vec<_>>().join("/")
}

fn stem(name: &str) -> &str {
    name.get(..name.len().saturating_sub(5)).unwrap_or(name)
}

fn collect(
    folder: &Path,
    depth: usize,
    count: &mut usize,
    kinds: Option<&Kinds>,
    into: &mut BTreeMap<PathBuf, Vec<File>>,
) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut here = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // A link to a folder could lead round in a circle.
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            // Windows keeps what was deleted in "$RECYCLE.BIN", and the folder can be a whole drive. What Strata has brought was
            // made for it, and it is listed by its notes.
            if depth < DEEPEST && !name.starts_with(['.', '$']) && !entry.path().join(strata::NOTE).is_file() {
                collect(&entry.path(), depth + 1, count, kinds, into);
            }
        } else if (is_gguf(&name) || kinds.is_some_and(|k| k.belongs(&name))) && here.len() < MOST_FILES {
            let Ok(about) = std::fs::metadata(entry.path()) else { continue };
            here.push(File { path: entry.path(), name, size: about.len(), changed: about.modified().ok() });
        }
    }
    // Lists and texts are everywhere. They only count beside the weights of a model.
    if !here.iter().any(|f| kinds.is_some_and(|k| k.is_weights(&f.name))) {
        here.retain(|f| is_gguf(&f.name));
    }
    here.truncate(MOST_FILES - *count);
    *count += here.len();
    if !here.is_empty() {
        into.insert(folder.to_path_buf(), here);
    }
}

/// Whether models lie there already. No file is opened for that.
pub fn holds_models(folder: &Path) -> bool {
    // Those for another computer are somebody's models as well.
    [Runs::Mlx, Runs::OpenVino].into_iter().any(|runs| {
        let (kinds, mut found) = (Kinds { runs, ..Default::default() }, BTreeMap::new());
        collect(folder, 0, &mut 0, Some(&kinds), &mut found);
        found.values().flatten().any(|f| is_gguf(&f.name) || kinds.is_weights(&f.name))
    })
}

/// Only what is harmless in the name of a route.
pub(crate) fn plain(text: &str) -> String {
    let ok =
        |c: char| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c.to_ascii_lowercase() } else { '-' };
    text.chars().map(ok).collect()
}

/// Deletes the files of a model, and those that helped it unless another model still needs them. Empty folders go too.
pub fn remove(folder: &Path, model: &Model, all: &[Model]) -> Result<()> {
    let others = || all.iter().filter(|m| m.id != model.id);
    let needed: HashSet<&str> = others()
        .flat_map(|m| m.files.iter().chain(m.eyes.iter().chain(&m.helpers).map(|e| &e.path)))
        .map(String::as_str)
        .collect();
    let extras = model.eyes.iter().chain(&model.helpers).map(|e| &e.path);
    for file in model.files.iter().chain(extras).filter(|f| !needed.contains(f.as_str())) {
        let path = below(folder, file);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(Failure::failed(format!("{} could not be deleted: {e}.", path.display())));
            }
            _ => {}
        }
        let mut above = path.parent();
        while let Some(place) = above.filter(|p| *p != folder && p.starts_with(folder)) {
            // Fails where something else is left, and that is right.
            if std::fs::remove_dir(place).is_err() {
                break;
            }
            above = place.parent();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{Sample, folder};

    #[test]
    fn a_folder_with_all_kinds_of_files() {
        let root = folder();
        let put = |path: &str, sample: &Sample| sample.write(&below(&root, path));
        let eyes = Sample::empty("clip").tensor("v.blk.0.attn_q.weight", 64);
        let model = Sample::model("Small");
        put("maker/Small-GGUF/Small-1B-Q4_K_M.gguf", &model);
        put("maker/Small-GGUF/Small-1B-Q8_0.gguf", &model);
        put("maker/Small-GGUF/mmproj-model-f16.gguf", &eyes);
        put("other/Small-GGUF/Small-1B-Q4_K_M.gguf", &model);
        put("all/A-Q4_0.gguf", &model);
        put("all/B-Q4_0.gguf", &model);
        put("all/mmproj-A-Q8_0.gguf", &eyes);
        put("all/mtp-B-Q4_0.gguf", &eyes);
        put("Big-Q4_K_M-00001-of-00002.gguf", &model.clone().number("split.count", 2));
        let helper = Sample::empty("dflash").tensor("blk.0.attn_q.weight", 64);
        put("odd/Odd-GGUF/Odd-27B-Q2_0-mtp.gguf", &model);
        put("odd/Odd-GGUF/Odd-27B-mmproj-BF16.gguf", &eyes);
        put("odd/Odd-GGUF/Odd-27B-dspark-Q4_1.gguf", &helper);
        put("odd/Odd-GGUF/assistant.gguf", &helper);
        put("$RECYCLE.BIN/S-1-5-21/$RDELETED.gguf", &model);
        std::fs::write(root.join("broken.gguf"), "x").unwrap();
        std::fs::write(root.join("still-coming.gguf.part"), "x").unwrap();
        let library = Library::default();
        let list = library.list(&root, None);
        let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), 8, "{ids:?}");
        for id in
            ["small-1b:q4_k_m", "small-1b:q4_k_m@other", "small-1b:q8_0", "a:q4_0", "b:q4_0", "big:q4_k_m", "broken"]
        {
            assert!(ids.contains(&id), "{id} in {ids:?}");
        }
        let of = |id: &str| list.iter().find(|m| m.id == id).unwrap();
        assert_eq!(of("small-1b:q8_0").eyes.len(), 1, "the only model of its folder gets it, whatever its name");
        assert_eq!((of("a:q4_0").eyes.len(), of("a:q4_0").helpers.len()), (1, 0));
        assert_eq!((of("b:q4_0").eyes.len(), of("b:q4_0").helpers.len()), (0, 1));
        let odd = of("odd-27b-q2_0-mtp");
        assert_eq!((odd.eyes.len(), odd.helpers.len()), (1, 2), "whatever the makers call these files");
        assert!(of("big:q4_k_m").problem.as_ref().unwrap().contains("Part 2 of 2"));
        assert!(of("broken").problem.is_some() && of("a:q4_0").problem.is_none());
        assert_eq!(library.list(&root, None), list, "the same again from memory");
        let (a, usual) = (of("a:q4_0"), Tuning::default());
        assert_eq!((a.title().as_str(), a.place()), ("A Q4_0", "all/A-Q4_0.gguf"));
        assert_eq!(a.eyes_for(&usual).unwrap().path, "all/mmproj-A-Q8_0.gguf");
        assert_eq!((a.beside(&usual), a.helper_for(&usual).is_none()), (a.eyes[0].size, true));
        assert_eq!(a.beside(&Tuning { eyes: Some(String::new()), ..Default::default() }), 0);
        let b = of("b:q4_0");
        let ahead = Tuning { ahead: vec![Ahead::Helper], helper: Some("gone.gguf".into()), ..Default::default() };
        assert_eq!((b.beside(&usual), b.beside(&ahead)), (0, b.helpers[0].size));

        // One of two that share their eyes.
        remove(&root, of("small-1b:q4_k_m"), &list).unwrap();
        let left = library.list(&root, None);
        assert_eq!(left.iter().find(|m| m.id == "small-1b:q8_0").unwrap().eyes.len(), 1);
        assert!(left.iter().any(|m| m.id == "small-1b:q4_k_m"), "the one of the other maker has the short name now");
        let last = left.iter().find(|m| m.id == "small-1b:q8_0").unwrap();
        remove(&root, last, &left).unwrap();
        assert!(!root.join("maker").exists(), "nothing is left behind");
        assert!(root.join("all").exists() && root.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
