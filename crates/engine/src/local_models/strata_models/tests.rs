//! Strata and Betelgeuse, both played by this test program.

use super::*;
use crate::local_models::tests::{ask, sample, shown, stand_in, until};
use crate::local_models::{Goal, StandIn};
use crate::testkit::Lab;
use domain::clock::SystemClock;
use local::betelgeuse;
use local::machine::{Card, GIB, Maker, Memory};
use local::pretend::strata::{PIECE, PIECES, SETUP, STRATA};
use local::pretend::{self, BETELGEUSE};
use std::path::PathBuf;

const PLAY: &str = "local_models::tests::play";
const WORKS: &str = "big-35b:strata-works";
const SMALL: &str = "small:q4_k_m";

fn machine(compute: f64) -> Machine {
    let card = Card {
        name: "Pretend RTX".into(),
        maker: Maker::Nvidia,
        memory: 12 * GIB,
        free: Some(10 * GIB),
        driver: "621.24".into(),
        compute: Some(compute),
        ..Default::default()
    };
    Machine {
        system: "windows-x86_64".into(),
        cards: vec![card],
        memory: Memory { total: 48 * GIB, free: 30 * GIB },
        ..Default::default()
    }
}

/// A PC with a card of this kind. The models are small, and their names say what the setup does with them.
fn pc(compute: f64) -> StandIn {
    let mut all = Strata::own().unwrap();
    let real = all.offer("qwen4-35b-a3b-compact").unwrap().clone();
    all.models = ["Works", "Slow", "NoCard", "NoRoom", "Silent"]
        .map(|name| Offer {
            id: format!("big-35b-{}", name.to_lowercase()),
            name: "Big-35B".into(),
            label: name.into(),
            family: "big-35b".into(),
            model: name.into(),
            download: (PIECES * PIECE) as f64 / 1e9,
            ..real.clone()
        })
        .to_vec();
    let mut theirs = betelgeuse::own().unwrap();
    for builds in [&mut all.program, &mut theirs] {
        builds.address = "http://127.0.0.1:1/".into();
    }
    StandIn {
        machine: Some(Arc::new(move |_| machine(compute))),
        strata: Some((all, theirs_with(STRATA), theirs_with(SETUP))),
        betelgeuse: Some((theirs, pretend::program(PLAY, BETELGEUSE))),
        ..stand_in(1)
    }
}

/// With what the real one gets around it.
fn theirs_with(role: &str) -> Program {
    let mut out = pretend::program(PLAY, role);
    out.set.extend(strata::around(&std::env::temp_dir(), "https://example.com"));
    out
}

/// As if both had been downloaded and unpacked.
fn put(lab: &Lab) {
    let strata = Strata::own().unwrap().program.version;
    let root = lab.data.join("strata").join(format!("{strata}-nvidia"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("strata.py"), "").unwrap();
    let other = betelgeuse::own().unwrap().version;
    let bin = lab.data.join("betelgeuse").join(format!("{other}-cuda-13")).join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join(format!("bel-server{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
}

async fn install(lab: &Lab) {
    put(lab);
    for runs in [Runs::Strata, Runs::Betelgeuse] {
        lab.local.install(runs).unwrap();
    }
    until("both are installed", || !lab.local.at_work()).await;
}

fn wish(name: &str) -> Wish {
    Wish { repo: strata::FOLDER.into(), files: vec![format!("big-35b-{name}")] }
}

fn home(lab: &Lab, name: &str) -> PathBuf {
    lab.local.folder().join("strata").join(format!("big-35b-{name}"))
}

/// Which memory the setup was asked for, one line for each time.
fn runs(lab: &Lab, name: &str) -> Vec<String> {
    let text = std::fs::read_to_string(home(lab, name).join("runs.txt")).unwrap_or_default();
    text.lines().map(String::from).collect()
}

fn said(answer: std::result::Result<crate::gateway::Answer, domain::error::ProviderError>) -> String {
    answer.unwrap().response.message.text()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_of_strata_comes_runs_and_goes() {
    let lab = Lab::built(Arc::new(SystemClock), pc(8.6));
    let view = lab.local.view().await;
    let names: Vec<_> =
        view["more"].as_array().unwrap().iter().map(|e| (e["runs"].clone(), e["state"].clone())).collect();
    assert_eq!(json!(names), json!([["strata", "missing"], ["betelgeuse", "missing"]]));
    assert_eq!((view["strata"][0]["fit"].as_str(), view["strata"][0]["here"].as_bool()), (Some("shared"), Some(false)));
    let e = lab.local.order(&wish("works")).await.unwrap_err();
    assert!(e.message.contains("Strata, the program that runs this model, is not installed yet"), "{e:?}");

    // One click brings the program and the model.
    put(&lab);
    lab.local.install(Runs::Strata).unwrap();
    lab.local.order(&wish("works")).await.unwrap();
    until("the model is here", || !lab.local.at_work()).await;
    let view = lab.local.view().await;
    let there = &view["more"][0];
    assert_eq!((there["state"].as_str(), &there["problem"]), (Some("ready"), &Value::Null), "{there}");
    assert_eq!(there["there"]["devices"], json!(["Pretend RTX"]));
    assert_eq!(lab.local.downloads().unwrap().len(), 0, "{:?}", lab.local.downloads());
    let now = shown(&lab, WORKS).await;
    assert_eq!((now["title"].as_str(), now["runs"].as_str()), (Some("Big-35B Strata Works"), Some("strata")));
    assert!(now["size"].as_u64().unwrap() > PIECES * PIECE && now["problem"].is_null(), "{now}");
    assert_eq!(lab.local.view().await["strata"][0]["here"], true);
    assert!(lab.local.order(&wish("works")).await.unwrap_err().message.contains("already here"));

    assert_eq!(said(ask(&lab, "Hello", &[WORKS]).await.0), "This is strata-big-35b-works.");
    let now = shown(&lab, WORKS).await;
    let able = &now["abilities"];
    assert_eq!((able["context"].as_u64(), able["pictures"].as_bool()), (Some(32_768), Some(true)), "{able}");
    assert_eq!(runs(&lab, "works"), ["32768"], "it was ready, so nothing was made ready again");

    // What it remembers stands in the settings that only the setup makes.
    let e = lab.local.change(WORKS, Tuning { threads: Some(3), ..Default::default() }).unwrap_err();
    assert!(e.message.contains("Strata has no such setting"), "{e:?}");
    assert!(lab.local.optimize(WORKS, Goal::Balanced).unwrap_err().message.contains("finds its own"));
    lab.local.change(WORKS, Tuning { context: Some(8_192), ..Default::default() }).unwrap();
    let (answer, heard) = ask(&lab, "Hello", &[WORKS]).await;
    answer.unwrap();
    assert!(heard.iter().any(|h| h.starts_with("Making Big-35B Strata Works ready. Strata: ")), "{heard:?}");
    assert_eq!(shown(&lab, WORKS).await["abilities"]["context"], 8_192);
    assert_eq!(runs(&lab, "works"), ["32768", "8192"]);

    // A new installation has none of the engines that the settings name.
    lab.local.uninstall(Runs::Strata).await.unwrap();
    assert!(!lab.data.join("strata").join("state").exists());
    let e = ask(&lab, "Hello", &[WORKS]).await.0.unwrap_err();
    assert!(e.message.contains("Strata") && e.message.contains("not installed"), "{e:?}");
    install(&lab).await;
    ask(&lab, "Hello", &[WORKS]).await.0.unwrap();
    assert_eq!(runs(&lab, "works").len(), 3);

    // A drive that failed: the file is brought once more before the next answer.
    lab.local.stop(WORKS);
    let file = home(&lab, "works").join("models").join("big.strata");
    until("nothing reads it any more", || std::fs::write(&file, "half").is_ok()).await;
    ask(&lab, "Hello", &[WORKS]).await.0.unwrap();
    assert_eq!((std::fs::metadata(&file).unwrap().len(), runs(&lab, "works").len()), (PIECES * PIECE, 4));

    let other = lab.local.folder().join("maker").join("Small-Q4_K_M.gguf");
    sample("Small").write(&other);
    lab.local.delete(WORKS).await.unwrap();
    assert!(
        !lab.local.folder().join("strata").exists() && other.exists(),
        "nothing of it stays, and nothing else goes"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_of_strata_stops_goes_on_and_is_given_up() {
    let lab = Lab::built(Arc::new(SystemClock), pc(8.6));
    install(&lab).await;
    let d = lab.local.order(&wish("slow")).await.unwrap();
    assert!(lab.local.order(&wish("slow")).await.unwrap_err().message.contains("already on its way"));
    let file = home(&lab, "slow").join("models").join("big.strata");
    let there = || std::fs::metadata(&file).map_or(0, |m| m.len());
    until("something has come", || there() > 2 * PIECE).await;
    let shown = lab.local.view().await["downloads"][0].clone();
    assert_eq!((shown["name"].as_str(), shown["state"].as_str()), (Some("Big-35B Strata Slow"), Some("loading")));
    lab.local.stop_download(&d.id).unwrap();
    until("it stops", || !lab.local.at_work()).await;
    let before = there();
    assert!(before < PIECES * PIECE, "it ended in the middle");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(there(), before, "its program has ended too");
    assert_eq!(lab.local.view().await["models"], json!([]), "a part of it is no model");

    lab.local.resume_download(&d.id).unwrap();
    until("it goes on", || there() > before).await;
    lab.local.give_up_download(&d.id).await.unwrap();
    assert!(!lab.local.has_downloads() && !lab.local.folder().join("strata").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_strata_says_when_a_model_does_not_come() {
    let lab = Lab::built(Arc::new(SystemClock), pc(8.6));
    install(&lab).await;
    for (name, words) in [
        ("nocard", "could not make this model ready: no NVIDIA GPU found"),
        ("noroom", "not enough room on the drive with your models: 30 GB are needed, and 4.0 GB are free"),
        ("silent", "Its last words: RuntimeError: boom"),
    ] {
        let d = lab.local.order(&wish(name)).await.unwrap();
        until("it gives up", || !lab.local.at_work()).await;
        let all = lab.local.downloads().unwrap();
        let problem = all.iter().find(|one| one.id == d.id).unwrap().problem.clone().unwrap();
        assert!(problem.contains(words) && !problem.contains("--"), "{name}: {problem}");
        lab.local.give_up_download(&d.id).await.unwrap();
    }
    assert!(lab.local.order(&wish("unknown")).await.unwrap_err().message.contains("not in the list"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_decides_which_of_two_programs_runs_a_file() {
    let lab = Lab::built(Arc::new(SystemClock), pc(8.6));
    sample("Small").write(&lab.local.folder().join("maker").join("Small-Q4_K_M.gguf"));
    lab.local.look().await;
    let theirs = || Tuning { engine: Some(Runs::Betelgeuse), ..Default::default() };
    assert!(lab.local.change(SMALL, theirs()).unwrap_err().message.contains("Betelgeuse"), "it is not there yet");
    install(&lab).await;
    let runner = async || shown(&lab, SMALL).await["runner"].as_str().map(String::from);
    assert_eq!(runner().await.as_deref(), Some("llama"), "without a word from the user nothing changes");
    lab.local.change(SMALL, theirs()).unwrap();
    assert_eq!(runner().await.as_deref(), Some("betelgeuse"));
    assert_eq!(said(ask(&lab, "Hello", &[SMALL]).await.0), "This is small:q4_k_m.");
    assert!(
        lab.local.optimize(SMALL, Goal::Balanced).unwrap_err().message.contains("Let llama.cpp run this model first")
    );
    let e = lab.local.change(SMALL, Tuning { engine: Some(Runs::Strata), ..Default::default() }).unwrap_err();
    assert!(e.message.contains("does not run such files"), "{e:?}");

    // Without it llama.cpp takes over, and the model still answers.
    lab.local.uninstall(Runs::Betelgeuse).await.unwrap();
    assert_eq!(runner().await.as_deref(), Some("llama"));
    assert_eq!(said(ask(&lab, "Hello", &[SMALL]).await.0), "This is small:q4_k_m.");
    lab.local.change(SMALL, Tuning { engine: Some(Runs::Llama), ..Default::default() }).unwrap();
    assert_eq!(
        shown(&lab, SMALL).await["tuning"].get("engine"),
        None,
        "helpers with an older version know no such word"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_sees_only_what_it_can_have() {
    let lab = Lab::built(Arc::new(SystemClock), pc(8.9));
    let view = lab.local.view().await;
    assert_eq!(view["more"].as_array().unwrap().len(), 1, "Betelgeuse was not built for this card");
    lab.local.install(Runs::Betelgeuse).unwrap();
    until("it gives up", || !lab.local.at_work()).await;
    assert!(lab.local.state().motor(Runs::Betelgeuse).problem.as_ref().unwrap().contains("RTX 30 series"));

    let none = StandIn {
        machine: Some(Arc::new(|_| Machine { system: "windows-x86_64".into(), ..Default::default() })),
        ..pc(8.6)
    };
    let view = Lab::built(Arc::new(SystemClock), none).local.view().await;
    assert_eq!((&view["more"], &view["strata"]), (&json!([]), &json!([])), "without a card there is neither");
}
