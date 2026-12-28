//! OpenVINO, the way in which Intel itself runs models on its processors and on the graphics in and beside them. It is a second
//! program beside llama.cpp, for PCs with a chip by Intel. A model for it is a folder: the model, its words, and what it is.
//!
//! Intel's own server is started as it comes. It takes a key, and it is told everything in its command line: a file beside a
//! model that says how to run it (graph.pbtxt) could start programs of strangers, so none is ever fetched or read. It looks for
//! another one by itself that names more models to load (subconfig.json), and a folder with that is refused.

use crate::gguf::{Facts, Part};
use crate::machine::{Card, GIB, Machine, Maker, short_name};
use crate::program::{Installed, Runs};
use crate::server::{Abilities, Program};
use crate::tuning::{Start, Tuning};
use crate::whole::{ABOUT, json_of, size, template, text_of, thinks};
use regex::Regex;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tools::{Failure, Result};

/// Models that also look at pictures are made of several parts, and this is the one that answers.
pub const SEES: &str = "openvino_language_model.bin";
const READS: &str = "openvino_model.bin";
/// It is read without being asked for, and it can name other models and the programs that load them.
pub const ORDERS: &str = "subconfig.json";
/// Each number of a conversation is kept in one byte.
const BYTES: u64 = 1;

/// The program that was installed.
pub fn program(there: &Installed) -> Result<Program> {
    let exe = plain(&there.program).ok_or_else(|| {
        Failure::refused(format!(
            "OpenVINO only runs in folders whose names have no letters beyond A to Z, and it lies in {}. llama.cpp runs there as well.",
            there.program.display()
        ))
    })?;
    Ok(Program { exe, runs: Runs::OpenVino, ..Default::default() })
}

/// The same place with letters that this program can read. It takes its command line in an old way in which many letters are
/// lost, and people do have them in their names. Windows knows a second name of most folders, with plain letters only.
fn plain(path: &Path) -> Option<PathBuf> {
    let is_plain = |p: &PathBuf| p.to_str().is_some_and(|t| t.is_ascii());
    Some(path.to_path_buf()).filter(is_plain).or_else(|| short_name(path).filter(is_plain))
}

// The computer ------------------------------------------------------------------------------------

/// The graphics that it can work with, those with memory of their own first. It takes the first one by itself.
pub fn graphics(machine: &Machine) -> impl Iterator<Item = &Card> {
    machine.cards.iter().chain(&machine.built_in).filter(|c| c.maker == Maker::Intel)
}

/// The computer as this program sees it: cards by others do nothing for it.
pub fn seen(machine: &Machine, tuning: &Tuning) -> Machine {
    let mut out = machine.clone();
    out.cards.retain(|c| c.maker == Maker::Intel && tuning.uses_card());
    out
}

// The settings ------------------------------------------------------------------------------------

/// The settings that mean something to it. Of the graphics it can only be told to leave them alone.
pub fn known(tuning: &Tuning) -> Tuning {
    Tuning {
        context: tuning.context,
        card_layers: tuning.card_layers.filter(|n| *n == 0),
        at_once: tuning.at_once,
        remember: tuning.remember,
        idle_minutes: tuning.idle_minutes,
        ..Default::default()
    }
}

/// So many GB for conversations: at least what they may need right now, and what there is for earlier ones as well. It counts
/// in whole ones only. A question that finds no room in it gets an empty answer, without a word about that.
fn room(tuning: &Tuning, start: &Start) -> u64 {
    let states = start.facts.carried.saturating_mul(tuning.answers());
    let talk = start.facts.memory(tuning.context(start.facts).into()).saturating_add(states);
    let earlier = u64::from(tuning.remember.unwrap_or(start.remember)) << 20;
    talk.div_ceil(GIB).max(talk.saturating_add(earlier) / GIB).max(1)
}

/// The words behind the name of the program. `kept`: a folder for what is made ready for the graphics part once, so that the
/// next start is quick. The processor needs none: it starts as fast without it, and it would be as large as the model.
pub fn command(tuning: &Tuning, start: &Start, kept: &Path) -> Result<Vec<OsString>> {
    tuning.check()?;
    let folder = start.model.parent().unwrap_or(Path::new("."));
    let folder = plain(folder).ok_or_else(|| {
        Failure::refused(format!(
            "OpenVINO only finds folders whose names have no letters beyond A to Z, and this model lies in {}. Choose another folder for models on the page My PCs, or take the same model as GGUF, for llama.cpp.",
            folder.display()
        ))
    })?;
    let mut out: Vec<OsString> = vec!["--model_path".into(), folder.into()];
    for (name, value) in [
        // It makes up its mind from this and what follows, and looks at no file for that.
        ("--task", "text_generation".to_string()),
        ("--model_name", start.id.to_string()),
        ("--rest_port", start.port.to_string()),
        ("--rest_bind_address", "127.0.0.1".into()),
        // Otherwise every website could ask it something, though without the key.
        ("--allowed_origins", String::new()),
        ("--file_system_poll_wait_seconds", "0".into()),
        ("--max_num_seqs", tuning.answers().to_string()),
        ("--cache_size", room(tuning, start).to_string()),
        // As the processor does it anyway. So the room is right for the graphics part as well.
        ("--kv_cache_precision", "u8".into()),
    ] {
        out.extend([name.into(), value.into()]);
    }
    if !start.has_card || !tuning.uses_card() {
        out.extend(["--target_device".into(), "CPU".into()]);
    } else if std::fs::create_dir_all(kept).is_ok()
        && let Some(kept) = plain(kept)
    {
        out.extend(["--cache_dir".into(), kept.into()]);
    }
    Ok(out)
}

/// It does not say what a model can do, but the files of the model do.
pub fn abilities(facts: &Facts, tuning: &Tuning, version: &str) -> Abilities {
    Abilities {
        context: (u64::from(tuning.context(facts)) / tuning.answers()) as u32,
        tools: facts.tools,
        parallel_tools: facts.tools,
        pictures: facts.sees,
        efforts: vec![],
        build: format!("OpenVINO {version}"),
    }
}

// The models --------------------------------------------------------------------------------------

pub fn is_weights(name: &str) -> bool {
    name == READS || name == SEES
}

/// Its own files are pairs: how a part works, and the numbers for it.
pub fn is_part(name: &str) -> bool {
    name.strip_prefix("openvino_").is_some_and(|n| n.ends_with(".bin") || n.ends_with(".xml"))
}

/// The files without which it cannot run.
pub fn needs(sees: bool) -> Vec<String> {
    let model = if sees {
        ["openvino_language_model", "openvino_text_embeddings_model"].as_slice()
    } else {
        &["openvino_model"]
    };
    let pairs = model.iter().chain(&["openvino_tokenizer", "openvino_detokenizer"]);
    pairs.flat_map(|name| [format!("{name}.xml"), format!("{name}.bin")]).collect()
}

static ROUNDED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[-_.](?:((?:int|nf|fp|bf|q)\d+(?:[-_.]?[\w.-]+?)?)[-_.])?(?:ov|openvino)$")
        .expect("a fixed pattern")
});

/// "Qwen3-0.6B-int4-ov" is the model "Qwen3-0.6B", rounded as "OpenVINO int4".
pub fn named(folder: &str) -> (&str, String) {
    match ROUNDED.captures(folder).and_then(|c| Some((c.get(0)?, c.get(1)))) {
        Some((all, own)) if all.start() > 0 => {
            let label = own.map_or("OpenVINO".into(), |own| format!("OpenVINO {}", own.as_str()));
            (&folder[..all.start()], label)
        }
        _ => (folder, "OpenVINO".into()),
    }
}

/// By these it knows how a model writes that it wants to use a tool. From another one that would only be a strange answer:
/// https://github.com/openvinotoolkit/model_server/blob/v2026.5.1/src/llm/io_processing/chat_template/analyzer.cpp
fn calls_tools(template: &str) -> bool {
    let has = |word: &str| template.contains(word);
    [
        "<|channel|>",
        "<|tool_call>call:",
        "<param name=\"",
        "<|assistant_tool_call|>",
        "<|tool_call_start|>",
        "keep_past_thinking",
        "functools",
        "[TOOL_CALLS]",
        "<|python_tag|>",
    ]
    .into_iter()
    .any(has)
        || ["<|start|>", "<|message|>", "<|eom|>", "<|eot|>"].into_iter().all(has)
        || ["<parameter=", "</parameter>", "<function="].into_iter().all(has)
        || ["[AVAILABLE_TOOLS]", "[/AVAILABLE_TOOLS]"].into_iter().all(has)
        || ["<tool_call>", "</tool_call>"].into_iter().all(has)
}

/// Reads what the files of a folder say about the model in it.
pub fn read(folder: &Path) -> Result<Facts> {
    let about = json_of(&folder.join(ABOUT))?;
    if folder.join(ORDERS).exists() {
        return Err(Failure::refused(format!(
            "This folder holds a file that tells OpenVINO to load other things as well ({ORDERS}). The app does not run such models of strangers."
        )));
    }
    let template = template(folder);
    // Some only have it among their words.
    let talks = !template.is_empty()
        || text_of(&folder.join("openvino_tokenizer.xml")).is_ok_and(|words| words.contains("chat_template"));
    if !talks {
        return Err(Failure::refused("This one was not made for a chat, so it cannot answer here."));
    }
    let entries =
        std::fs::read_dir(folder).map_err(|e| Failure::failed(format!("{} cannot be read: {e}.", folder.display())))?;
    let weights = entries.flatten().filter(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        is_part(&name) && name.ends_with(".bin") && !name.contains("tokenizer")
    });
    let size = size(&about, BYTES);
    Ok(Facts {
        part: Part::Model,
        weights: weights.filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum(),
        tools: calls_tools(&template),
        thinks: thinks(&template),
        sees: folder.join(SEES).is_file(),
        // Groups of 32 share eight bytes more. Qwen3 0.6B took 66,600 bytes for a token of 57,344 numbers on 2026-12-28.
        per_token: size.per_token / 4 * 5,
        per_token_in_window: size.per_token_in_window / 4 * 5,
        // States are kept as they are, in four bytes.
        carried: size.carried * 4,
        ..size
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whole::{Kinds, Other};
    use crate::{library, sample};

    fn ours() -> Kinds {
        Kinds { runs: Runs::OpenVino, knows: ["qwen3_5".to_string()].into() }
    }

    #[test]
    fn what_a_folder_says_about_its_model() {
        let root = sample::folder();
        sample::openvino(&root, "qwen3", false);
        let facts = read(&root).unwrap();
        assert_eq!((facts.architecture.as_str(), facts.context, facts.layers), ("qwen3", 65_536, 2));
        assert_eq!(facts.weights, 1_024, "the lists of words are no weights");
        assert_eq!(facts.per_token, 2 * 256 * 2 / 4 * 5, "two layers, 256 numbers twice, one byte and a bit each");
        assert!(facts.tools && facts.thinks && !facts.sees);

        // How a model writes that it wants a tool has to be known, or it would only be a strange answer.
        let template = |text: &str| {
            std::fs::write(root.join("chat_template.jinja"), text).unwrap();
            read(&root).unwrap().tools
        };
        assert!(!template("{{ tools }} <say_it_with_a_tool>") && !template("<parameter=x>"));
        assert!(template("<function=f><parameter=x></parameter>") && template("[TOOL_CALLS]"));

        std::fs::remove_file(root.join("chat_template.jinja")).unwrap();
        std::fs::write(root.join("tokenizer_config.json"), "{}").unwrap();
        assert!(read(&root).unwrap_err().message.contains("not made for a chat"));
        std::fs::write(root.join("openvino_tokenizer.xml"), "<rt_info><chat_template value=\"x\"/></rt_info>").unwrap();
        assert!(read(&root).is_ok(), "some have it among their words only");
        std::fs::write(root.join(ORDERS), "{}").unwrap();
        assert!(read(&root).unwrap_err().message.contains("models of strangers"));
        assert!(!ours().belongs(ORDERS), "it is never fetched");
        std::fs::remove_dir_all(&root).unwrap();

        sample::openvino(&root, "qwen3_5", true);
        let facts = read(&root).unwrap();
        assert_eq!((facts.sees, facts.weights), (true, 2_048));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_is_one_model_beside_the_others() {
        let root = sample::folder();
        let at = root.join("OpenVINO").join("Qwen3-0.6B-int4-ov");
        sample::openvino(&at, "tomorrow", false);
        sample::openvino(&root.join("OpenVINO").join("Eyes-1B-int8-ov"), "tomorrow", true);
        sample::openvino(&root.join("OpenVINO").join("Qwen3.5-1B-int4-ov"), "qwen3_5", true);
        sample::mlx(&root.join("mlx-community").join("Qwen3-0.6B-4bit"), "qwen3");
        std::fs::write(at.join("graph.pbtxt"), "x").unwrap();
        let (library, kinds) = (library::Library::default(), ours());
        assert!(library.list(&root, None).is_empty() && library::holds_models(&root));
        let list = library.list(&root, Some(&kinds));
        let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["eyes-1b:openvino-int8", "qwen3-0.6b:openvino-int4", "qwen3.5-1b:openvino-int4"]);
        assert!(list[0].problem.as_ref().unwrap().contains("does not know this kind of model (tomorrow)"));
        let ours = &list[1];
        assert_eq!((ours.title().as_str(), ours.runs), ("Qwen3-0.6B OpenVINO int4", Runs::OpenVino));
        assert_eq!((&ours.problem, &list[2].problem), (&None, &None), "of texts it knows every kind");
        assert_eq!(ours.place(), "OpenVINO/Qwen3-0.6B-int4-ov/openvino_model.bin");

        std::fs::remove_file(at.join("openvino_detokenizer.bin")).unwrap();
        let list = library.list(&root, Some(&kinds));
        assert!(list[1].problem.as_ref().unwrap().starts_with("1 of its files are missing"), "{:?}", list[1].problem);
        library::remove(&root, &list[1], &list).unwrap();
        let left: Vec<_> = std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["graph.pbtxt"], "what does not belong to the model stays");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_of_models() {
        for (folder, name, label) in [
            ("Qwen3-0.6B-int4-ov", "Qwen3-0.6B", "OpenVINO int4"),
            ("Qwen3-0.6B-fp16-ov", "Qwen3-0.6B", "OpenVINO fp16"),
            ("Phi-4-mini-instruct-int4-cw-ov", "Phi-4-mini-instruct", "OpenVINO int4-cw"),
            ("Mistral-7B-int4-gq-ov", "Mistral-7B", "OpenVINO int4-gq"),
            ("Qwen3-8B-int8-sym-ov", "Qwen3-8B", "OpenVINO int8-sym"),
            ("Llama-3.2-3B-openvino", "Llama-3.2-3B", "OpenVINO"),
            ("Llama-3.2-3B", "Llama-3.2-3B", "OpenVINO"),
            ("ov", "ov", "OpenVINO"),
        ] {
            assert_eq!(named(folder), (name, label.to_string()), "{folder}");
        }
        for (name, belongs) in [
            ("openvino_model.xml", true),
            ("openvino_vision_embeddings_merger_model.bin", true),
            ("merges.txt", true),
            ("openvino_run.py", false),
            ("graph.pbtxt", false),
            ("model.bin", false),
        ] {
            assert_eq!(ours().belongs(name), belongs, "{name}");
        }
    }

    #[test]
    fn the_words_behind_the_name_of_the_program() {
        let root = sample::folder();
        sample::openvino(&root, "qwen3", false);
        let facts = read(&root).unwrap();
        let (file, kept) = (root.join("openvino_model.bin"), root.join("kept"));
        let go = |tuning: &Tuning, remember: u32, has_card: bool, model: &Path| {
            let (eyes, helper, spare) = (None, None, 0);
            let start = Start { id: "x:y", model, eyes, helper, facts: &facts, port: 7, has_card, spare, remember };
            command(tuning, &start, &kept)
                .map(|all| all.into_iter().skip(2).map(|w| w.into_string().unwrap()).collect::<Vec<_>>().join(" "))
        };
        let usual = go(&Tuning::default(), 100, false, &file).unwrap();
        assert_eq!(
            usual,
            "--task text_generation --model_name x:y --rest_port 7 --rest_bind_address 127.0.0.1 --allowed_origins  \
             --file_system_poll_wait_seconds 0 --max_num_seqs 1 --cache_size 1 --kv_cache_precision u8 --target_device CPU"
        );
        assert!(!kept.exists());
        let more = Tuning { at_once: Some(2), remember: Some(3_100), ..Default::default() };
        let said = go(&more, 0, true, &file).unwrap();
        assert!(said.contains("--max_num_seqs 2 --cache_size 3 ") && !said.contains("--target_device"), "{said}");
        assert!(said.contains("--cache_dir") && kept.is_dir(), "{said}");
        let alone = Tuning { card_layers: Some(0), ..more };
        assert!(go(&alone, 0, true, &file).unwrap().ends_with("--target_device CPU"));
        assert_eq!(known(&alone), alone);
        assert_eq!(known(&Tuning { card_layers: Some(9), ..Default::default() }), Tuning::default());

        // A folder that has no other name, because it is not there.
        let odd = root.join("Modelle für 中文").join("x.bin");
        let why = go(&Tuning::default(), 0, false, &odd).unwrap_err().message;
        assert!(why.contains("no letters beyond A to Z") && why.contains("GGUF"), "{why}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn room_for_conversations_in_whole_gigabytes() {
        let facts = Facts { per_token: 48 << 10, context: 1 << 20, ..Default::default() };
        let of = |remember: u32, context: u32| {
            let tuning = Tuning { context: Some(context), ..Default::default() };
            let model = Path::new("x");
            let (eyes, helper, has_card, spare) = (None, None, false, 0);
            room(&tuning, &Start { id: "", model, eyes, helper, facts: &facts, port: 7, has_card, spare, remember })
        };
        assert_eq!(of(0, 32_768), 2, "1.5 GB have to fit");
        assert_eq!((of(400, 32_768), of(1_600, 32_768)), (2, 3), "and never more than there is for them");
        assert_eq!(of(0, 4_096), 1);
    }

    #[test]
    fn the_computer_as_it_sees_it() {
        let card = |maker, gb: u64| Card { maker, memory: gb * GIB, ..Default::default() };
        let machine = Machine {
            cards: vec![card(Maker::Nvidia, 24), card(Maker::Intel, 12)],
            built_in: vec![card(Maker::Amd, 1), card(Maker::Intel, 0)],
            ..Default::default()
        };
        assert_eq!(seen(&machine, &Tuning::default()).card_memory(), 12 * GIB);
        assert_eq!(seen(&machine, &Tuning { card_layers: Some(0), ..Default::default() }).cards, []);
        assert_eq!(graphics(&machine).map(|c| c.memory / GIB).collect::<Vec<_>>(), [12, 0]);
    }

    #[test]
    fn what_this_version_knows() {
        let own = Other::openvino().unwrap();
        assert_eq!(own.models.runs, Runs::OpenVino);
        assert_eq!((own.models.lacks("anything", false), own.models.lacks("gemma4", true)), (None, None));
        assert!(own.models.lacks("whisper", true).is_some());
        assert!(own.program.address.starts_with("https://github.com/openvinotoolkit/"));
        let facts = Facts { tools: true, context: 9_000, ..Default::default() };
        let two = Tuning { at_once: Some(2), context: Some(8_192), ..Default::default() };
        let out = abilities(&facts, &two, "2026.5.1");
        assert_eq!((out.context, out.tools, out.pictures), (4_096, true, false));
        assert_eq!(out.build, "OpenVINO 2026.5.1");
    }

    /// It cannot read every letter in the name of its own folder either.
    #[test]
    fn it_is_started_by_a_name_that_it_can_read() {
        let at = |name: &str| {
            program(&Installed { version: "1".into(), build: "x".into(), program: Path::new(name).join("ovms.exe") })
        };
        assert_eq!(at("nowhere").unwrap().runs, Runs::OpenVino);
        assert!(at("nirgendwo für 中文").unwrap_err().message.contains("llama.cpp runs there"));
    }
}
