//! What is made on this computer, from the click to the gallery, with a program in the place of both real ones that this test
//! program plays itself.

use super::*;
use crate::desk::Desk;
use crate::local_models::StandIn;
use crate::local_models::tests::{Faces, SMALL, ask, awake, sample, stand_in, until};
use crate::runs::Ask;
use crate::testkit::{DAILY, Lab, ended, has_tool, listed, question, use_tool, yes};
use domain::clock::{DAY, ManualClock, SystemClock};
use domain::task::{Mode, RunStatus};
use local::library::below;
use local::machine::Machine;
use local::pretend::studio::{self, NO_CARD, NOTHING, STUDIO, TOO_LARGE};
use local::pretend::{self, SLOWLY};
use mock::Reply;
use std::path::Path;

/// Not a test: the others start this program once more with this name, and then it plays the programs.
#[test]
#[ignore = "started by other tests"]
fn play() {
    pretend::play();
}

pub(crate) fn with_studio(role: &str, stand_in: StandIn) -> StandIn {
    let program = pretend::program("media::tests::play", role);
    StandIn { workshop: Some((studio::workshop("windows-x64"), program)), ..stand_in }
}

/// All programs are here, and these models.
pub(crate) async fn put_in(lab: &Lab, models: &[&str]) {
    for side in Side::ALL {
        studio::put_program(lab.media.builds(side), &lab.media.root(side));
        lab.media.install(side).unwrap();
    }
    until("all programs are here", || !lab.media.is_at_work()).await;
    studio::put_models(lab.local.workshop(), &lab.local.folder(), models);
    lab.local.look().await;
}

async fn lab(models: &[&str]) -> Lab {
    let lab = Lab::built(Arc::new(SystemClock), with_studio(STUDIO, stand_in(1)));
    put_in(&lab, models).await;
    lab
}

fn wish(makes: Makes, words: &str) -> Wish {
    let (model, seed, first) = (None, Some(7), None);
    Wish { makes, model, words: words.into(), values: Map::new(), seed, first, conversation_id: None, run_id: None }
}

async fn made(desk: &Desk, wish: &Wish) -> Piece {
    let piece = desk.media.make(wish).await.unwrap();
    desk.media.wait(&piece.id, &CancellationToken::new()).await.unwrap()
}

fn inside(desk: &Desk, piece: &Piece) -> String {
    let file = piece.artifact_id.as_ref().unwrap_or_else(|| panic!("{piece:?}"));
    String::from_utf8_lossy(&desk.shelf.bytes(file).unwrap()).into_owned()
}

fn status(desk: &Desk, id: &str) -> MediaStatus {
    desk.media.piece(id).unwrap().status
}

#[tokio::test(flavor = "multi_thread")]
async fn one_is_made_after_the_other_and_stays_in_the_gallery() {
    let lab = lab(&["z-image-turbo", "fastwan", "ace-step", "moss-soundeffect"]).await;
    let mut fox = wish(Makes::Picture, "  A red fox, sitting in the \"OPEN\" snow!\nPhoto. ");
    fox.values.insert("width".into(), json!(512));
    let (first, second) =
        (lab.media.make(&fox).await.unwrap(), lab.media.make(&wish(Makes::Sound, "Rain")).await.unwrap());
    assert_eq!((first.model.as_str(), first.seed, first.status), ("z-image-turbo", 7, MediaStatus::Waiting));
    let fox = lab.media.wait(&first.id, &CancellationToken::new()).await.unwrap();
    let text = inside(&lab, &fox);
    assert!(text.starts_with("mode img_gen\nwidth 512\nheight 1024\nseed 7\n"), "{text}");
    assert!(text.ends_with("words A red fox, sitting in the \"OPEN\" snow!\nPhoto."), "{text}");
    assert_eq!(fox.name.as_deref(), Some("a-red-fox-sitting-in-the-open-snow-photo.png"));
    assert_eq!((fox.mime.as_deref(), fox.seconds, fox.problem.as_ref()), (Some("image/png"), None, None));
    assert!(fox.started_at.is_some() && fox.finished_at >= fox.started_at);
    let rain = lab.media.wait(&second.id, &CancellationToken::new()).await.unwrap();
    assert_eq!((rain.mime.as_deref(), rain.seconds.is_some()), (Some("audio/wav"), true));

    // The clip goes on from the picture.
    let mut clip = wish(Makes::Video, "The fox runs");
    clip.first.clone_from(&fox.artifact_id);
    let clip = made(&lab, &clip).await;
    assert!(inside(&lab, &clip).contains("frames 73\nfirst mode img_gen"), "{}", inside(&lab, &clip));
    assert_eq!((clip.mime.as_deref(), clip.seconds), (Some("video/webm"), Some(3.0)));

    let names = |filter: &Filter| lab.media.list(filter).unwrap().into_iter().map(|p| p.words).collect::<Vec<_>>();
    let all = names(&Filter::default());
    assert_eq!((all.len(), all[0].as_str(), all[1].as_str()), (3, "The fox runs", "Rain"), "the newest first");
    assert_eq!(names(&Filter { makes: Some(Makes::Sound), ..Default::default() }), ["Rain"]);
    assert_eq!(names(&Filter { before: Some(clip.id), limit: Some(1), ..Default::default() }), ["Rain"]);

    let left = std::fs::read_dir(lab.media.at_work_in()).map_or(0, Iterator::count);
    assert_eq!(left, 0, "nothing stays behind where they were made");
    lab.media.delete(&rain.id).unwrap();
    assert!(lab.shelf.get(rain.artifact_id.as_ref().unwrap()).is_err() && lab.media.piece(&rain.id).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_made_says_so_at_once() {
    let lab = lab(&["z-image-turbo", "moss-soundeffect"]).await;
    let why = async |wish: Wish| lab.media.make(&wish).await.unwrap_err().message;
    assert_eq!(why(wish(Makes::Picture, " \n")).await, "Write what it should be.");
    assert!(why(wish(Makes::Picture, &"x".repeat(LONGEST + 1))).await.contains("up to 10000 letters"));
    assert!(why(wish(Makes::Music, "Piano")).await.contains("music is not here yet. One click on the page Media"));
    let other = |model: &str| Wish { model: Some(model.into()), ..wish(Makes::Picture, "A fox") };
    assert!(why(other("z-image-turbo-small")).await.starts_with("Z-Image-Turbo"));
    assert!(why(other("moss-soundeffect")).await.contains("no model \"moss-soundeffect\" for pictures"));
    let first = Wish { first: Some("art_nothing".into()), ..wish(Makes::Picture, "A fox") };
    assert!(why(first).await.contains("cannot go on from a picture"));
    let mut wide = wish(Makes::Picture, "A fox");
    wide.values.insert("width".into(), json!(99_999));
    assert_eq!(why(wide).await, "Width may be from 256 to 2048.");
    assert!(lab.media.waiting().unwrap().is_empty() && lab.media.list(&Filter::default()).unwrap().is_empty());
    let nobody = Lab::built(Arc::new(SystemClock), with_studio(STUDIO, stand_in(1)));
    let e = nobody.media.make(&wish(Makes::Picture, "A fox")).await.unwrap_err();
    assert!(e.message.contains("The program that makes it is not here yet"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_is_stopped_or_fails_does_not_hold_up_the_next() {
    let lab = lab(&["z-image-turbo"]).await;
    let ask = async |words: &str| lab.media.make(&wish(Makes::Picture, words)).await.unwrap().id;
    let (slow, waits, large) = (ask(SLOWLY).await, ask("never made").await, ask(TOO_LARGE).await);
    let (silent, last) = (ask(NOTHING).await, ask("A hare").await);
    until("it is a quarter done", || lab.media.state().now.as_ref().is_some_and(|n| n.stand.share > 0.2)).await;
    let view = lab.media.view().await.unwrap();
    assert_eq!((view["now"]["id"].as_str(), view["now"]["what"].as_str()), (Some(slow.as_str()), Some("making")));
    assert_eq!(view["waiting"].as_array().unwrap().len(), 5);
    assert!(lab.media.delete(&slow).unwrap_err().message.contains("Stop it first"));
    assert!(lab.media.delete_model("z-image-turbo").await.unwrap_err().message.contains("still to be made"));
    assert!(lab.media.uninstall(Side::Pictures).await.unwrap_err().message.contains("still to be made"));
    lab.media.stop(&waits).unwrap();
    lab.media.stop(&slow).unwrap();
    let never = CancellationToken::new();
    assert_eq!(lab.media.wait(&last, &never).await.unwrap().status, MediaStatus::Done);
    let problem = |id: &str| lab.media.piece(id).unwrap().problem.unwrap_or_default();
    assert_eq!(
        [&slow, &waits, &large, &silent].map(|id| status(&lab, id).as_str()),
        ["STOPPED", "STOPPED", "FAILED", "FAILED"]
    );
    assert!(problem(&large).contains("not enough memory") && problem(&silent).contains("without a result"));
    lab.media.stop(&last).unwrap();
    assert_eq!(status(&lab, &last), MediaStatus::Done, "what is done stays as it is");
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_nothing_begins_by_itself() {
    let lab = lab(&["z-image-turbo"]).await;
    let done = made(&lab, &wish(Makes::Picture, "A fox")).await;
    let ask = async |words: &str| lab.media.make(&wish(Makes::Picture, words)).await.unwrap().id;
    let (slow, waits) = (ask(SLOWLY).await, ask("A hare").await);
    until("it is being made", || lab.media.preview(&slow).is_none() && status(&lab, &slow) == MediaStatus::Working)
        .await;
    lab.media.close();
    until("the program has ended", || lab.media.state().now.is_none()).await;
    let again = lab.start_again_with(with_studio(STUDIO, stand_in(1)));
    again.local.look().await;
    assert_eq!([&slow, &waits, &done.id].map(|id| status(&again, id).as_str()), ["FAILED", "STOPPED", "DONE"]);
    assert_eq!(again.media.piece(&slow).unwrap().problem.as_deref(), Some(CLOSED));
    assert!(inside(&again, &done).contains("A fox") && !again.media.at_work_in().exists());
    assert_eq!(
        made(&again, &wish(Makes::Picture, "A hare")).await.status,
        MediaStatus::Done,
        "the program is still known"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gallery_is_not_cleared_away_with_files_that_nobody_needs() {
    let clock = ManualClock::at(1_000 * DAY);
    let lab = Lab::built(clock.clone(), with_studio(STUDIO, stand_in(1)));
    put_in(&lab, &["z-image-turbo", "fastwan"]).await;
    let fox = made(&lab, &wish(Makes::Picture, "A fox")).await;
    let own = lab.shelf.add(&Owner::default(), "own.png", "image/png", b"PNG").unwrap();
    let loose = lab.shelf.add(&Owner::default(), "loose.png", "image/png", b"PNG").unwrap();
    let clip = Wish { first: Some(own.id.clone()), ..wish(Makes::Video, "It moves") };
    assert_eq!(made(&lab, &clip).await.status, MediaStatus::Done);
    clock.advance(3 * DAY);
    assert_eq!(lab.desk.forget_unsent_files().unwrap(), 1);
    assert!(lab.shelf.get(&loose.id).is_err() && lab.shelf.get(&own.id).is_ok());
    assert!(inside(&lab, &fox).contains("A fox"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_answers_makes_room_and_comes_back() {
    let lab = lab(&["z-image-turbo"]).await;
    sample("Small").write(&lab.local.folder().join("maker/Small-GGUF/Small-Q4_K_M.gguf"));
    lab.local.look().await;
    ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
    assert_eq!(awake(&lab), [SMALL]);
    let slow = lab.media.make(&wish(Makes::Picture, SLOWLY)).await.unwrap().id;
    until("it is being made", || lab.media.state().now.as_ref().is_some_and(|n| n.stand.what == "making")).await;
    assert!(awake(&lab).is_empty(), "the card is free for the picture");
    let ((answer, heard), ()) = tokio::join!(ask(&lab, "Hello", &[SMALL]), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(awake(&lab).is_empty());
        lab.media.stop(&slow).unwrap();
    });
    answer.unwrap();
    assert_eq!(heard[0], "Small Q4_K_M is loaded as soon as the picture is ready.");

    // The parts of a model for pictures are no models that answer.
    assert_eq!(lab.local.view().await["models"].as_array().unwrap().len(), 2, "Small, and the part that also answers");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mac_that_is_too_old_is_told_before_anything_comes() {
    let on = |macos: u32| {
        let mut shop = studio::workshop("macos-aarch64");
        shop.pictures.builds.iter_mut().for_each(|b| b.macos = 26);
        let machine = move |_: usize| Machine { system: "macos-aarch64".into(), macos, ..Default::default() };
        let program = pretend::program("media::tests::play", STUDIO);
        let machine: Arc<dyn Fn(usize) -> Machine + Send + Sync> = Arc::new(machine);
        Lab::built(
            Arc::new(SystemClock),
            StandIn { workshop: Some((shop, program)), machine: Some(machine), ..stand_in(1) },
        )
    };
    let lab = on(15);
    let no = lab.media.set_up("z-image-turbo").await.unwrap_err().message;
    assert!(no.contains("macOS 26") && no.contains("Software Update"), "{no}");
    assert!(lab.local.downloads().unwrap().is_empty() && !lab.media.is_at_work());
    let engines = lab.media.view().await.unwrap()["engines"].clone();
    assert!(engines["pictures"]["lacks"] == no.as_str() && engines["sounds"]["lacks"].is_null(), "{engines}");
    on(26).media.check(Side::Pictures).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_best_program_that_finds_a_card_is_taken() {
    let build = |lab: &Lab| match lab.media.find_engine(Side::Pictures) {
        Standing::Ready(e) => e.backend,
        _ => "none".into(),
    };
    let lab = lab(&[]).await;
    assert_eq!(build(&lab), "vulkan");
    studio::put_program(lab.media.builds(Side::Pictures), &lab.media.root(Side::Pictures));
    let old = lab.media.root(Side::Pictures).join("master-9-old");
    std::fs::create_dir_all(&old).unwrap();
    lab.settings.change(|s| s.media.choose(Side::Pictures, "cpu".into())).unwrap();
    lab.media.install(Side::Pictures).unwrap();
    assert!(lab.media.install(Side::Pictures).unwrap_err().message.contains("already"));
    until("it is here", || !lab.media.is_at_work()).await;
    assert!(build(&lab) == "cpu" && !old.exists());
    lab.media.uninstall(Side::Pictures).await.unwrap();
    assert!(build(&lab) == "none" && !lab.media.is_ready(Makes::Picture));
    assert_eq!(lab.media.view().await.unwrap()["engines"]["pictures"]["state"], "missing");

    let blind = Lab::built(Arc::new(SystemClock), with_studio(NO_CARD, stand_in(1)));
    put_in(&blind, &[]).await;
    assert_eq!(build(&blind), "cpu", "the one for a card does not find it");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_click_brings_what_is_missing_and_what_others_need_stays() {
    let shop = studio::workshop("windows-x64");
    let mut files: Vec<(&'static str, Vec<u8>)> = Vec::new();
    for part in shop.models.iter().flat_map(|m| &m.parts) {
        let path: &'static str = Box::leak(part.path.clone().into_boxed_str());
        if files.iter().all(|f| f.0 != path) {
            files.push((path, path.as_bytes().to_vec()));
        }
    }
    let faces = Faces::start(files).await;
    let stand_in = StandIn { home: Some(faces.address.clone()), ..stand_in(1) };
    let lab = Lab::built(Arc::new(SystemClock), with_studio(STUDIO, stand_in));
    for side in Side::ALL {
        studio::put_program(lab.media.builds(side), &lab.media.root(side));
    }
    let model = async |id: &str| {
        let view = lab.media.view().await.unwrap();
        view["models"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone()
    };
    assert_eq!(model("z-image-turbo").await["missing"], model("z-image-turbo").await["size"]);
    faces.open.store(false, std::sync::atomic::Ordering::SeqCst);
    lab.media.set_up("z-image-turbo").await.unwrap();
    lab.media.set_up("z-image-turbo").await.unwrap();
    let coming = lab.local.downloads().unwrap();
    let names: Vec<&str> = coming.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names.len(), 3, "the second click changes nothing: {names:?}");
    assert!(names[0] == "Z-Image-Turbo" && names[1].starts_with("Z-Image-Turbo: "), "{names:?}");
    assert_eq!(model("z-image-turbo").await["coming"].as_array().unwrap().len(), 3);
    faces.open.store(true, std::sync::atomic::Ordering::SeqCst);
    until("the model is here", || lab.media.is_ready(Makes::Picture) && !lab.local.has_downloads()).await;
    lab.media.set_up("z-image-turbo-small").await.unwrap();
    until("the small one, too", || lab.local.makers().len() == 2 && !lab.local.has_downloads()).await;
    assert_eq!(made(&lab, &wish(Makes::Picture, "A fox")).await.model, "z-image-turbo");
    lab.settings.change(|s| drop(s.media.models.insert("picture".into(), "z-image-turbo-small".into()))).unwrap();
    assert_eq!(made(&lab, &wish(Makes::Picture, "A fox")).await.model, "z-image-turbo-small");

    let there = |id: &str| {
        let parts = &shop.model(id).unwrap().parts;
        parts.iter().map(|p| below(&lab.local.folder(), &p.place()).exists()).collect::<Vec<_>>()
    };
    lab.media.delete_model("z-image-turbo").await.unwrap();
    assert_eq!(there("z-image-turbo").iter().filter(|t| **t).count(), 2, "the other one needs them");
    assert_eq!(there("z-image-turbo-small"), [true, true, true]);
    assert!(lab.media.is_ready(Makes::Picture));
    lab.media.delete_model("z-image-turbo-small").await.unwrap();
    let left: Vec<&str> = shop.models[1]
        .parts
        .iter()
        .filter(|p| below(&lab.local.folder(), &p.place()).exists())
        .map(|p| p.path.as_str())
        .collect();
    assert_eq!(left, ["Qwen3-4B-Q4_K_M.gguf"], "this one also answers in the chat");
}

/// A chat with a model that uses tools, on a computer that can make pictures.
async fn with_tools(models: &[&str]) -> Lab {
    let mut lab = Lab::built(Arc::new(SystemClock), with_studio(STUDIO, stand_in(1)));
    lab.add("alpha", DAILY, "", vec![listed("gpt-oss-120b", 128_000, "tools response_format structured_outputs")])
        .await;
    put_in(&lab, models).await;
    lab
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_has_a_picture_made_and_puts_it_into_the_project() {
    let lab = with_tools(&["z-image-turbo"]).await;
    let place = lab.project(&[("index.html", "<h1>Kedai</h1>\n")], "ASK_BEFORE_WRITE");
    let runs = lab.runs();
    let picture = |path: &str| use_tool("make_picture", json!({ "words": "A red fox", "width": 512, "path": path }));
    lab.mock("alpha").will("gpt-oss-120b", [picture("fox.html"), picture("img/fox.png"), Reply::Text("Done.".into())]);
    let ask = Ask {
        conversation_id: place.conversation_id.clone(),
        text: "Make a picture of a fox for the page".into(),
        mode: Some(Mode::Smart),
        ..Default::default()
    };
    let id = runs.ask(&ask).unwrap().id;
    let asked = question(&lab).await;
    assert_eq!(asked.question.summary, "Make a picture: A red fox, and save it as img/fox.png");
    assert_eq!(
        (asked.question.details["path"].as_str(), asked.question.details["new"].as_bool()),
        (Some("img/fox.png"), Some(true))
    );
    assert!(lab.media.waiting().unwrap().is_empty(), "nothing is made before the yes");
    yes(&lab, &asked, true);
    let run = ended(&runs, &id).await;
    assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&id));
    let seen = lab.mock("alpha").seen();
    assert!(has_tool(&seen[0].body, "make_picture") && !has_tool(&seen[0].body, "make_music"), "only what can be made");
    let said = seen.last().unwrap().body.to_string();
    assert!(said.contains("has to end in .png") && said.contains("It is saved as img/fox.png"), "{said}");

    let pieces = lab.media.of_conversation(place.conversation_id.as_ref().unwrap()).unwrap();
    assert_eq!((pieces.len(), pieces[0].run_id.as_deref()), (1, Some(id.as_str())));
    assert_eq!(lab.file("img/fox.png"), inside(&lab, &pieces[0]));
    let step = lab
        .toolbox
        .steps(place.conversation_id.as_ref().unwrap())
        .unwrap()
        .into_iter()
        .rfind(|s| s["tool"] == "make_picture");
    lab.toolbox.undo(step.unwrap()["id"].as_str().unwrap(), place.workspace.as_ref().unwrap()).unwrap();
    assert!(!lab.folder.join("project/img/fox.png").exists(), "it can be taken back like every other change");
    // The chat goes, the gallery stays.
    lab.desk.forget_conversation(place.conversation_id.as_ref().unwrap()).unwrap();
    assert!(inside(&lab, &lab.media.piece(&pieces[0].id).unwrap()).contains("A red fox"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_in_the_chat_also_stops_the_picture() {
    let lab = with_tools(&["z-image-turbo"]).await;
    let runs = lab.runs();
    lab.mock("alpha").will("gpt-oss-120b", [use_tool("make_picture", json!({ "words": SLOWLY }))]);
    let ask = |text: &str| Ask { text: text.into(), mode: Some(Mode::Smart), ..Default::default() };
    let id = runs.ask(&ask("Draw a fox")).unwrap().id;
    until("it is being made", || lab.media.state().now.as_ref().is_some_and(|n| n.stand.what == "making")).await;
    runs.stop(&id).unwrap();
    ended(&runs, &id).await;
    until("it stops", || !lab.media.is_at_work()).await;
    assert_eq!(lab.media.list(&Filter::default()).unwrap()[0].status, MediaStatus::Stopped);
    // The other way round the model hears of it.
    lab.mock("alpha")
        .will("gpt-oss-120b", [use_tool("make_picture", json!({ "words": SLOWLY })), Reply::Text("Fine.".into())]);
    let id = runs.ask(&ask("Draw another fox")).unwrap().id;
    until("it is being made", || lab.media.state().now.as_ref().is_some_and(|n| n.stand.what == "making")).await;
    let now = lab.media.waiting().unwrap()[0].id.clone();
    lab.media.stop(&now).unwrap();
    assert_eq!(ended(&runs, &id).await.status, RunStatus::Completed);
    assert!(lab.mock("alpha").seen().last().unwrap().body.to_string().contains("The user has stopped it."));
}

#[test]
fn names_of_files_come_from_the_words() {
    let name = |words: &str| name_for(words, Makes::Picture);
    assert_eq!(name("  ../../A \"red\" fox: 50% & more?  "), "a-red-fox-50-more.png");
    assert_eq!(name("Ein Fuchs im Schnee, grün und weiß"), "ein-fuchs-im-schnee-grün-und-weiß.png");
    assert_eq!(name("!?"), "picture.png");
    assert_eq!(name(&"x".repeat(400)), "picture.png");
    let long = name(&"word ".repeat(30));
    assert!(Path::new(&long).file_stem().unwrap().len() <= NAME, "{long}");
    assert_eq!(name_for("Rain", Makes::Sound), "rain.wav");
}
