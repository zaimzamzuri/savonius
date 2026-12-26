//! Plays the programs that make pictures and sounds. What comes out says what the program was told.

use super::{SLOWLY, argument, cutter, spoken};
use crate::library::below;
use crate::machine::MIB;
use crate::media::{PREVIEW, Workshop};
use crate::program::{Build, Builds};
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

pub const STUDIO: &str = "studio";
/// The same on a computer whose graphics card the program does not find.
pub const NO_CARD: &str = "studio-without-a-card";
/// With these words there is not enough memory.
pub const TOO_LARGE: &str = "larger than everything";
/// With these words nothing comes out, and the program does not say why.
pub const NOTHING: &str = "nothing at all";

/// The models and programs of the app, with files of a few bytes in the place of gigabytes. `system`: what the programs were
/// built for.
pub fn workshop(system: &str) -> Workshop {
    let mut shop = Workshop::own().expect("the app's own list is sound");
    for part in shop.models.iter_mut().flat_map(|m| m.parts.iter_mut()) {
        part.path = part.path.rsplit('/').next().unwrap_or_default().into();
        (part.repo, part.revision) = ("maker/Small-GGUF".into(), "0123456789abcdef".into());
        (part.size, part.sha256) = (part.path.len() as u64, tools::hash(part.path.as_bytes()));
    }
    for model in &mut shop.models {
        model.memory = 1_500 * MIB;
    }
    for builds in [&mut shop.pictures, &mut shop.sounds, &mut shop.films] {
        let build = |id: &str, any_card| Build {
            id: id.into(),
            name: format!("The {id} one"),
            system: system.into(),
            any_card,
            files: vec![],
            ..builds.builds[0].clone()
        };
        let all =
            [("vulkan", true), ("cpu", false)].map(|(id, card)| Build { maker: None, driver: None, ..build(id, card) });
        builds.builds = if builds.title == "FFmpeg" { vec![build("cpu", false)] } else { all.to_vec() };
    }
    shop
}

/// Puts a program where the app would have put it.
pub fn put_program(builds: &Builds, root: &Path) {
    for build in &builds.builds {
        let folder = root.join(builds.name_of(build));
        std::fs::create_dir_all(&folder).expect("the folder of a test can be written");
        std::fs::write(folder.join(format!("{}{}", builds.program, std::env::consts::EXE_SUFFIX)), "")
            .expect("and a file in it");
    }
}

/// Puts the files of these models into the folder for models.
pub fn put_models(shop: &Workshop, folder: &Path, ids: &[&str]) {
    for part in shop.models.iter().filter(|m| ids.contains(&m.id.as_str())).flat_map(|m| &m.parts) {
        let file = below(folder, &part.place());
        std::fs::create_dir_all(file.parent().unwrap_or(folder)).expect("the folder of a test can be written");
        std::fs::write(file, &part.path).expect("and a file in it");
    }
}

fn bar(step: u32, of: u32) {
    print!("\r  |{:<20}| {step}/{of} -   1.50s/it - ETA 00:03\u{1b}[K", "=".repeat((step * 20 / of) as usize));
    let _ = std::io::stdout().flush();
}

pub(super) fn play(role: &str, args: &[String]) -> ! {
    let end = |code: i32| -> ! { std::process::exit(code) };
    if cutter::is_meant(args) {
        end(cutter::play(args));
    }
    if args.iter().any(|a| a == "--list-devices") {
        // The test program has begun a line of its own.
        println!("\n{}CPU\tPretend processor", if role == NO_CARD { "" } else { "Vulkan0\tPretend RTX\n" });
        end(0);
    }
    let told = |name: &str| argument(args, name).unwrap_or_default().to_string();
    let read = |path: String| std::fs::read_to_string(path).unwrap_or_default();
    if told("--task") == "asr" {
        let words = cutter::words_of(&std::fs::read(told("--audio")).unwrap_or_default(), &told("--request-option"));
        let _ = std::fs::write(told("--words-out"), words);
        end(0);
    }
    let heard = args.iter().any(|a| a == "--task");
    let request: Value = serde_json::from_str(&read(told("--request-sequence"))).unwrap_or_default();
    let words = if heard {
        request["requests"][0]["text"].as_str().unwrap_or_default().into()
    } else {
        read(told("--prompt-file"))
    };
    let _ = std::fs::write(std::env::temp_dir().join("unpacked.txt"), "");
    println!("  |####                | 20/100 - 403.07MB/s");
    bar(1, 4);
    if words.contains(SLOWLY) {
        std::thread::sleep(Duration::from_secs(60));
    }
    if words.contains(TOO_LARGE) {
        println!("\n[ERROR] ggml_vulkan: Device memory allocation of size 99 failed: Out Of Memory");
        end(1);
    }
    if !heard {
        let _ = std::fs::write(told("--preview-path"), format!("so far: {words}"));
        debug_assert!(told("--preview-path").ends_with(PREVIEW));
    }
    (2..=4).for_each(|step| bar(step, 4));
    println!("\n[I] sample completed in 6.00 s --- executor.cpp:22");
    if words.contains(NOTHING) {
        end(0);
    }
    let (place, bytes) = if heard {
        (Path::new(&told("--out-dir")).join("result.wav"), spoken(&request["requests"][0].to_string()))
    } else {
        let more = [("-M", "mode"), ("-W", "width"), ("-H", "height"), ("-s", "seed"), ("--video-frames", "frames")];
        let mut out = more.map(|(name, word)| format!("{word} {}\n", told(name))).concat();
        out.push_str(&format!("first {}\nwords {words}", read(told("-i"))));
        (told("-o").into(), out.into_bytes())
    };
    let _ = std::fs::write(place, bytes);
    end(0)
}
