//! Videos from the first file to the finished one, with this test program in the place of FFmpeg and of the model that writes
//! down words. A video for it is a small file that says what is in it.

use super::*;
use crate::local_models::tests::{stand_in, until};
use crate::media::Side;
use crate::media::tests::{put_in, with_studio};
use crate::runs::Ask;
use crate::testkit::{DAILY, Lab, ended, listed, use_tool};
use domain::clock::SystemClock;
use domain::task::RunStatus;
use local::pretend::SLOWLY;
use local::pretend::cutter::{DAMAGED, Reel};
use local::pretend::studio::STUDIO;
use mock::Reply;

struct Place {
    lab: Lab,
    folder: PathBuf,
}

impl Place {
    async fn new(models: &[&str]) -> Self {
        let lab = Lab::built(Arc::new(SystemClock), with_studio(STUDIO, stand_in(1)));
        put_in(&lab, models).await;
        Self { lab, folder: local::sample::folder() }
    }
    /// A file with a pretend video in it.
    fn file(&self, name: &str, reel: &Reel) -> Found {
        let path = self.folder.join(name);
        reel.put(&path);
        Found { path: Some(path.to_string_lossy().into_owned()), artifact_id: None }
    }
    /// A film with one video of ten seconds, in which somebody speaks from 0.5 to 2 and from 4.5 to 7, with an "um" at 3.5.
    async fn film(&self) -> String {
        let film = self.lab.films.begin("Holiday", None).unwrap().id;
        self.lab.desk.add_to_film(&film, &self.file("beach.mp4", &Reel::default()), "you").await.unwrap();
        self.ready(&film).await;
        film
    }
    async fn ready(&self, film: &str) {
        until("everything about the video is done", || self.lab.films.state().shown(film).0.is_empty()).await;
    }
    async fn done(&self, film: &str, task: Task) -> Result<()> {
        self.lab.desk.film_work(film, task)?.end(&CancellationToken::new()).await
    }
    fn change(&self, film: &str, changes: Value) -> Result<Vec<String>> {
        let wishes: Vec<Wish> = serde_json::from_value(changes).unwrap();
        self.lab.films.apply(film, &wishes, &Lines::new(), "you")
    }
    fn long(&self, film: &str) -> i64 {
        self.lab.films.open(film).unwrap().cut.long()
    }
    fn view(&self, film: &str) -> Value {
        self.lab.films.view(film, None).unwrap()
    }
}

fn words(language: &str) -> Task {
    Task::Words { file: "a".into(), language: language.into() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_is_opened_cut_and_taken_back() {
    let p = Place::new(&[]).await;
    let film = p.film().await;
    let view = p.view(&film);
    let file = &view["files"][0];
    assert_eq!((&file["letter"], &file["ready"], &file["long"]), (&json!("a"), &json!(true), &json!(10_000)));
    assert_eq!(file["scenes"].as_array().unwrap().len(), 2, "{file}");
    assert_eq!(
        (&view["long"], &view["cut"]["width"], &view["cut"]["fps"]),
        (&json!(10_000), &json!(1_920), &json!(30))
    );
    let copy = p.lab.films.behind(view["play"].as_str().unwrap(), "a", "preview.mp4").unwrap();
    assert!(copy.0.is_file() && copy.1.is_none());
    let of = |ticket: &str, letter: &str, name: &str| p.lab.films.behind(ticket, letter, name);
    let ticket = view["play"].as_str().unwrap();
    assert!(of("play_x", "a", "preview.mp4").is_none() && of(ticket, "../a", "preview.mp4").is_none());
    assert!(of(ticket, "a", "sound.pcm").is_none(), "nothing but what the window shows");

    // Quiet: 0–0.5, 2–3.5, 3.8–4.5 and 7–10 seconds. A quarter of a second stays of each pause between two sounds.
    let said = p.change(&film, json!([{ "do": "tighten" }])).unwrap();
    assert!(said[0].starts_with("Cut 3 pauses") && said[0].contains("not looked for in a"), "{said:?}");
    // Half a second at the beginning is no pause yet. Of the silence at the end only its first part stays.
    assert_eq!(p.long(&film), 500 + 1_500 + 250 + 300 + 250 + 2_500 + 125);
    let title = json!([{ "do": "title", "text": "Hello", "from": 0, "to": 2 }, { "do": "shape", "shape": "tall" }]);
    p.change(&film, title).unwrap();
    let steps = p.view(&film)["steps"].as_array().unwrap().len();
    assert_eq!(
        (steps, p.lab.films.get(&film).unwrap().step),
        (4, 3),
        "began, added, tightened, and two changes in one"
    );
    p.lab.films.go_to(&film, 1).unwrap();
    assert_eq!((p.long(&film), p.view(&film)["steps"].as_array().unwrap().len()), (10_000, 4), "they can come back");
    p.lab.films.go_to(&film, 3).unwrap();
    assert_eq!(p.lab.films.open(&film).unwrap().cut.titles[0].text, "Hello");
    for (by, step) in [(-1, 2), (-1, 1), (-1, 0), (-1, 0), (1, 1), (1, 2), (1, 3), (1, 3)] {
        p.lab.films.go_by(&film, by).unwrap();
        assert_eq!(p.lab.films.get(&film).unwrap().step, step, "a step on from where it is, and never past the end");
    }
    assert!(p.lab.films.go_by("film_gone", 1).is_err());
    p.lab.films.go_to(&film, 1).unwrap();
    assert!(p.lab.films.go_to(&film, 9).unwrap_err().message.contains("not kept"));
    p.change(&film, json!([{ "do": "remove", "from": 5, "to": 10 }])).unwrap();
    assert_eq!(
        (p.long(&film), p.view(&film)["steps"].as_array().unwrap().len()),
        (5_000, 3),
        "another way from here on"
    );
    let e = p.change(&film, json!([{ "do": "split", "at": 1 }, { "do": "trim", "id": "c99" }])).unwrap_err();
    assert!(e.message.contains("Nothing was changed"), "{e:?}");
    assert_eq!(p.lab.films.open(&film).unwrap().cut.clips.len(), 1);

    // After a new start everything is as it was.
    let desk = p.lab.start_again_with(with_studio(STUDIO, stand_in(1)));
    let view = desk.films.view(&film, None).unwrap();
    assert_eq!((&view["long"], &view["files"][0]["ready"]), (&json!(5_000), &json!(true)));
    let listed = desk.films.list().unwrap();
    assert_eq!(
        (&listed[0]["long"], &listed[0]["cover"], &listed[0]["cover_kind"]),
        (&json!(5_000), &json!("a"), &json!("video"))
    );
    let copy = desk.films.folder(&film, "a");
    desk.films.delete(&film).unwrap();
    assert!(desk.films.list().unwrap().is_empty() && !copy.exists());
    assert!(p.folder.join("beach.mp4").is_file(), "the user's own file is not touched");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_film_takes_its_shape_from_the_first_file() {
    let p = Place::new(&[]).await;
    let film = p.lab.films.begin("  A   phone video ", None).unwrap();
    assert_eq!(film.title, "A phone video");
    let song = Reel { kind: "sound".into(), seconds: 60.0, ..Default::default() };
    let song = p.file("song.mp3", &song);
    let (letter, said) = p.lab.desk.add_to_film(&film.id, &song, "you").await.unwrap();
    assert!(letter == "a" && said.contains("once the film has a picture"), "{said}");
    let tall = Reel { width: 1_080, height: 1_920, seconds: 4.0, ..Default::default() };
    let tall = p.file("tall.mp4", &tall);
    assert_eq!(p.lab.desk.add_to_film(&film.id, &tall, "you").await.unwrap().0, "b");
    assert_eq!(p.lab.desk.add_to_film(&film.id, &tall, "you").await.unwrap().0, "b", "the same file is one file");
    let cut = p.lab.films.open(&film.id).unwrap().cut;
    assert_eq!((cut.width, cut.height, cut.long(), cut.clips.len()), (1_080, 1_920, 8_000, 2));
    p.lab.desk.add_to_film(&film.id, &song, "you").await.unwrap();
    let cut = p.lab.films.open(&film.id).unwrap().cut;
    assert_eq!((cut.sounds.len(), cut.sounds[0].volume, cut.long()), (1, 20, 8_000), "music lies under what is said");
    let photo = Reel { kind: "picture".into(), ..Default::default() };
    assert_eq!(p.lab.desk.add_to_film(&film.id, &p.file("photo.png", &photo), "you").await.unwrap().0, "d", "not c");
    for (name, why) in [("gone.mp4", "There is no file"), (DAMAGED, "damaged, or not a video")] {
        let found = if name == DAMAGED {
            p.file("damaged.mp4", &Reel::default())
        } else {
            Found { path: Some(p.folder.join(name).to_string_lossy().into_owned()), artifact_id: None }
        };
        let e = p.lab.desk.add_to_film(&film.id, &found, "you").await.unwrap_err();
        assert!(e.message.contains(why), "{name}: {e:?}");
    }
    p.ready(&film.id).await;
    let chat = p.lab.chats.create(&Default::default()).unwrap().id;
    p.lab.films.set_chat(&film.id, &chat).unwrap();
    assert!(p.lab.films.begin("Another", Some(&chat)).unwrap_err().message.contains("has a video already"));
    p.lab.db.write(|tx| Ok(tx.execute("DELETE FROM conversations", [])?)).unwrap();
    assert_eq!(p.lab.films.get(&film.id).unwrap().conversation_id, None, "it stays when its chat goes");
}

#[tokio::test(flavor = "multi_thread")]
async fn words_are_written_down_and_translated() {
    let mut p = Place::new(&["whisper-turbo"]).await;
    let film = p.film().await;
    let e = p.done(&film, Task::Translate { language: "ms".into() }).await.unwrap_err();
    assert!(e.message.contains("Write down the words first"), "{e:?}");
    assert!(p.done(&film, words("xx")).await.unwrap_err().message.contains("does not know the language"));
    assert_eq!(p.view(&film)["problems"].as_array().unwrap().len(), 2, "{}", p.view(&film)["problems"]);
    p.done(&film, words("en")).await.unwrap();
    let view = p.view(&film);
    assert_eq!((&view["files"][0]["spoken"]["language"], &view["languages"]), (&json!("en"), &json!(["en"])));
    let lines: Vec<&str> = view["lines"].as_array().unwrap().iter().map(|l| l["says"][0].as_str().unwrap()).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("en1 en2") && !lines.concat().contains("Um"), "{lines:?}");
    let said = p.change(&film, json!([{ "do": "tighten" }])).unwrap();
    assert_eq!(said, ["Cut 2 pauses and 1 um, 5.1 s in all"], "now the um is known as well");

    // A model leaves one out. It is asked for that one again.
    p.lab.settings.change(|s| s.routing.max_wait_seconds = 0).unwrap();
    p.lab.add("trans", DAILY, "", vec![listed("m", 64_000, "")]).await;
    p.lab.mock("trans").will("m", [Reply::Text("1: satu dua\n".into()), Reply::Text("Sure!\n1: tiga empat".into())]);
    p.done(&film, Task::Translate { language: "ms".into() }).await.unwrap();
    let asked: Vec<String> = p.lab.mock("trans").seen().iter().map(|s| s.body.to_string()).collect();
    assert!(asked[0].contains("1: en1 en2") && asked[1].contains("1: en6"), "{asked:?}");
    let o = p.lab.films.open(&film).unwrap();
    assert_eq!(o.cut.subtitles.show, ["ms"], "it is shown as soon as it is there");
    assert_eq!((o.cut.says["ms"]["a1"].as_str(), o.cut.says["ms"]["a3"].as_str()), ("satu dua", "tiga empat"));
    p.change(&film, json!([{ "do": "line", "line": "a1", "language": "ms", "text": "Satu, dua" }])).unwrap();
    p.done(&film, Task::Translate { language: "ms".into() }).await.unwrap();
    let cut = p.lab.films.open(&film).unwrap().cut;
    assert_eq!(
        cut.says["ms"]["a1"], "Satu, dua",
        "what somebody has corrected stays, and nobody is asked for it again"
    );
    p.done(&film, words("de")).await.unwrap();
    assert!(p.lab.films.open(&film).unwrap().cut.says.is_empty(), "other lines have other numbers");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_sees_looks_at_the_scenes() {
    let mut p = Place::new(&[]).await;
    let film = p.film().await;
    p.lab.settings.change(|s| s.routing.max_wait_seconds = 0).unwrap();
    let look = || Task::Look { file: "a".into() };
    p.lab.add("blind", DAILY, "", vec![listed("m", 64_000, "")]).await;
    assert!(p.done(&film, look()).await.is_err(), "a model that cannot see is not asked");
    let mut sees = listed("m", 64_000, "");
    sees["architecture"]["input_modalities"] = json!(["text", "image"]);
    p.lab.add("eyes", DAILY, "", vec![sees]).await;
    p.lab.mock("eyes").will("m", [Reply::Text("1: A dog on a beach | 70\n2: The sea".into())]);
    p.done(&film, look()).await.unwrap();
    let scenes = p.lab.films.open(&film).unwrap().sources[0].facts.scenes.clone();
    assert_eq!((scenes[0].seen.as_str(), scenes[0].focus), ("A dog on a beach", Some(70)));
    assert_eq!((scenes[1].seen.as_str(), scenes[1].focus), ("The sea", None));
    p.done(&film, look()).await.unwrap();
    assert_eq!(p.lab.mock("eyes").seen().len(), 1, "what was seen is not looked at again");
    // The copy is gone, for example after a backup was brought back. What was seen is not.
    std::fs::remove_dir_all(p.lab.films.folder(&film, "a")).unwrap();
    assert_eq!(p.view(&film)["files"][0]["ready"], false);
    p.done(&film, Task::Prepare { file: "a".into() }).await.unwrap();
    assert_eq!(p.lab.films.open(&film).unwrap().sources[0].facts.scenes, scenes);
    // Another recording under the same name is another file.
    let other = Reel { seconds: 6.0, cuts: vec![], ..Default::default() };
    p.file("beach.mp4", &other);
    p.done(&film, Task::Prepare { file: "a".into() }).await.unwrap();
    let facts = p.lab.films.open(&film).unwrap().sources[0].facts.clone();
    assert_eq!((facts.long, facts.scenes.len(), facts.scenes[0].seen.as_str()), (6_000, 1, ""));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_finished_video_goes_where_the_user_wants_it() {
    let p = Place::new(&[]).await;
    let film = p.film().await;
    let folder = p.folder.join("out");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("My film.mp4"), "of the user").unwrap();
    let export = |folder: &Path, lines: u32| {
        let quality = film::ffmpeg::Quality { lines, ..Default::default() };
        Task::Export(Export { folder: folder.to_string_lossy().into_owned(), name: "My: film".into(), quality })
    };
    assert!(p.lab.desk.film_work(&film, export(&folder, 333)).is_err());
    assert!(p.done(&film, export(Path::new("nowhere"), 1_080)).await.unwrap_err().message.contains("no folder"));
    p.change(&film, json!([{ "do": "keep", "parts": [{ "from": 1, "to": 2 }, { "from": 5, "to": 6 }] }])).unwrap();
    p.done(&film, export(&folder, 1_080)).await.unwrap();
    let made = p.lab.films.get(&film).unwrap().made.unwrap();
    assert_eq!(Path::new(&made), folder.join("My film 2.mp4"));
    let told = std::fs::read_to_string(&made).unwrap();
    assert!(told.contains("-f concat") && told.contains("title=Holiday"), "{told}");
    assert_eq!(std::fs::read_to_string(folder.join("My film.mp4")).unwrap(), "of the user");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2, "nothing else is left there");
    assert_eq!(std::fs::read_dir(p.lab.media.at_work_in()).map_or(0, Iterator::count), 0);
    // What only lies in the list is not needed for it. What is seen is.
    p.lab.desk.add_to_film(&film, &p.file("other.mp4", &Reel::default()), "you").await.unwrap();
    p.ready(&film).await;
    std::fs::remove_file(p.folder.join("other.mp4")).unwrap();
    let e = p.done(&film, export(&folder, 720)).await.unwrap_err();
    assert!(e.message.starts_with("other.mp4 is no longer there. Put it back"), "{e:?}");
    assert_eq!(p.view(&film)["files"][1]["missing"], true);
    p.change(&film, json!([{ "do": "keep", "from": 0, "to": 2 }])).unwrap();
    p.done(&film, export(&folder, 720)).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn another_file_under_the_same_name_is_looked_at_first() {
    let p = Place::new(&[]).await;
    let film = p.film().await;
    let wish = || {
        let (folder, name) = (p.folder.to_string_lossy().into_owned(), "Made".into());
        Task::Export(Export { folder, name, quality: Default::default() })
    };
    p.file("beach.mp4", &Reel { seconds: 8.0, cuts: vec![], ..Default::default() });
    assert_eq!(p.view(&film)["files"][0]["ready"], false, "what could be played is the old one");
    let e = p.done(&film, wish()).await.unwrap_err();
    assert!(e.message.contains("in the place of beach.mp4") && e.message.contains("Look at the video"), "{e:?}");
    assert!(p.lab.films.get(&film).unwrap().made.is_none() && !p.folder.join("Made.mp4").exists());
    let file = &p.view(&film)["files"][0];
    assert_eq!((&file["ready"], &file["long"]), (&json!(true), &json!(8_000)));
    assert_eq!(file["scenes"].as_array().unwrap().len(), 1, "{file}");
    p.done(&film, wish()).await.unwrap();
    assert!(p.folder.join("Made.mp4").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_is_stopped_leaves_nothing_behind() {
    let p = Place::new(&[]).await;
    let film = p.lab.films.begin("Slow", None).unwrap().id;
    let slow = Reel { note: SLOWLY.into(), ..Default::default() };
    p.lab.desk.add_to_film(&film, &p.file("slow.mp4", &slow), "you").await.unwrap();
    until("it is at work", || p.view(&film)["work"][0]["share"].as_f64().is_some_and(|s| s > 0.0)).await;
    assert!(p.lab.films.is_at_work());
    let work = p.view(&film)["work"][0]["id"].as_u64().unwrap();
    // Somebody else waits for the same. They hear that it was stopped.
    let other = p.lab.desk.film_work(&film, Task::Prepare { file: "a".into() }).unwrap();
    p.lab.films.stop(&film, work);
    assert_eq!(other.end(&CancellationToken::new()).await.unwrap_err().kind, FailureKind::Cancelled);
    p.ready(&film).await;
    let view = p.view(&film);
    assert_eq!((&view["files"][0]["ready"], &view["files"][0]["problem"]), (&json!(false), &Value::Null));
    assert!(view["problems"].as_array().unwrap().is_empty() && !p.lab.films.is_at_work());
    let left = CancellationToken::new();
    let waits = p.lab.desk.film_work(&film, Task::Prepare { file: "a".into() }).unwrap();
    left.cancel();
    assert_eq!(waits.end(&left).await.unwrap_err().kind, FailureKind::Cancelled);
    until("whoever began it and leaves stops it", || !p.lab.films.is_at_work()).await;
    assert!(p.lab.media.uninstall(Side::Films).await.is_ok());
    let e = p.done(&film, Task::Prepare { file: "a".into() }).await.unwrap_err();
    assert!(e.message.contains("One click on the page Video editor brings it"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_opens_reads_and_changes_a_video() {
    let mut p = Place::new(&["whisper-turbo"]).await;
    p.lab.add("p", DAILY, "", vec![listed("m", 64_000, "tools")]).await;
    let place = p.lab.project(&[], "READ_ONLY");
    let chat = place.conversation_id.clone().unwrap();
    Reel::default().put(&place.workspace.as_ref().unwrap().root().join("talk.mp4"));
    let runs = p.lab.runs();
    p.lab.mock("p").will(
        "m",
        [
            use_tool("read_video", json!({ "what": "timeline" })),
            use_tool("open_video", json!({ "path": "talk.mp4" })),
            use_tool("edit_video", json!({ "changes": [{ "do": "tighten" }] })),
            use_tool("read_video", json!({ "what": "words" })),
            use_tool("read_video", json!({ "what": "words", "language": "en" })),
            use_tool(
                "edit_video",
                json!({ "changes": [{ "do": "tighten" }, { "do": "title", "text": "Hi", "from": 0, "to": 1 }] }),
            ),
            Reply::Text("Done.".into()),
        ],
    );
    let ask = |text: &str| Ask {
        conversation_id: Some(chat.clone()),
        project_id: place.project.as_ref().map(|p| p.id.clone()),
        text: text.into(),
        ..Default::default()
    };
    let run = runs.ask(&ask("Cut the pauses and the ums out of talk.mp4 in the video editor")).unwrap();
    assert_eq!(ended(&runs, &run.id).await.status, RunStatus::Completed);
    let steps = p.lab.toolbox.steps(&chat).unwrap();
    let film = p.lab.films.of_conversation(&chat).unwrap().unwrap_or_else(|| panic!("{steps:?}"));
    assert_eq!(film.title, "talk");
    let o = p.lab.films.open(&film.id).unwrap();
    assert_eq!((o.cut.long(), o.cut.titles.len(), film.step), (4_875, 1, 2), "{}", steps.last().unwrap());
    let last = p.lab.mock("p").seen().last().unwrap().body.to_string();
    for part in [
        "no video beside this chat yet",
        "Nothing was changed: ums can only be found when the words are written down",
        "Do this again with language: the code of the language that is spoken",
        "en1 en2",
        "Cut 2 pauses and 1 um",
        "| c1 | a 0.00",
    ] {
        assert!(last.contains(part), "{part} is missing in {last}");
    }

    // In the next chat the language is the one that the user has chosen in the editor. The model is told so.
    p.lab.settings.change(|s| s.films.language = "en".into()).unwrap();
    Reel::default().put(&place.workspace.as_ref().unwrap().root().join("walk.mp4"));
    let (open, read) = (json!({ "path": "walk.mp4" }), json!({ "what": "words" }));
    p.lab
        .mock("p")
        .will("m", [use_tool("open_video", open), use_tool("read_video", read), Reply::Text("Well.".into())]);
    let run = runs
        .ask(&Ask {
            project_id: place.project.as_ref().map(|p| p.id.clone()),
            text: "What is said in the video walk.mp4?".into(),
            ..Default::default()
        })
        .unwrap();
    ended(&runs, &run.id).await;
    let read = p.lab.mock("p").seen().last().unwrap().body.to_string();
    assert!(read.contains("en1 en2") && read.contains("\\\"en\\\" was taken like the last time"), "{read}");

    // The next question speaks about the video without saying so.
    p.lab.mock("p").will("m", [Reply::Text("It is 4 seconds long.".into())]);
    let run = runs.ask(&ask("Make it a little shorter")).unwrap();
    ended(&runs, &run.id).await;
    let asked = p.lab.mock("p").seen().last().unwrap().body.to_string();
    assert!(asked.contains("The video there is \\\"talk\\\", 4.88 seconds long, made of: talk.mp4"), "{asked}");
    assert!(asked.contains("edit_video"), "its tools are there at once");
}
