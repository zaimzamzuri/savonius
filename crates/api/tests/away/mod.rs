//! The app from elsewhere: a phone that comes in through Tailscale, and the bots.

mod tailscale;

use super::*;
use reqwest::header::{COOKIE, HOST, ORIGIN, SET_COOKIE};
use tailscale::{LINK, NAME, PLAY, Stage};

const ADDRESS: &str = "https://tea-pc.tail1a2b.ts.net:7443";

impl House {
    async fn with_tailscale() -> (Self, Stage) {
        let folder = folder();
        let stage = Stage::new(&folder);
        let stand_in = StandIn { tailscale: Some(stage.program(&PLAY)), ..Default::default() };
        (Self::on(folder, stand_in).await, stage)
    }

    /// Waits until the way for other devices stands like this.
    async fn way(&self, state: &str) -> Value {
        let mut way = Value::Null;
        for _ in 0..600 {
            way = self.get("/away").await["way"].clone();
            if way["state"] == state {
                return way;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the way is not {state}: {way}");
    }

    async fn code(&self) -> String {
        self.post("/away/devices/code", json!({})).await;
        self.get("/away").await["code"]["text"].as_str().unwrap().to_string()
    }

    /// A phone that comes the way Tailscale would lead it, and is not signed in yet.
    fn phone(&self, stage: &Stage) -> Phone {
        let client = Client::builder().no_proxy().build().unwrap();
        let host = format!("{NAME}:7443");
        Phone { client, to: stage.leads_to().unwrap(), host, origin: Some(ADDRESS.into()), pass: None, cookie: None }
    }
}

struct Phone {
    client: Client,
    to: String,
    host: String,
    origin: Option<String>,
    pass: Option<String>,
    cookie: Option<String>,
}

impl Phone {
    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> reqwest::Response {
        let mut r = self.client.request(method, format!("{}{path}", self.to)).header(HOST, &self.host);
        for (name, value) in [(ORIGIN, &self.origin), (COOKIE, &self.cookie)] {
            if let Some(value) = value {
                r = r.header(name, value);
            }
        }
        if let Some(pass) = &self.pass {
            r = r.bearer_auth(pass);
        }
        if let Some(body) = body {
            r = r.json(&body);
        }
        r.send().await.unwrap()
    }
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (u16, Value) {
        let r = self.send(method, &format!("/api{path}"), body).await;
        let status = r.status().as_u16();
        (status, serde_json::from_str(&r.text().await.unwrap()).unwrap_or(Value::Null))
    }
    async fn sign_in(&mut self, code: &str, name: &str) {
        let r = self.send(Method::POST, "/api/enter", Some(json!({ "code": code, "name": name }))).await;
        assert_eq!(r.status(), 200);
        let kept = r.headers()[SET_COOKIE].to_str().unwrap().to_string();
        for part in ["__Secure-app-device=", "; Path=/api/enter;", "; Secure;", "; HttpOnly;", "; SameSite=Strict;"] {
            assert!(kept.contains(part), "{kept}");
        }
        self.cookie = kept.split(';').next().map(str::to_string);
        self.take_pass(r).await;
    }
    async fn take_pass(&mut self, r: reqwest::Response) {
        let said: Value = r.json().await.unwrap();
        self.pass = Some(said["token"].as_str().unwrap().to_string());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_way_for_other_devices_says_what_is_missing_until_it_is_open() {
    let (h, stage) = House::with_tailscale().await;
    assert_eq!(h.get("/away").await["way"]["state"], "off");
    assert!(!h.app.is_reached() && stage.leads_to().is_none());

    stage.set("state", "NeedsLogin");
    h.set(json!({ "away": { "remote": true } })).await;
    h.way("signed_out").await;
    assert!(h.app.is_reached(), "closing the window would end it");
    for (said, way) in [("Stopped", "stopped"), ("NeedsMachineAuth", "trouble")] {
        stage.set("state", said);
        h.post("/away/look", json!({})).await;
        h.way(way).await;
    }
    stage.set("state", "Running");
    stage.set("name", "");
    h.post("/away/look", json!({})).await;
    h.way("no_names").await;

    // Its command ends well although nothing is open.
    stage.set("name", NAME);
    stage.set("https", "ask");
    h.post("/away/look", json!({})).await;
    assert_eq!(h.way("no_https").await["link"], LINK);
    assert!(h.refused(Method::POST, "/away/devices/code", json!({})).await.contains("not open yet"));
    // This time it waits, and goes on by itself.
    stage.set("https", "wait");
    h.post("/away/look", json!({})).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.way("no_https").await;
    stage.set("https", "");
    assert_eq!(h.way("open").await, json!({ "state": "open", "address": ADDRESS, "problem": null }));
    assert!(stage.leads_to().is_some());

    // Signed out in between, and in again.
    stage.set("state", "Stopped");
    h.post("/away/look", json!({})).await;
    h.way("stopped").await;
    stage.set("state", "Running");
    h.post("/away/look", json!({})).await;
    h.way("open").await;
    // Another name of this computer is another address.
    stage.set("name", "new-pc.tail1a2b.ts.net");
    h.post("/away/look", json!({})).await;
    for _ in 0..600 {
        if h.get("/away").await["way"]["address"] == "https://new-pc.tail1a2b.ts.net:7443" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(h.way("open").await["address"], "https://new-pc.tail1a2b.ts.net:7443");

    let to = stage.leads_to().unwrap();
    h.set(json!({ "away": { "remote": false } })).await;
    assert_eq!(h.get("/away").await["way"], json!({ "state": "off" }));
    for _ in 0..200 {
        if stage.leads_to().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(stage.leads_to().is_none() && !h.app.is_reached(), "nothing of it stays behind");
    assert!(Client::new().get(to).send().await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_tailscale_says_is_told_when_it_does_not_work() {
    let (h, stage) = House::with_tailscale().await;
    stage.set("broken", "failed to connect to local Tailscale service; is Tailscale running?");
    h.set(json!({ "away": { "remote": true } })).await;
    let why = h.way("trouble").await["why"].as_str().unwrap().to_string();
    assert!(why.contains("is Tailscale running?"), "{why}");
    stage.set("broken", "");
    h.post("/away/look", json!({})).await;
    h.way("open").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_signs_in_once_and_nobody_else_comes_in() {
    let (h, stage) = House::with_tailscale().await;
    h.set(json!({ "away": { "remote": true } })).await;
    h.way("open").await;
    let mut phone = h.phone(&stage);

    // The page itself says nothing but that it is there.
    let page = phone.send(Method::GET, "/chat", None).await;
    assert!(page.headers()["content-security-policy"].to_str().unwrap().contains("frame-ancestors 'none'"));
    assert!(page.text().await.unwrap().contains("<html data-door=\"away\" data-theme="));
    let here = h.client.get(&h.address).send().await.unwrap().text().await.unwrap();
    assert!(here.contains("data-theme=") && !here.contains("data-door"), "{here}");

    let (status, answer) = phone.call(Method::GET, "/state", None).await;
    assert_eq!((status, answer["error"]["kind"].as_str()), (401, Some("sign_in")));
    assert_eq!(phone.call(Method::POST, "/enter/again", None).await.0, 401);
    let code = h.code().await;
    assert_eq!(code.len(), 9, "{code}");
    let away = h.get("/away").await;
    assert_eq!(away["code"]["link"], format!("{ADDRESS}/#{}", code.replace('-', "")));
    assert!(away["code"]["picture"]["path"].as_str().unwrap().starts_with("M4 4h7v1h-7z"));
    let (status, answer) = phone.call(Method::POST, "/enter", Some(json!({ "code": "aaaa-aaaa" }))).await;
    assert!(status == 400 && answer["error"]["message"].as_str().unwrap().contains("not the code"), "{answer}");
    phone.sign_in(&code, "My phone").await;
    let (status, state) = phone.call(Method::GET, "/state", None).await;
    assert_eq!((status, &state["far"], &state["desktop"]), (200, &json!(true), &json!(false)));
    let seen = phone.call(Method::GET, "/away", None).await.1;
    assert_eq!((&seen["devices"][0]["name"], &seen["devices"][0]["this"]), (&json!("My phone"), &json!(true)));
    assert_eq!(h.get("/away").await["devices"][0]["this"], false);

    // The next page it opens gets a pass of its own.
    let first = phone.pass.take();
    assert_eq!(phone.call(Method::GET, "/state", None).await.0, 401, "the cookie alone opens nothing");
    let again = phone.send(Method::POST, "/api/enter/again", None).await;
    assert!(again.headers()[SET_COOKIE].to_str().unwrap().starts_with(phone.cookie.as_deref().unwrap()));
    phone.take_pass(again).await;
    assert!(phone.pass != first && phone.call(Method::GET, "/state", None).await.0 == 200);
    // One that somebody else has put beside it does not matter.
    let own = phone.cookie.take();
    phone.cookie = own.as_ref().map(|c| format!("__Secure-app-device=planted; other=1; {c}"));
    assert_eq!(phone.call(Method::POST, "/enter/again", None).await.0, 200);

    // The same code does not work twice, and each door has keys of its own.
    assert_eq!(phone.call(Method::POST, "/enter", Some(json!({ "code": code }))).await.0, 400);
    let key = own.as_deref().and_then(|c| c.split_once('=')).unwrap().1.to_string();
    let pass = phone.pass.clone().unwrap();
    for wrong in [key.as_str(), &h.app.token, ""] {
        phone.pass = Some(wrong.into());
        assert_eq!(phone.call(Method::GET, "/state", None).await.0, 401);
    }
    let inside = h.client.get(format!("{}/api/state", h.address)).bearer_auth(&pass).send().await.unwrap();
    assert_eq!(inside.status(), 401);
    phone.pass = Some(pass);

    // A page of another computer or another service, with everything the phone would send along.
    for origin in
        ["https://tea-pc.tail1a2b.ts.net", "https://other.tail1a2b.ts.net:7443", "https://example.com", "null"]
    {
        phone.origin = Some(origin.into());
        for path in ["/state", "/enter/again"] {
            let method = if path == "/state" { Method::GET } else { Method::POST };
            assert_eq!(phone.call(method, path, None).await.0, 403, "{origin} {path}");
        }
    }
    phone.origin = None;
    assert_eq!(phone.call(Method::GET, "/state", None).await.0, 200, "a browser does not always name the page");
    assert_eq!(phone.call(Method::POST, "/enter/again", None).await.0, 403, "but always when something is sent");
    phone.origin = Some(ADDRESS.into());
    for host in ["127.0.0.1", "example.com:7443", "tea-pc.tail1a2b.ts.net", "tea-pc.tail1a2b.ts.net:443"] {
        let right = std::mem::replace(&mut phone.host, host.into());
        assert_eq!(phone.call(Method::GET, "/state", None).await.0, 403, "{host}");
        assert_eq!(phone.send(Method::GET, "/", None).await.status(), 403, "{host}");
        phone.host = right;
    }
    // Opened to the whole internet by somebody.
    let r = phone.client.get(format!("{}/api/state", phone.to)).header(HOST, &phone.host);
    let r = r.header("Tailscale-Funnel-Request", "?1").bearer_auth(phone.pass.as_deref().unwrap()).send().await;
    assert_eq!(r.unwrap().status(), 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_can_do_what_the_window_can_but_not_lock_itself_out() {
    let (h, stage) = House::with_tailscale().await;
    h.set(json!({ "away": { "remote": true } })).await;
    h.way("open").await;
    let mut phone = h.phone(&stage);
    phone.sign_in(&h.code().await, "").await;

    let (status, settings) =
        phone.call(Method::PATCH, "/settings", Some(json!({ "away": { "mode": "coding" } }))).await;
    assert_eq!((status, &settings["away"]["mode"]), (200, &json!("coding")));
    let run = phone.call(Method::POST, "/ask", Some(json!({ "text": "Hello", "mode": "instant" }))).await;
    assert_eq!((run.0, &h.ended(&run.1).await["status"]), (200, &json!("COMPLETED")));

    h.code().await;
    assert!(phone.call(Method::GET, "/away", None).await.1["code"].is_null(), "a code is only shown on the PC");
    for (method, path, body) in [
        (Method::PATCH, "/settings", json!({ "away": { "remote": false } })),
        (Method::PATCH, "/settings", json!({ "away": { "port": 7444 } })),
        (Method::PATCH, "/settings", json!({ "pcs": { "help": true } })),
        (Method::POST, "/pcs/code", json!({})),
        (Method::POST, "/pcs/firewall", json!({})),
        (Method::POST, "/away/devices/code", json!({})),
        (Method::POST, "/system/open", json!({ "what": "data" })),
        (Method::POST, "/system/folder", json!({})),
        (Method::POST, "/system/leave", json!({ "stay": false })),
    ] {
        let (status, answer) = phone.call(method, path, Some(body)).await;
        assert_eq!((status, answer["error"]["kind"].as_str()), (409, Some("only_here")), "{path}: {answer}");
    }
    assert_eq!(h.get("/settings").await["away"]["remote"], true);
    // With the same values it is no change.
    assert_eq!(phone.call(Method::PATCH, "/settings", Some(json!({ "away": { "remote": true } }))).await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_device_is_cut_off_even_in_the_middle_of_an_answer() {
    let (h, stage) = House::with_tailscale().await;
    h.set(json!({ "away": { "remote": true } })).await;
    h.way("open").await;
    let (mut phone, mut tablet) = (h.phone(&stage), h.phone(&stage));
    phone.sign_in(&h.code().await, "Phone").await;
    tablet.sign_in(&h.code().await, "Tablet").await;
    let mut events = phone.send(Method::GET, "/api/events", None).await;
    let mut others = tablet.send(Method::GET, "/api/events", None).await;
    assert!(events.chunk().await.unwrap().is_some() && others.chunk().await.unwrap().is_some());

    let devices = h.get("/away").await["devices"].clone();
    // Whoever has lost a phone can shut it out from another device.
    let path = format!("/away/devices/{}", devices[0]["id"].as_str().unwrap());
    assert_eq!(tablet.call(Method::DELETE, &path, None).await.0, 204);
    let over = async |r: &mut reqwest::Response| while let Ok(Some(_)) = r.chunk().await {};
    tokio::time::timeout(Duration::from_secs(5), over(&mut events)).await.expect("what goes on for it has to end");
    assert_eq!(phone.call(Method::GET, "/state", None).await.0, 401);
    assert_eq!(phone.call(Method::POST, "/enter/again", None).await.0, 401);
    assert_eq!(tablet.call(Method::GET, "/state", None).await.0, 200);

    // The door is closed while a page is open.
    h.set(json!({ "away": { "remote": false } })).await;
    tokio::time::timeout(Duration::from_secs(5), over(&mut others))
        .await
        .expect("nothing goes on behind a closed door");
    h.set(json!({ "away": { "remote": true } })).await;
    h.way("open").await;
    let mut tablet = Phone { to: stage.leads_to().unwrap(), ..tablet };
    assert_eq!(tablet.call(Method::GET, "/state", None).await.0, 401);
    let again = tablet.send(Method::POST, "/api/enter/again", None).await;
    tablet.take_pass(again).await;
    assert_eq!(tablet.call(Method::GET, "/state", None).await.0, 200, "it does not have to sign in again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_is_connected_by_its_token_and_taken_away_again() {
    use bots::pretend::{TELEGRAM, Telegram};
    let far = Telegram::start().await;
    let addresses = engine::away::Addresses { telegram: far.address.clone(), ..Default::default() };
    let h = House::on(folder(), StandIn { bots: Some(addresses), ..Default::default() }).await;
    assert_eq!(h.get("/away").await["bots"], json!({ "telegram": null, "discord": null }));
    let token = |t: &str| json!({ "token": t });
    assert!(!h.refused(Method::PUT, "/away/bots/telegram", token("nonsense")).await.contains("nonsense"));
    assert!(h.refused(Method::PUT, "/away/bots/letters", token(TELEGRAM)).await.contains("no such service"));
    assert!(!h.app.is_reached());
    let (status, bots) = h.call(Method::PUT, "/away/bots/telegram", Some(token(&format!(" {TELEGRAM}\n")))).await;
    assert_eq!((status.as_u16(), bots["telegram"]["owner"].is_null()), (200, true), "{bots}");
    assert!(h.app.is_reached());
    // That could be for years, so the PC only stays awake for it when the user wants that.
    assert!(!h.app.has_to_stay_awake());
    h.set(json!({ "away": { "awake": true } })).await;
    assert!(h.app.has_to_stay_awake());
    h.post("/away/telegram/code", json!({})).await;
    let away = h.get("/away").await;
    assert!(away["bots"]["telegram"]["code"]["link"].as_str().unwrap().contains("?start="), "{away}");
    assert!(
        away["bots"]["telegram"]["code"]["picture"]["size"].as_u64().unwrap() > 20,
        "a phone reads it from the screen: {away}"
    );
    assert!(!away.to_string().contains(TELEGRAM));
    assert!(!h.refused(Method::POST, "/away/discord/hello", json!({})).await.is_empty());

    assert_eq!(h.call(Method::DELETE, "/away/bots/telegram", None).await.0, 204);
    assert!(h.get("/away").await["bots"]["telegram"].is_null() && !h.app.is_reached());
    assert!(!h.app.has_to_stay_awake());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_plays_a_video_as_long_as_it_is_let_in() {
    let folder = folder();
    let stage = Stage::new(&folder);
    let stand_in = StandIn { tailscale: Some(stage.program(&PLAY)), ..super::films::with_ffmpeg(&folder) };
    let h = House::on(folder, stand_in).await;
    let videos = h.that_cuts().await;
    let id = h.post("/films", super::films::begin(&videos)).await["film"]["id"].as_str().unwrap().to_string();
    let here = h.film_when(&id, "it can be played", |v| v["files"][0]["ready"] == true).await["play"].clone();
    h.set(json!({ "away": { "remote": true } })).await;
    h.way("open").await;
    let mut phone = h.phone(&stage);
    phone.sign_in(&h.code().await, "Phone").await;
    let (_, view) = phone.call(Method::GET, &format!("/films/{id}"), None).await;
    assert!(view["play"].is_string() && view["play"] != here, "an address of its own");
    let address = format!("/play/{}/a/preview.mp4", view["play"].as_str().unwrap());
    assert_eq!(phone.send(Method::GET, &address, None).await.status(), 200);
    let device = h.get("/away").await["devices"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(h.call(Method::DELETE, &format!("/away/devices/{device}"), None).await.0, 204);
    assert_eq!(phone.send(Method::GET, &address, None).await.status(), 404);
}
