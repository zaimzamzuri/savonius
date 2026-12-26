//! Cutting videos over the local interface. This test program plays FFmpeg, and a video is a small file that says what is in it.

use super::*;
use local::machine::{GIB, Machine, Memory};
use local::pretend::cutter::Reel;
use local::pretend::{program, studio};
use reqwest::header::RANGE;

/// FFmpeg lies there as if it had just been unpacked.
pub(crate) fn with_ffmpeg(folder: &std::path::Path) -> StandIn {
    let shop = studio::workshop("windows-x64");
    studio::put_program(&shop.films, &folder.join(&shop.films.title));
    let memory = Memory { total: 32 * GIB, free: 20 * GIB };
    let machine = move |_: usize| Machine { system: "windows-x64".into(), memory, ..Default::default() };
    let workshop = Some((shop, program("play", studio::STUDIO)));
    StandIn { workshop, machine: Some(Arc::new(machine)), ..Default::default() }
}

impl House {
    /// FFmpeg is here, and a video of ten seconds lies in a folder of the user.
    pub(crate) async fn that_cuts(&self) -> PathBuf {
        assert_eq!(self.call(Method::POST, "/media/engines/films", Some(json!({}))).await.0, 204);
        for _ in 0..1_000 {
            if self.get("/media").await["engines"]["films"]["state"] == "ready" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let folder = local::sample::folder();
        Reel::default().put(&folder.join("beach.mp4"));
        std::fs::write(folder.join("notes.txt"), "x").unwrap();
        folder
    }
    pub(crate) async fn film_when(&self, id: &str, what: &str, fits: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..1_000 {
            let view = self.get(&format!("/films/{id}")).await;
            if fits(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it never came to this: {what}");
    }
}

pub(crate) fn begin(folder: &std::path::Path) -> Value {
    json!({ "files": [{ "path": folder.join("beach.mp4") }] })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_is_opened_played_cut_and_finished() {
    let folder = folder();
    let stand_in = with_ffmpeg(&folder);
    let h = House::on(folder, stand_in).await;
    assert!(h.refused(Method::POST, "/films", json!({ "title": "Holiday" })).await.contains("not here yet"));
    let videos = h.that_cuts().await;

    // Somebody whose window is a page in a browser finds the file here.
    let list = h.get(&format!("/system/folders?media=true&path={}", videos.display())).await;
    assert_eq!((&list["files"], &list["folders"]), (&json!(["beach.mp4"]), &json!([])));
    assert_eq!(h.get(&format!("/system/folders?path={}", videos.display())).await["files"], json!([]));
    assert_eq!(h.call(Method::POST, "/system/files", Some(json!({}))).await.0, 501, "there is no window to open one");

    // A file that is not there leaves no empty film behind.
    let nothing = json!({ "files": [{ "path": videos.join("nothing.mp4") }] });
    assert!(!h.refused(Method::POST, "/films", nothing).await.is_empty());
    assert_eq!(h.get("/films").await, json!([]));

    let made = h.post("/films", begin(&videos)).await;
    let id = made["film"]["id"].as_str().unwrap().to_string();
    assert_eq!(made["film"]["title"], "beach");
    let chat = made["film"]["conversation_id"].as_str().expect("a film has a chat beside it").to_string();
    let open = h.get(&format!("/conversations/{chat}")).await;
    assert_eq!((&open["film"], &open["conversation"]["title"]), (&json!(id), &json!("beach")));
    let view = h.film_when(&id, "it can be cut", |v| v["files"][0]["ready"] == true && v["work"] == json!([])).await;
    assert_eq!((&view["long"], h.get("/films").await[0]["play"].as_str()), (&json!(10_000), view["play"].as_str()));

    // The player has no token, only the address, and may ask for any part.
    let to = format!("{}/play/{}/a/preview.mp4", h.address, view["play"].as_str().unwrap());
    let all = h.client.get(&to).send().await.unwrap();
    assert_eq!((all.status().as_u16(), all.headers()["content-type"].to_str().unwrap()), (200, "video/mp4"));
    assert_eq!(all.headers()["cross-origin-resource-policy"], "same-origin");
    let all = all.bytes().await.unwrap();
    let part = h.client.get(&to).header(RANGE, "bytes=2-5").send().await.unwrap();
    assert_eq!(part.status(), 206);
    assert_eq!(part.headers()["content-range"], format!("bytes 2-5/{}", all.len()).as_str());
    assert_eq!(part.bytes().await.unwrap(), all.slice(2..6));
    for wrong in ["play_x/a/preview.mp4", "sound.pcm", "../../../app.db"] {
        let to = if wrong.starts_with("play") {
            wrong.into()
        } else {
            format!("{}/a/{wrong}", view["play"].as_str().unwrap())
        };
        let answer = h.client.get(format!("{}/play/{to}", h.address)).send().await.unwrap();
        assert!(
            answer.status() == 404 || answer.headers()["content-type"].to_str().unwrap().starts_with("text/html"),
            "{wrong}"
        );
    }

    let path = |rest: &str| format!("/films/{id}{rest}");
    let said = h.post(&path("/changes"), json!({ "changes": [{ "do": "remove", "from": 4, "to": 10 }] })).await;
    assert_eq!(said["said"][0], "Took out 0:04.00–0:10.00");
    assert!(
        h.refused(Method::POST, &path("/changes"), json!({ "changes": [{ "do": "explode" }] }))
            .await
            .contains("no change")
    );
    assert_eq!(h.get(&path("")).await["long"], 4_000);
    for step in [json!({ "by": -1 }), json!({ "by": 1 }), json!({ "n": 1 })] {
        assert_eq!(h.call(Method::POST, &path("/step"), Some(step)).await.0, 204);
    }
    assert_eq!(h.get(&path("")).await["long"], 10_000);

    // The finished video goes where the user wants it, and the next one is offered the same.
    let task = json!({ "do": "export", "folder": videos, "name": "Beach: the film", "quality": { "lines": 720, "crf": 23, "preset": "fast" } });
    assert_eq!(h.call(Method::POST, &path("/work"), Some(task)).await.0, 202);
    let done = h.film_when(&id, "it is finished", |v| v["film"]["made"].is_string()).await;
    assert_eq!(done["film"]["made"], json!(videos.join("Beach the film.mp4")));
    assert!(videos.join("Beach the film.mp4").is_file() && videos.join("beach.mp4").is_file());
    assert_eq!(done["folder"], json!(videos));
    assert_eq!(h.get("/state").await["settings"]["films"]["quality"]["lines"], 720);

    // The chat goes, the film stays and gets another one.
    assert!(h.call(Method::DELETE, &format!("/conversations/{chat}"), None).await.0.is_success());
    assert_eq!(h.get(&path("")).await["film"]["conversation_id"], Value::Null);
    let other = h.post(&path("/chat"), json!({})).await["conversation_id"].clone();
    assert!(other.is_string() && other != json!(chat));
    assert_eq!(h.post(&path("/chat"), json!({})).await["conversation_id"], other);
    assert_eq!(h.call(Method::DELETE, &path(""), None).await.0, 204);
    assert_eq!(h.call(Method::GET, &path(""), None).await.0, 404);
    assert!(videos.join("beach.mp4").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_being_done_for_a_video_holds_the_app_and_its_program() {
    let folder = folder();
    let stand_in = with_ffmpeg(&folder);
    let h = House::on(folder, stand_in).await;
    let videos = h.that_cuts().await;
    let slow = Reel { note: local::pretend::SLOWLY.into(), ..Default::default() };
    slow.put(&videos.join("beach.mp4"));
    let id = h.post("/films", begin(&videos)).await["film"]["id"].as_str().unwrap().to_string();
    let view = h.film_when(&id, "it is at work", |v| v["work"][0]["share"].as_f64() > Some(0.0)).await;
    assert_eq!(h.get("/state").await["unfinished"], 1, "closing the app would end it");
    let refused = h.refused(Method::DELETE, "/media/engines/films", json!({})).await;
    assert!(refused.contains("Stop that first"), "{refused}");
    let stop = format!("/films/{id}/work/{}", view["work"][0]["id"]);
    assert_eq!(h.call(Method::DELETE, &stop, None).await.0, 204);
    let view = h.film_when(&id, "it has stopped", |v| v["work"] == json!([])).await;
    assert_eq!((&view["files"][0]["ready"], &view["problems"]), (&json!(false), &json!([])), "stopping is no fault");
    assert_eq!(h.call(Method::DELETE, "/media/engines/films", None).await.0, 204);
}
