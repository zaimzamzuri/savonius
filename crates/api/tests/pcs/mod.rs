//! Several computers of one user. Each is an app of its own here, with its own folder and its own keys, and they find and
//! call each other as they would in a network.

use super::*;
use engine::pcs::Nearby;
use link::{Identity, Trouble};
use local::machine::{Card, GIB, Machine, Memory};
use local::pretend::{self, BY_NAME, SLOWLY, spoken};
use local::sample::Sample;
use std::net::SocketAddr;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Where those are that can be found.
type Net = Arc<Mutex<Vec<SocketAddr>>>;

fn computer(net: &Net, name: &str) -> StandIn {
    let machine = |_: usize| Machine {
        cards: vec![Card { name: "Pretend RTX".into(), memory: 12 * GIB, free: Some(11 * GIB), ..Default::default() }],
        memory: Memory { total: 32 * GIB, free: 20 * GIB },
        ..Default::default()
    };
    StandIn {
        program: Some(pretend::program("play", BY_NAME)),
        machine: Some(Arc::new(machine)),
        pcs: Some(Nearby { name: name.into(), places: net.clone() }),
        ..Default::default()
    }
}

fn put(folder: &Path, model: &str) {
    let place = folder.join("models/maker").join(format!("{model}-GGUF")).join(format!("{model}-Q4_K_M.gguf"));
    let sample = Sample::model(model).number("llama.context_length", 65_536);
    sample.text("tokenizer.chat_template", "{% if tools %}…{% endif %}").write(&place);
}

/// A computer with this name and these models.
async fn pc(net: &Net, name: &str, models: &[&str]) -> House {
    let folder = folder();
    models.iter().for_each(|m| put(&folder, m));
    let h = House::on(folder, computer(net, name)).await;
    h.until("its models are found", async || h.get("/local").await["models"].as_array().unwrap().len() == models.len())
        .await;
    h
}

impl House {
    async fn until(&self, what: &str, is_so: impl AsyncFn() -> bool) {
        for _ in 0..750 {
            if is_so().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never: {what}. {}", self.get("/pcs").await);
    }
    /// One that helps this computer, as the page shows it.
    async fn helper(&self, id: &str) -> Value {
        let all = self.get("/pcs").await["helpers"].clone();
        all.as_array().unwrap().iter().find(|h| h["id"] == id).cloned().unwrap_or_default()
    }
    /// Waits until it cannot be asked for this reason.
    async fn is_off(&self, id: &str, why: &str) {
        let says = async || self.helper(id).await["why"].as_str().is_some_and(|w| w.contains(why));
        self.until(&format!("{id}: {why}"), says).await;
    }
    async fn is(&self, id: &str, state: &str) -> Value {
        self.until(&format!("{id} is {state}"), async || self.helper(id).await["state"] == state).await;
        self.helper(id).await
    }
    /// From now on this computer helps. Returns where it is called.
    async fn helps(&self, net: &Net) -> String {
        self.set(json!({ "pcs": { "help": true } })).await;
        let helping = self.get("/pcs").await["helping"].clone();
        let port = helping["port"].as_u64().unwrap_or_else(|| panic!("{helping}")) as u16;
        let at = SocketAddr::from(([127, 0, 0, 1], port));
        net.lock().unwrap().push(at);
        at.to_string()
    }
    async fn shows_code(&self) -> String {
        self.post("/pcs/code", json!({})).await;
        self.get("/pcs").await["helping"]["code"]["text"].as_str().unwrap().to_string()
    }
    /// Lets `helper` help this one, and waits until it does.
    async fn takes(&self, helper: &House, at: &str) -> String {
        let new = json!({ "address": at, "code": helper.shows_code().await });
        let id = self.post("/pcs", new).await["id"].as_str().unwrap().to_string();
        self.is(&id, "on").await;
        id
    }
    /// Asks something, and returns the run and the words of the answer.
    async fn hears(&self, run: Value) -> (Value, String) {
        let run = self.ended(&run).await;
        let open = self.get(&format!("/conversations/{}", run["conversation_id"].as_str().unwrap())).await;
        let last = open["messages"].as_array().unwrap().last().unwrap().clone();
        (run, last["parts"].to_string())
    }
    async fn begin(&self, text: &str) -> Value {
        self.post("/ask", json!({ "text": text, "mode": "instant" })).await
    }
    async fn asks(&self, text: &str) -> String {
        let (run, words) = self.hears(self.begin(text).await).await;
        assert_eq!(run["status"], "COMPLETED", "{run}");
        words
    }
}

/// Whether these words are in any file of an app, and that includes its database and what belongs to that.
fn is_in_a_file(folder: &Path, words: &str) -> bool {
    std::fs::read_dir(folder).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            return is_in_a_file(&path, words);
        }
        // A file that is gone by now has nothing in it.
        std::fs::read(&path).unwrap_or_default().windows(words.len()).any(|part| part == words.as_bytes())
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_that_helps_is_found_paired_and_asked() {
    let net = Net::default();
    let (main, helper) = (pc(&net, "DESK", &[]).await, pc(&net, "BEDROOM", &["Bedroom"]).await);
    assert_eq!(main.get("/state").await["practice"], true);
    assert!(helper.refused(Method::POST, "/pcs/code", json!({})).await.contains("Switch that on first"));
    let at = helper.helps(&net).await;
    assert!(!helper.app.is_reached(), "nobody is paired with it yet");

    let found = main.post("/pcs/look", json!({})).await;
    assert_eq!(found, json!([{ "name": "BEDROOM", "address": at, "open": false, "ours": false }]));
    let add = |code: &str| json!({ "address": at, "code": code });
    assert!(main.refused(Method::POST, "/pcs", add("abcd-efgh-jkmn")).await.contains("shows no code"));
    let code = helper.shows_code().await;
    assert!(code.len() == 14 && main.post("/pcs/look", json!({})).await[0]["open"] == true, "{code}");
    assert!(main.refused(Method::POST, "/pcs", add("abcd-efgh-jkmn")).await.contains("not the code"));
    assert!(main.refused(Method::POST, "/pcs", json!({ "address": " ", "code": code })).await.contains("Two things"));
    let made = main.post("/pcs", add(&code)).await;
    let id = made["id"].as_str().unwrap().to_string();
    assert_eq!((made["name"].as_str(), made.get("key")), (Some("BEDROOM"), None), "{made}");

    let there = main.is(&id, "on").await;
    let model = &there["about"]["models"][0];
    assert!(model["name"].as_str().unwrap().contains("Bedroom") && model["skip"].is_null(), "{there}");
    assert_eq!(there["about"]["machine"]["cards"][0]["name"], "Pretend RTX");
    assert_eq!(main.post("/pcs/look", json!({})).await[0]["ours"], true);
    let seen = helper.get("/pcs").await["helping"].clone();
    assert_eq!((&seen["main"]["name"], &seen["main"]["there"]), (&json!("DESK"), &json!(true)), "{seen}");
    assert!(seen["code"].is_null() && helper.app.is_reached(), "the code is used up, and closing it would end this");
    main.until("practice is over", async || main.get("/state").await["practice"] == false).await;
    assert_eq!(main.get("/state").await["ready"], 1);

    // The question and the answer are only written down where they were asked.
    let question = "How many rotors does a barn need?";
    assert!(main.asks(question).await.contains("This is bedroom"));
    let request = main.get("/requests").await[0].clone();
    assert_eq!((&request["provider_id"], &request["status"]), (&json!(id), &json!("succeeded")), "{request}");
    for path in ["/conversations", "/runs", "/requests"] {
        assert_eq!(helper.get(path).await, json!([]), "{path}");
    }
    main.until("the model is awake", async || main.helper(&id).await["about"]["awake"] != json!([])).await;
    assert_eq!(helper.get("/local").await["models"][0]["state"], "ready");
    assert!(helper.app.at_work().is_empty(), "the turn is over");
    for words in [question, "This is bedroom"] {
        main.until("it is written down here", async || is_in_a_file(&main.folder, words)).await;
        assert!(!is_in_a_file(&helper.folder, words), "{words}");
    }

    // The app that is started again finds it by itself.
    let mut main = main;
    main.again_with(computer(&net, "DESK"), |_| {}).await;
    main.is(&id, "on").await;
    assert!(main.asks("Hello again").await.contains("This is bedroom"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_no_to_windows_leaves_the_firewall_as_it_is() {
    let no = || Box::pin(async { Err(tools::Failure::refused("Windows got no yes.")) }) as engine::admin::Starting;
    let h = House::on(folder(), StandIn { admin: Some(Arc::new(no)), ..Default::default() }).await;
    assert_eq!(h.refused(Method::POST, "/pcs/firewall", json!({})).await, "Windows got no yes.");
}

#[tokio::test(flavor = "multi_thread")]
async fn others_take_over_when_a_pc_goes_away() {
    let net = Net::default();
    let (main, helper) = (pc(&net, "DESK", &["Desk"]).await, pc(&net, "BEDROOM", &["Bedroom"]).await);
    let id = main.takes(&helper, &helper.helps(&net).await).await;
    main.set(json!({ "pcs": { "work": { "chat": id } } })).await;
    assert!(main.asks("Hello").await.contains("This is bedroom"));

    // In the middle of an answer.
    let run = main.begin(SLOWLY).await;
    main.until("it is asked", async || helper.app.at_work().contains(&"helping")).await;
    drop(helper);
    let (run, words) = main.hears(run).await;
    assert!(run["status"] == "COMPLETED" && words.contains("This is desk"), "{run} {words}");
    let requests = main.get("/requests").await;
    let failed = requests.as_array().unwrap().iter().find(|r| r["status"] == "failed").unwrap();
    assert_eq!((&failed["provider_id"], &failed["error_kind"]), (&json!(id), &json!("local_model_failed")), "{failed}");

    main.is_off(&id, "BEDROOM does not answer.").await;
    assert!(main.asks("Hello").await.contains("This is desk"));
    assert!(main.refused(Method::GET, &format!("/pcs/{id}/local"), json!({})).await.starts_with("BEDROOM does not"));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_stopped_here_is_stopped_there() {
    let net = Net::default();
    let (main, helper) = (pc(&net, "DESK", &[]).await, pc(&net, "BEDROOM", &["Bedroom"]).await);
    main.takes(&helper, &helper.helps(&net).await).await;
    let run = main.begin(SLOWLY).await;
    main.until("it is asked", async || helper.get("/local").await["models"][0]["state"] == "busy").await;
    assert_eq!((helper.app.at_work(), helper.app.unfinished()), (vec!["helping"], 1), "an update has to wait");
    main.post(&format!("/runs/{}/cancel", run["id"].as_str().unwrap()), json!({})).await;
    main.until("it is free", async || helper.get("/local").await["models"][0]["state"] == "ready").await;
    assert!(helper.app.at_work().is_empty());
    assert_eq!(main.ended(&run).await["status"], "CANCELLED");
}

/// Windows only counts the keyboard and the mouse, and would put a computer to sleep in the middle of all this.
#[tokio::test(flavor = "multi_thread")]
async fn a_pc_at_work_does_not_fall_asleep() {
    let net = Net::default();
    let (main, helper) = (pc(&net, "DESK", &[]).await, pc(&net, "BEDROOM", &["Bedroom"]).await);
    let at = helper.helps(&net).await;
    let awake = || (main.app.has_to_stay_awake(), helper.app.has_to_stay_awake());
    assert_eq!(awake(), (false, false), "nobody needs it yet");
    main.takes(&helper, &at).await;
    assert_eq!(awake(), (false, true), "a question may come at any time");
    helper.set(json!({ "pcs": { "awake": false } })).await;
    assert_eq!(awake(), (false, false));

    let run = main.begin(SLOWLY).await;
    main.until("it is asked", async || helper.app.at_work().contains(&"helping")).await;
    assert_eq!(awake(), (true, true));
    for h in [&main, &helper] {
        h.set(json!({ "desktop": { "awake": false } })).await;
    }
    assert_eq!(awake(), (false, false), "the user does not want that");
    helper.set(json!({ "pcs": { "awake": true }, "desktop": { "awake": true } })).await;
    main.post(&format!("/runs/{}/cancel", run["id"].as_str().unwrap()), json!({})).await;
    main.ended(&run).await;
    drop(main);
    helper.until("the main PC is gone", async || !helper.app.has_to_stay_awake()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_models_of_another_pc_are_looked_after_from_here() {
    let net = Net::default();
    let (main, helper) = (pc(&net, "DESK", &[]).await, pc(&net, "BEDROOM", &["Bedroom", "Attic"]).await);
    let id = main.takes(&helper, &helper.helps(&net).await).await;
    let at = |rest: &str| format!("/pcs/{id}/local{rest}");
    let view = main.get(&at("")).await;
    assert_eq!((view["models"].as_array().unwrap().len(), &view["engine"]["state"]), (2, &json!("ready")), "{view}");
    let model =
        |name: &str| view["models"].as_array().unwrap().iter().find(|m| m["name"] == name).unwrap()["id"].clone();
    let (bedroom, attic) = (model("Bedroom"), model("Attic"));

    let change = json!({ "id": bedroom, "tuning": { "context": 16_384 } });
    assert_eq!(main.call(Method::PATCH, &at("/models"), Some(change)).await.0, 204);
    // Options that could name a file there are typed there. They stay when something else is changed, and can go.
    let extra = |more: &str| json!({ "id": bedroom, "tuning": { "context": 16_384, "extra": more } });
    let why = main.refused(Method::PATCH, &at("/models"), extra("--grammar-file C:\\letter.txt")).await;
    assert!(why.contains("only set on that PC itself"), "{why}");
    assert_eq!(helper.call(Method::PATCH, "/local/models", Some(extra("--top-k 20"))).await.0, 204);
    for (more, status) in [("--top-k 20", 204), ("--top-k 30", 409), ("", 204), ("--top-k 20", 409)] {
        assert_eq!(main.call(Method::PATCH, &at("/models"), Some(extra(more))).await.0, status, "{more:?}");
    }
    main.post(&at("/models/start"), json!({ "id": bedroom })).await;
    let state = async |id: &Value| {
        let all = helper.get("/local").await["models"].clone();
        all.as_array().unwrap().iter().find(|m| m["id"] == *id).unwrap().clone()
    };
    main.until("it is loaded", async || state(&bedroom).await["state"] == "ready").await;
    assert_eq!(state(&bedroom).await["context"], 16_384);
    let log = main.get(&at(&format!("/log?id={}", bedroom.as_str().unwrap()))).await;
    assert!(log["text"].as_str().unwrap().contains("offloaded"), "{log}");
    main.post(&at("/models/stop"), json!({ "id": bedroom })).await;
    main.until("it left", async || state(&bedroom).await["state"] == "off").await;
    main.post(&at("/models/delete"), json!({ "id": attic })).await;
    main.until("it is gone here too", async || {
        main.helper(&id).await["about"]["models"].as_array().unwrap().len() == 1
    })
    .await;
    assert!(main.refused(Method::POST, &at("/models/start"), json!({ "id": attic })).await.contains("no longer"));

    // Its settings about models can be changed from here, and nothing else.
    let before = helper.get("/settings").await;
    let (status, now) = main.call(Method::PATCH, &at("/settings"), Some(json!({ "idle_minutes": 3 }))).await;
    assert!(status == 200 && now["now"]["idle_minutes"] == 3 && now["usual"]["idle_minutes"] != 3, "{now}");
    let sneaky = json!({ "api": { "on": true }, "../api": { "on": true }, "local": { "idle_minutes": 4 } });
    main.call(Method::PATCH, &at("/settings"), Some(sneaky)).await;
    let mut wanted = before;
    wanted["local"]["idle_minutes"] = 3.into();
    assert_eq!(helper.get("/settings").await, wanted);
    for path in ["/../conversations", "/%2e%2e/state", "/../api/state", "/nothing"] {
        let (status, answer) = main.call(Method::GET, &at(path), None).await;
        assert!(status == 404 || answer.get("error").is_some(), "{path}: {status} {answer}");
    }
    assert!(main.refused(Method::GET, "/pcs/pc_nobody/local", json!({})).await.contains("no longer in the list"));
    // Only half of it would be gone: the two would still know each other.
    assert!(main.refused(Method::DELETE, &format!("/accounts/{id}"), json!({})).await.contains("on the page My PCs"));
    assert_eq!(main.is(&id, "on").await["about"]["models"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_app_of_the_main_pc_gets_in() {
    let net = Net::default();
    let (main, helper) = (pc(&net, "DESK", &[]).await, pc(&net, "BEDROOM", &["Bedroom"]).await);
    let at = helper.helps(&net).await;
    main.takes(&helper, &at).await;
    let key = helper.app.desk.pcs.identity().unwrap().key;
    let stranger = Identity::new().unwrap();
    assert_eq!(link::call(&at, &stranger, &key, b"word").await.err(), Some(Trouble::Stranger));

    // A program on the main computer that found the way. What was said first on the line decides.
    let me = main.app.desk.pcs.identity().unwrap();
    let ask = async |first: &str, said: &str| {
        let mut line = link::call(&at, &me, &key, first.as_bytes()).await.unwrap();
        let said = if said.is_empty() { String::new() } else { format!("authorization: Bearer {said}\r\n") };
        let head = format!("GET /local/settings HTTP/1.1\r\nhost: x\r\n{said}connection: close\r\n\r\n");
        line.write_all(head.as_bytes()).await.unwrap();
        let mut answer = String::new();
        line.read_to_string(&mut answer).await.unwrap();
        answer.split(' ').nth(1).unwrap().to_string()
    };
    assert_eq!(ask("word", "word").await, "200");
    for (first, said) in [("word", ""), ("word", "another"), ("", ""), ("", "word"), ("word", "wor")] {
        assert_eq!(ask(first, said).await, "401", "{first:?} {said:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_main_pc_takes_the_place_of_the_old_one() {
    let net = Net::default();
    let (old, new) = (pc(&net, "OLD", &[]).await, pc(&net, "NEW", &[]).await);
    let helper = pc(&net, "BEDROOM", &["Bedroom"]).await;
    let at = helper.helps(&net).await;
    let there = old.takes(&helper, &at).await;
    let run = old.begin(SLOWLY).await;
    old.until("it is asked", async || helper.app.at_work().contains(&"helping")).await;
    let here = new.takes(&helper, &at).await;
    assert_eq!(helper.get("/pcs").await["helping"]["main"]["name"], "NEW");
    assert_ne!(old.ended(&run).await["status"], "COMPLETED", "what it wrote for the old one ends");
    old.is_off(&there, "BEDROOM does not know this computer any more. Pair the two again.").await;
    assert!(new.asks("Hello").await.contains("This is bedroom"));

    // The helper is asked to forget its main one, and then the other way round.
    assert_eq!(helper.call(Method::DELETE, "/pcs/main", None).await.0, 204);
    new.is_off(&here, "Pair the two again").await;
    assert_eq!(new.takes(&helper, &at).await, here, "it is the same one as before");
    new.set(json!({ "pcs": { "work": { "chat": here, "coding": "this-pc" } } })).await;
    assert_eq!(new.call(Method::DELETE, &format!("/pcs/{here}"), None).await.0, 204);
    let left = new.get("/pcs").await;
    assert_eq!(
        (&left["helpers"], new.get("/settings").await["pcs"]["work"].clone()),
        (&json!([]), json!({ "coding": "this-pc" }))
    );
    assert!(helper.get("/pcs").await["helping"]["main"].is_null(), "it was told");
    assert_eq!(new.get("/state").await["accounts"], 0);
    assert_eq!(new.call(Method::DELETE, &format!("/pcs/{here}"), None).await.0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_with_another_address_is_found_again() {
    let net = Net::default();
    let (main, helper) = (pc(&net, "DESK", &[]).await, pc(&net, "BEDROOM", &["Bedroom"]).await);
    let before = helper.helps(&net).await;
    let id = main.takes(&helper, &before).await;
    helper.set(json!({ "pcs": { "help": false } })).await;
    main.is(&id, "off").await;
    assert!(!helper.app.is_reached() && helper.get("/pcs").await["helping"]["port"].is_null());
    let after = helper.helps(&net).await;
    assert_ne!(before, after);
    // Nobody has to look for it, although it was away for longer than the first try.
    assert_eq!(main.is(&id, "on").await["address"], after);
    helper.set(json!({ "pcs": { "name": "Upstairs" } })).await;
    main.until("its new name is known", async || main.helper(&id).await["name"] == "Upstairs").await;
    let models = main.get("/models").await.to_string();
    assert!(models.contains("Upstairs") && !models.contains("BEDROOM"), "{models}");
}

#[tokio::test(flavor = "multi_thread")]
async fn another_pc_listens_and_reads_aloud() {
    let net = Net::default();
    let folder = folder();
    let place = folder.join("models/maker/Voice-GGUF");
    std::fs::create_dir_all(&place).unwrap();
    let model = |id: &str, does: &str, speakers: Value| {
        let files = [format!("{id}.gguf"), format!("mmproj-{id}.gguf")];
        files.iter().for_each(|f| std::fs::write(place.join(f), "two").unwrap());
        let files = files.iter().take(if does == "find" { 1 } else { 2 });
        let files: Vec<Value> = files.map(|path| json!({ "path": path, "size": 3, "sha256": "" })).collect();
        let known = json!({
            "id": id, "does": does, "name": id, "about": "", "repo": "maker/Voice-GGUF", "revision": "1", "licence": "apache-2.0",
            "languages": ["en", "ms"], "files": files, "memory": 9, "speed": true, "speakers": speakers,
        });
        serde_json::from_value(known).unwrap()
    };
    let speakers = json!([{ "id": "heart", "name": "Heart" }, { "id": "sky", "name": "Sky" }]);
    let small =
        vec![model("ear", "listen", json!([])), model("mouth", "read", speakers), model("finder", "find", json!([]))];
    let small = Some(small);
    let helper = House::on(folder, StandIn { small: small.clone(), ..computer(&net, "BEDROOM") }).await;
    let main = House::on(super::folder(), StandIn { small, ..computer(&net, "DESK") }).await;
    let id = main.takes(&helper, &helper.helps(&net).await).await;
    assert_eq!(main.get("/voice").await["models"][0]["ready"], false);
    assert!(main.refused(Method::POST, "/voice/wake", json!({ "does": "listen" })).await.contains("not here yet"));

    main.set(json!({ "pcs": { "work": { "listen": id, "read": id } }, "voice": { "speaker": "sky", "speed": 1.5, "language": "ms" } })).await;
    main.until("its models are seen", async || {
        let view = main.get("/voice").await;
        view["models"].as_array().unwrap().iter().all(|m| m["ready"] == true)
    })
    .await;
    let view = main.get("/voice").await;
    assert_eq!((&view["listens"], &view["reads"]), (&json!("ear"), &json!("mouth")));
    assert_eq!(view["places"]["read"]["name"], "BEDROOM", "{view}");
    let send = async |path: &str, kind: &str, body: Vec<u8>| {
        let ask = main.client.post(format!("{}/api{path}", main.address)).bearer_auth(&main.app.token);
        ask.header("content-type", kind).body(body).send().await.unwrap()
    };
    let heard: Value = send("/voice/hear", "audio/wav", spoken("Hijau.")).await.json().await.unwrap();
    assert_eq!(heard["text"], "Hijau. (ms)", "as it is set on the main PC");
    let line = json!({ "text": "It is green." }).to_string().into_bytes();
    let read = send("/voice/say", "application/json", line).await;
    assert_eq!(read.bytes().await.unwrap(), spoken("sky 1.5: It is green."));
    assert!(!main.refused(Method::POST, "/voice/say", json!({ "text": " " })).await.is_empty());
    let asleep = |view: &Value| view["models"].as_array().unwrap().iter().all(|m| m["state"] == "off");
    assert!(asleep(&main.get("/local").await) && !asleep(&helper.get("/local").await), "nothing of it runs here");
    assert_eq!(main.call(Method::POST, "/voice/setup", Some(json!({ "models": ["ear", "mouth"] }))).await.0, 204);
    assert_eq!(main.get("/local").await["downloads"], json!([]), "everything is there already");

    // The one that finds by meaning: nothing of it here, until the user gives that work to the other PC.
    let shop = json!({ "text": "The kedai is in Ipoh." });
    main.post("/notes", shop).await;
    let view = main.get("/brain/meaning").await;
    assert_eq!(
        (&view["finds"], &view["works"], &view["models"][0]["ready"]),
        (&json!("finder"), &json!(false), &json!(false))
    );
    let work = json!({ "listen": id, "read": id, "find": id });
    main.set(json!({ "pcs": { "work": work } })).await;
    let view = main.get("/brain/meaning").await;
    assert_eq!((&view["works"], &view["places"]["find"]["name"]), (&json!(true), &json!("BEDROOM")), "{view}");
    assert_eq!(main.app.desk.understand(|| false).await.unwrap(), 1);
    assert_eq!(main.get("/brain/meaning").await["notes"], json!({ "all": 1, "ready": 1 }));
    let want = engine::brain::Want { text: "Where is our store located?", tokens: 100, ..Default::default() };
    assert_eq!(main.app.desk.notes_that_fit(&want).await.unwrap().len(), 1);
    assert!(asleep(&main.get("/local").await), "still nothing of it runs here");
    assert_eq!(main.call(Method::POST, "/brain/meaning", None).await.0, 204);

    // The files of a project as well, if the user wants that there.
    let root = main.folder.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("till.txt"), "The Laden opens at nine.").unwrap();
    let project = main.post("/projects", json!({ "root": root })).await;
    let page = format!("/projects/{}", project["id"].as_str().unwrap());
    main.until("the files are in the index", async || main.get(&page).await["pieces"] == 1).await;
    assert_eq!(main.app.desk.understand(|| false).await.unwrap(), 0);
    let find = async || main.get(&format!("{page}/find?q=kedai")).await;
    let meaning = json!({ "works": true, "ready": 0, "all": 1 });
    assert_eq!((&main.get(&page).await["meaning"], find().await), (&meaning, json!([])));
    // An older version did not write down under which heading a piece stands, so everything is read once more.
    let db = &main.app.desk.db;
    db.write(|tx| Ok(tx.execute("UPDATE documents SET indexed_at = 0", [])?)).unwrap();
    let on = json!({ "settings": { "meaning": true } });
    assert_eq!(main.call(Method::PATCH, &page, Some(on)).await.1["settings"]["meaning"], true);
    let ready = async || {
        main.app.desk.understand(|| false).await.unwrap();
        main.get(&page).await["meaning"]["ready"] == 1
    };
    main.until("the other PC has read them", ready).await;
    let old = async || {
        db.read(|c| Ok(c.query_row("SELECT min(indexed_at) = 0 FROM documents", [], |r| r.get::<_, bool>(0))?))
    };
    main.until("they are read again", async || !old().await.unwrap()).await;
    assert_eq!(find().await[0]["path"], "till.txt");
    assert!(asleep(&main.get("/local").await), "still nothing of it runs here");

    // Without that PC the words have to do.
    helper.app.close();
    let gone = async || main.get("/brain/meaning").await["works"] == false;
    main.until("the other PC is missed", gone).await;
    assert!(main.app.desk.notes_that_fit(&want).await.unwrap().is_empty());
}
