//! Pictures and sounds over the local interface. This test program plays the program that makes them.

use super::*;
use local::machine::{Card, GIB, Machine, Memory};
use local::pretend::{SLOWLY, program, studio};

const MODELS: [&str; 2] = ["z-image-turbo", "moss-soundeffect"];

/// The models are here, and the files of both programs lie there as if they had just been unpacked.
async fn house() -> House {
    let folder = folder();
    let shop = studio::workshop("windows-x64");
    for builds in [&shop.pictures, &shop.sounds] {
        studio::put_program(builds, &folder.join(&builds.title));
    }
    studio::put_models(&shop, &folder.join("models"), &MODELS);
    let machine = |_: usize| Machine {
        system: "windows-x64".into(),
        cards: vec![Card { name: "Pretend RTX".into(), memory: 12 * GIB, free: Some(11 * GIB), ..Default::default() }],
        memory: Memory { total: 32 * GIB, free: 20 * GIB },
        ..Default::default()
    };
    let workshop = Some((shop, program("play", studio::STUDIO)));
    House::on(folder, StandIn { workshop, machine: Some(Arc::new(machine)), ..Default::default() }).await
}

impl House {
    async fn until_media(&self, what: &str, fits: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..1_000 {
            let view = self.get("/media").await;
            if fits(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it never came to this: {what}");
    }
    async fn piece(&self, id: &Value, status: &str) -> Value {
        for _ in 0..1_000 {
            let piece = self.get(&format!("/media/pieces/{}", id.as_str().unwrap())).await;
            if piece["status"] == status {
                return piece;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{id} never became {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_made_shown_and_deleted() {
    let h = house().await;
    let view = h.get("/media").await;
    let names: Vec<&str> = view["models"].as_array().unwrap().iter().filter_map(|m| m["makes"].as_str()).collect();
    assert!(["picture", "video", "music", "sound"].iter().all(|kind| names.contains(kind)), "{names:?}");
    assert_eq!(
        (view["engines"]["pictures"]["state"].as_str(), &view["ready"]["picture"]),
        (Some("missing"), &json!(false))
    );
    let fox =
        json!({ "makes": "picture", "words": "A red fox", "values": { "width": "512", "height": 512 }, "seed": 7 });
    assert!(h.refused(Method::POST, "/media/pieces", fox.clone()).await.contains("not here yet"));

    let wrong = json!({ "build": "steam" });
    assert!(h.refused(Method::POST, "/media/engines/pictures", wrong).await.contains("no such version"));
    assert!(h.call(Method::POST, "/media/engines/steam", Some(json!({}))).await.0.is_client_error());
    assert_eq!(h.call(Method::POST, "/media/engines/pictures", Some(json!({ "build": "cpu" }))).await.0, 204);
    assert_eq!(h.get("/state").await["settings"]["media"]["pictures"], "cpu");
    let view = h.until_media("pictures can be made", |v| v["ready"]["picture"] == true).await;
    assert_eq!(view["engines"]["pictures"]["there"]["build"], "cpu");
    assert_eq!(view["ready"]["sound"], false, "that is another program");

    let made = h.post("/media/pieces", fox).await;
    let done = h.piece(&made["id"], "DONE").await;
    assert_eq!((done["values"]["width"].as_i64(), done["name"].as_str()), (Some(512), Some("a-red-fox.png")), "{done}");
    let file = format!("/files/{}", done["artifact_id"].as_str().unwrap());
    let ask = h.client.get(format!("{}/api{file}", h.address)).bearer_auth(&h.app.token).send().await.unwrap();
    assert_eq!(ask.headers()["content-type"], "image/png");
    assert!(ask.text().await.unwrap().starts_with("mode img_gen\nwidth 512\nheight 512\nseed 7\n"));
    assert_eq!(h.get("/media/pieces?makes=picture").await.as_array().map(Vec::len), Some(1));
    assert_eq!(h.get("/media/pieces?makes=sound").await, json!([]));

    // Another one takes long, and the user has seen enough of it.
    let slow = h.post("/media/pieces", json!({ "makes": "picture", "words": SLOWLY })).await;
    h.until_media("it is being made", |v| v["now"]["what"] == "making" && v["waiting"][0]["id"] == slow["id"]).await;
    assert_eq!(h.get("/state").await["unfinished"], 1, "closing the app would end it");
    assert!(
        !h.refused(Method::DELETE, &format!("/media/pieces/{}", slow["id"].as_str().unwrap()), json!({}))
            .await
            .is_empty()
    );
    let stop = format!("/media/pieces/{}/stop", slow["id"].as_str().unwrap());
    assert_eq!(h.call(Method::POST, &stop, None).await.0, 204);
    h.piece(&slow["id"], "STOPPED").await;
    let gone = format!("/media/pieces/{}/preview", slow["id"].as_str().unwrap());
    assert_eq!(h.call(Method::GET, &gone, None).await.0, 404);

    let id = format!("/media/pieces/{}", made["id"].as_str().unwrap());
    assert_eq!(h.call(Method::DELETE, &id, None).await.0, 204);
    assert_eq!(h.call(Method::GET, &id, None).await.0, 404);
    assert!(h.call(Method::GET, &file, None).await.0.is_client_error(), "its file is gone too");
    assert_eq!(h.call(Method::DELETE, "/media/engines/pictures", None).await.0, 204);
    assert_eq!(h.get("/media").await["engines"]["pictures"]["state"], "missing");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_has_what_its_models_have_made() {
    let h = house().await;
    h.call(Method::POST, "/media/engines/sounds", Some(json!({}))).await;
    h.until_media("sounds can be made", |v| v["ready"]["sound"] == true).await;
    let chat = h.post("/conversations", json!({})).await;
    let open = format!("/conversations/{}", chat["id"].as_str().unwrap());
    assert_eq!(h.get(&open).await["made"], json!([]));
    let wish = json!({ "makes": "sound", "words": "Rain" });
    let mut wish: engine::media::Wish = serde_json::from_value(wish).unwrap();
    wish.conversation_id = Some(chat["id"].as_str().unwrap().into());
    let rain = h.app.desk.media.make(&wish).await.unwrap();
    h.piece(&json!(rain.id), "DONE").await;
    let made = h.get(&open).await["made"].clone();
    assert_eq!(
        (made[0]["id"].as_str(), made[0]["mime"].as_str()),
        (Some(rain.id.as_str()), Some("audio/wav")),
        "{made}"
    );
    h.call(Method::DELETE, &open, None).await;
    assert_eq!(h.get("/media/pieces?makes=sound").await.as_array().map(Vec::len), Some(1), "it stays in the gallery");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_of_comfyui_is_taken_over_changed_and_removed() {
    let (h, comfy) = (house().await, local::pretend::comfy::Comfy::start().await);
    let there = h.post("/media/comfy", json!({ "address": comfy.address })).await;
    assert_eq!((&there["here"], &there["address"]), (&json!(true), &json!(comfy.address)));
    assert_eq!(h.get("/state").await["settings"]["media"]["comfy"], comfy.address.as_str());
    let far = json!({ "address": "https://comfy.example.com" });
    assert!(h.refused(Method::POST, "/media/comfy", far).await.contains("your own network"));
    assert_eq!(h.get("/media/comfy").await["address"], comfy.address.as_str());

    let run = comfy.made("A bottle");
    assert_eq!(h.get("/media/comfy/runs").await[0]["id"], run.as_str());
    let found = h.post("/media/comfy/read", json!({ "run": run })).await;
    let reading = &found["reading"];
    let dials: Vec<&Value> = reading["values"].as_array().unwrap().iter().map(|v| &v["dial"]).collect();
    let mut wish = json!({
        "name": "Bottles", "makes": "picture", "graph": found["graph"], "words": reading["words"][0][0],
        "seeds": reading["seeds"], "first": null, "ending": reading["ending"], "dials": dials[..1],
    });
    let id = h.post("/media/flows", wish.clone()).await["id"].clone();
    let place = format!("/media/flows/{}", id.as_str().unwrap());
    (wish["id"], wish["name"]) = (id.clone(), json!("Cups"));
    assert_eq!(h.post("/media/flows", wish).await["id"], id);
    assert_eq!(h.get(&place).await["name"], "Cups");
    let made = h.post("/media/pieces", json!({ "makes": "picture", "words": "A cup", "model": id })).await;
    assert_eq!(h.piece(&made["id"], "DONE").await["model_name"], "Cups");

    assert_eq!(h.call(Method::DELETE, &place, None).await.0, 204);
    assert_eq!(h.call(Method::GET, &place, None).await.0, 404);
}
