//! The page beside the chat, with the real browser of this computer. Without one they say so and end.

use super::tests::ROOM;
use super::view::{Act, Film, Picture, Room, View, missing};
use super::*;
use crate::testkit::Folder;
use crate::{plan as plan_call, read_arguments, run as run_call};
use axum::Router;
use axum::response::Html;
use axum::routing::get;
use tokio::time::timeout;

const HOME: &str = r##"<!doctype html><meta name=viewport content="width=device-width"><title>Shop</title>
<style>body{margin:0;font:16px sans-serif}#go{position:absolute;left:100px;top:100px;width:200px;height:50px}#in{position:absolute;left:100px;top:200px;width:200px;height:30px}
#size{position:absolute;left:100px;top:300px;width:200px;height:30px}#words{position:absolute;left:100px;top:400px;margin:0}#out{position:absolute;left:400px;top:100px}#ask{position:absolute;left:400px;top:200px;width:90px;height:30px}#pw{position:absolute;left:400px;top:300px}</style>
<button id=go class="big blue" ontouchstart="window.finger=1" onclick="document.title='clicked '+(window.n=(window.n||0)+1)+(window.finger?' by a finger':'')"><b>Buy</b> now</button>
<input id=in aria-label=Name oninput="document.title=this.value"><select id=size onchange="document.title='size '+this.value"><option>Small<optgroup label=Big><option>Large<option disabled>Huge</optgroup></select>
<p id=words>Some words here</p><a id=out href="https://example.com/there">Elsewhere</a>
<button id=ask onclick="document.title=String(prompt('Your name?','Zoe'))">Ask</button><form id=pw><input type=password value=hunter2></form>"##;

/// Says where it was hit. A tap is followed by the press of a mouse that is none, and that one does not count.
const WHERE: &str = "<!doctype html><meta name=viewport content='width=device-width'><title>Where</title><script>
let n = 0, first;
const hit = (e) => {
  const at = e.touches?.[0] ?? e;
  if ((first ??= e.type) === e.type) document.title = `${n++}: ${Math.round(at.clientX)} ${Math.round(at.clientY)}`;
};
for (const kind of ['touchstart', 'mousedown']) addEventListener(kind, hit, true);
</script>";

/// A black box that goes to the right when the page is pressed. The page is longer than any place for it.
const BOX: &str = "<!doctype html><meta name=viewport content='width=device-width'><title>Box</title>
<style>body{margin:0;height:3000px}#box{position:absolute;left:100px;top:100px;width:150px;height:50px;background:#000}</style><div id=box></div>
<script>addEventListener('mousedown', () => { box.style.left = '200px'; document.title = 'Moved'; });</script>";

struct Stage {
    f: Folder,
    base: String,
    film: Arc<Film>,
    _place: tokio::sync::SemaphorePermit<'static>,
}

const ROOMY: Room = Room { width: 640.0, height: 400.0, ratio: 1.5, phone: false };

impl Stage {
    async fn new() -> Option<Self> {
        if find("").is_none() {
            eprintln!("There is no browser here, so this was not tested.");
            return None;
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route("/", get(|| async { Html(HOME) }))
            .route("/old", get(|| async { Html("<title>Old</title><button id=go onclick=\"document.title='hit'\" style='width:300px;height:90px;margin:200px'>Old</button>") }))
            .route("/second", get(|| async { Html("<title>Second</title><h1>Second</h1>") }))
            .route("/where", get(|| async { Html(WHERE) }))
            .route("/box", get(|| async { Html(BOX) }))
            .route("/long", get(|| async { Html(format!("<title>Long</title>{}", "<h2>Four gardens</h2><p>We buy from people we have met, in lots small enough to taste on one afternoon.</p><button>Order</button>".repeat(60))) }))
            .route("/other", get(|| async { Html("<title>Other</title><a href=/second target=_blank style='position:absolute;left:10px;top:10px;width:200px;height:50px'>New window</a>") }));
        tokio::spawn(async move { axum::serve(listener, app).await });
        let _place = ROOM.acquire().await.unwrap();
        Some(Self { f: Folder::new(&[]), base, film: Film::new(), _place })
    }

    async fn page(&self, path: &str, room: Room) -> View {
        let view = self.f.browsers.for_user("", &self.film).await.unwrap();
        view.fit(&room).await.unwrap();
        self.go(&view, path).await;
        view
    }
    async fn go(&self, view: &View, path: &str) {
        view.go(&Url::parse(&format!("{}{path}", self.base)).unwrap(), &[], None).await.unwrap();
        until("it is loaded", async || !view.shown().loading && view.shown().title.len() > 1).await;
    }
    async fn title(&self, view: &View, title: &str) {
        for _ in 0..200 {
            if view.shown().title == title {
                return;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        panic!("it never became {title:?}: {:?}", view.shown());
    }
    /// The newest picture, once nothing moves any more.
    async fn sharp(&self) -> Arc<Picture> {
        let mut pictures = self.film.pictures();
        let (start, mut came) = (Instant::now(), Vec::new());
        while start.elapsed() < Duration::from_secs(8) {
            let now = pictures.borrow_and_update().clone();
            came.push(now.as_ref().map(|p| (start.elapsed().as_millis(), p.mime, p.bytes.len())));
            if let Some(p) = now.filter(|p| p.mime == "image/png")
                && timeout(Duration::from_millis(400), pictures.changed()).await.is_err()
            {
                return p;
            }
            let _ = timeout(Duration::from_millis(400), pictures.changed()).await;
        }
        panic!("the page never stood still: {came:?}");
    }
    /// Where the black box begins and ends in a picture, and how large that is, as the browser itself sees it. The scroll
    /// bar at the right may be dark as well.
    async fn black(&self, p: &Picture) -> [i64; 6] {
        let data = base64::engine::general_purpose::STANDARD.encode(&p.bytes);
        let look = "const c = new OffscreenCanvas(i.width, i.height).getContext('2d'); c.drawImage(i, 0, 0);
            const d = c.getImageData(0, 0, i.width, i.height).data, all = [i.width, i.height, 0, 0, i.width, i.height];
            for (let y = 0; y < i.height; y++) for (let x = 0; x < i.width * 0.9; x++) if (d[4 * (y * i.width + x)] < 60) {
                all[0] = Math.min(all[0], x); all[1] = Math.min(all[1], y); all[2] = Math.max(all[2], x + 1); all[3] = Math.max(all[3], y + 1);
            } return all;";
        let script = format!(
            "(async () => {{ const i = new Image(); i.src = 'data:{};base64,{data}'; await i.decode(); {look} }})()",
            p.mime
        );
        let found = self.f.browsers.get("user").unwrap().script(&script).await.unwrap();
        serde_json::from_value(found).unwrap()
    }
}

async fn until(what: &str, ready: impl AsyncFn() -> bool) {
    for _ in 0..200 {
        if ready().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("this never came: {what}");
}

fn size(p: &Picture) -> (u32, u32) {
    let number = |at: usize| u32::from_be_bytes(p.bytes[at..at + 4].try_into().unwrap());
    (number(16), number(20))
}

/// In points of the page, as the window would send it.
fn click(x: f64, y: f64) -> [Act; 3] {
    [
        Act::Move { x, y, held: 0, with: 0 },
        Act::Press { x, y, button: 0, held: 1, with: 0, times: 1 },
        Act::Release { x, y, button: 0, held: 0, with: 0, times: 1 },
    ]
}

fn press(key: &str, text: &str, with: u8) -> [Act; 2] {
    let act = |down| Act::Key {
        down,
        key: key.into(),
        code: format!("Key{}", key.to_uppercase()),
        number: key.to_uppercase().bytes().next().unwrap().into(),
        text: if down { text.into() } else { String::new() },
        with,
        again: false,
    };
    [act(true), act(false)]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_sees_and_uses_a_page() {
    let Some(s) = Stage::new().await else { return };
    // On no list, and it opens all the same: the user asked for it.
    let view = s.page("/", ROOMY).await;
    let first = s.sharp().await;
    // Exactly as many points as its place has on the screen.
    assert_eq!(size(&first), (960, 600));
    let shown = view.shown();
    assert_eq!((shown.size.width, shown.size.height), (1_280.0, 800.0), "a desktop, drawn at half its size");
    assert!(shown.url == format!("{}/", s.base) && shown.title == "Shop" && !shown.back, "{shown:?}");

    let done = view.act(&click(200.0, 125.0)).await.unwrap();
    assert_eq!(done.cursor.as_deref(), Some("default"));
    s.title(&view, "clicked 1").await;
    let over = |x, y| [Act::Move { x, y, held: 0, with: 0 }];
    assert_eq!(view.act(&over(420.0, 108.0)).await.unwrap().cursor.as_deref(), Some("pointer"));
    assert_eq!(view.act(&over(130.0, 408.0)).await.unwrap().cursor.as_deref(), Some("text"));
    assert_eq!(view.act(&over(900.0, 700.0)).await.unwrap().cursor.as_deref(), Some("default"));

    view.act(&click(200.0, 215.0)).await.unwrap();
    view.act(&press("h", "h", 0)).await.unwrap();
    view.act(&[Act::Text { text: "öi 😀".into() }]).await.unwrap();
    s.title(&view, "höi 😀").await;
    // Everything is marked, copied, and then cut out.
    view.act(&press("a", "", 2)).await.unwrap();
    assert_eq!(view.marked(false).await.unwrap(), "höi 😀");
    // The window does this itself. If the browser did it, it could take what the user copied somewhere else.
    view.act(&press("v", "", 2)).await.unwrap();
    assert_eq!(view.marked(true).await.unwrap(), "höi 😀");
    s.title(&view, "").await;

    // A list opens in the window, not in the page.
    let list = view.act(&click(200.0, 315.0)).await.unwrap().list.unwrap();
    assert_eq!((list["x"].as_f64(), list["y"].as_f64()), (Some(100.0), Some(300.0)), "{list}");
    assert_eq!(list["entries"][1], json!({ "text": "Large", "off": false, "group": "Big" }));
    assert_eq!(list["entries"][2]["off"], true);
    view.pick(1).await.unwrap();
    s.title(&view, "size Large").await;
    // The keyboard is on it, so it also opens from there.
    let space = Act::Key {
        down: true,
        key: " ".into(),
        code: "Space".into(),
        number: 32,
        text: " ".into(),
        with: 0,
        again: false,
    };
    assert_eq!(view.act(&[space]).await.unwrap().list.unwrap()["chosen"], 1);

    // The page asks, the user answers.
    view.act(&click(445.0, 215.0)).await.unwrap();
    until("a question", async || view.shown().asks.is_some()).await;
    let asks = view.shown().asks.unwrap();
    assert_eq!((asks.kind.as_str(), asks.text.as_str(), asks.value.as_str()), ("prompt", "Your name?", "Zoe"));
    view.answer(true, "Ann").unwrap();
    s.title(&view, "Ann").await;
    assert_eq!(view.shown().asks, None);

    // Out to the internet only after another word of the user.
    view.act(&click(420.0, 108.0)).await.unwrap();
    until("where it leads", async || view.shown().leads.is_some()).await;
    let shown = view.shown();
    assert_eq!(shown.leads.as_deref(), Some("https://example.com/there"));
    assert!(shown.url == format!("{}/", s.base) && !shown.lost, "{shown:?}");
    view.dismiss();
    assert_eq!(view.shown().leads, None);
}

/// Edge asked Microsoft and Chrome asked Google about every form on a page.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_asks_for_nothing_that_the_page_did_not_want() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/", ROOMY).await;
    let session = s.f.browsers.get("user").unwrap();
    session.ask("Input.insertText", json!({ "text": "Ada" }), TO_ANSWER).await.unwrap();
    for _ in 0..30 {
        let asked = held(&session.rules).asked.clone();
        // A name that nobody has shows at the start that everything comes by us.
        let strange: Vec<_> = asked.iter().filter(|h| *h != "127.0.0.1" && !h.ends_with(".invalid")).collect();
        assert!(strange.is_empty() && asked.contains("127.0.0.1"), "{asked:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(view);
}

#[tokio::test(flavor = "multi_thread")]
async fn from_page_to_page_and_when_nothing_answers() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/", ROOMY).await;
    s.go(&view, "/other").await;
    until("the way back", async || view.shown().back).await;
    // What would open beside it opens in its place.
    view.act(&click(100.0, 35.0)).await.unwrap();
    s.title(&view, "Second").await;
    view.step(-1).await.unwrap();
    s.title(&view, "Other").await;
    until("the way on", async || view.shown().forward).await;
    view.step(-1).await.unwrap();
    s.title(&view, "Shop").await;
    until("no way back", async || !view.shown().back).await;

    // Nobody listens at this port, and it stays taken, so that no other test gets it in the meantime.
    let taken = tokio::net::TcpSocket::new_v4().unwrap();
    taken.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let nobody = taken.local_addr().unwrap();
    view.go(&Url::parse(&format!("http://{nobody}/x")).unwrap(), &[], None).await.unwrap();
    let shown = view.shown();
    let why = format!("Nothing answers at {nobody}. The program behind it may not be running.");
    assert_eq!((shown.trouble, shown.waits, shown.url), (Some(why.clone()), true, format!("http://{nobody}/x")));
    // Loading again tries the same address, and an address that works makes it good again.
    view.reload().await.unwrap();
    assert!(view.shown().trouble.is_some());
    s.go(&view, "/second").await;
    assert_eq!((view.shown().trouble, view.shown().waits), (None, false));
    view.reload().await.unwrap();
    s.title(&view, "Second").await;
    // A link to it says the same, and loading again tries what the link wanted.
    let link = Html(format!(
        "<title>Link</title><a href='http://{nobody}/y' style='position:absolute;left:0;top:0;width:300px;height:90px'>Go</a>"
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let there = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(
        async move { axum::serve(listener, Router::new().route("/", get(move || async move { link }))).await },
    );
    view.go(&Url::parse(&there).unwrap(), &[], None).await.unwrap();
    s.title(&view, "Link").await;
    view.act(&click(100.0, 35.0)).await.unwrap();
    until("that nobody answers", async || view.shown().trouble.is_some()).await;
    let shown = view.shown();
    assert_eq!((shown.trouble, shown.waits, shown.url), (Some(why), true, format!("http://{nobody}/y")));
    view.reload().await.unwrap();
    assert_eq!(view.shown().url, format!("http://{nobody}/y"));
}

#[test]
fn why_a_page_is_not_there_and_whether_it_may_come_by_itself() {
    let refused = |why: &str| Some(("localhost".to_string(), why.to_string()));
    let (words, waits) =
        missing("http://localhost:3000/a", "net::ERR_X", refused("localhost cannot be reached")).unwrap();
    assert!(waits && words.contains("localhost:3000"), "{words}");
    let (words, waits) =
        missing("https://example.com/", "net::ERR_X", refused("example.com cannot be reached")).unwrap();
    assert!(!waits && words.contains("online"), "{words}");
    let tries_again = |why: &str, r| missing("https://shop.test/", why, r).map(|(_, waits)| waits);
    assert_eq!(tries_again("net::ERR_CERT_AUTHORITY_INVALID", None), Some(false));
    assert_eq!(tries_again("net::ERR_X", refused("Not allowed.")), Some(false));
    assert_eq!(tries_again("", None), Some(false));
    assert_eq!(tries_again("net::ERR_ABORTED", None), None);
}

/// It takes the browser about 50 ms to make one, and it makes one whenever the page comes to rest.
#[tokio::test(flavor = "multi_thread")]
async fn a_click_lands_where_it_should_while_a_sharp_picture_is_made() {
    let Some(s) = Stage::new().await else { return };
    let phone = Room { phone: true, width: 600.0, height: 633.0, ratio: 1.0 };
    for room in [ROOMY, phone] {
        let view = s.page("/where", room).await;
        // Until its first picture is there, the user still sees the page before it, and that may be drawn in another size.
        s.sharp().await;
        let session = s.f.browsers.get("user").unwrap();
        for n in 0..16 {
            let page = session.clone();
            let order = json!({ "format": "png", "optimizeForSpeed": true });
            let picture =
                tokio::spawn(async move { page.ask("Page.captureScreenshot", order, TO_ANSWER).await.map(|_| ()) });
            tokio::time::sleep(Duration::from_millis(n * 4)).await;
            view.act(&click(200.0, 125.0)).await.unwrap();
            s.title(&view, &format!("{n}: 200 125")).await;
            picture.await.unwrap().unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quick_picture_shows_the_page_just_as_a_sharp_one_does() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/box", ROOMY).await;
    let on = |width: f64, height: f64, ratio: f64| Room { width, height, ratio, phone: false };
    let phone = Room { phone: true, width: 390.0, height: 844.0, ratio: 1.4 };
    for room in [ROOMY, on(683.0, 818.0, 1.0), on(683.0, 818.0, 2.0), phone] {
        view.fit(&room).await.unwrap();
        s.go(&view, "/box").await;
        let sharp = s.black(&*s.sharp().await).await;
        let fine = room.width * room.ratio / view.shown().size.width;
        let right = |found: [i64; 6], left: f64| {
            let want = [left, 100.0, left + 150.0, 150.0].map(|n| n * fine);
            found.iter().zip(want).all(|(f, w)| (*f as f64 - w).abs() <= 1.5) && found[4..] == sharp[4..]
        };
        assert!(right(sharp, 100.0) && (sharp[4] as f64 - room.width * room.ratio).abs() < 1.0, "{room:?} {sharp:?}");
        let mut pictures = s.film.pictures();
        pictures.borrow_and_update();
        view.act(&click(60.0, 300.0)).await.unwrap();
        // It may be on its way already when the page is pressed, so the box is where it was or where it goes to.
        let mut quick = Vec::new();
        while !quick.last().is_some_and(|q| right(*q, 200.0)) {
            let more = timeout(Duration::from_secs(3), pictures.changed()).await;
            assert!(more.is_ok(), "{room:?} {sharp:?} {quick:?}");
            let picture = pictures.borrow_and_update().clone().unwrap();
            if picture.mime == "image/jpeg" {
                quick.push(s.black(&picture).await);
            }
        }
        assert!(quick.iter().all(|q| right(*q, 100.0) || right(*q, 200.0)), "{room:?} {sharp:?} {quick:?}");
    }
}

/// The browser puts back the size from before when the picture is ready.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_size_stays_when_it_comes_while_a_sharp_picture_is_made() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/long", ROOMY).await;
    let session = s.f.browsers.get("user").unwrap();
    let narrow = Room { width: 683.0, height: 818.0, ratio: 1.0, phone: false };
    for n in 0..16 {
        let (room, want) =
            if n % 2 == 0 { (narrow, json!([1_280, 1_533, 0.53])) } else { (ROOMY, json!([1_280, 800, 0.75])) };
        let made = tokio::spawn(view::make_sharp(session.clone()));
        tokio::time::sleep(Duration::from_millis(n * 5)).await;
        view.fit(&room).await.unwrap();
        made.await.unwrap();
        let now = "[innerWidth, innerHeight, Math.floor(devicePixelRatio * 100) / 100]";
        assert_eq!(session.script(now).await.unwrap(), want, "{n}");
        until("a picture in the new size", async || {
            let now = s.film.pictures().borrow().clone();
            now.is_some_and(|p| p.mime == "image/png" && size(&p).0 == (room.width * room.ratio) as u32)
        })
        .await;
    }
}

/// A browser that is none. For every order it gets, it says what `says` returns, each with the time to wait before it.
fn pretend(mut says: impl FnMut(&str, &Value) -> Vec<(u64, Value)> + Send + 'static) -> Arc<Session> {
    use std::io::{BufRead, BufReader, Write};
    let (theirs_in, ours_out) = std::io::pipe().unwrap();
    let (ours_in, mut theirs_out) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let (mut from, mut order) = (BufReader::new(theirs_in), Vec::new());
        while from.read_until(0, &mut order).is_ok_and(|n| n > 0) {
            order.pop();
            let asked: Value = serde_json::from_slice(&order).unwrap();
            for (wait, mut message) in says(asked["method"].as_str().unwrap(), &asked["params"]) {
                std::thread::sleep(Duration::from_millis(wait));
                match message.get("method").is_some() {
                    true => message["sessionId"] = "page".into(),
                    false => message["id"] = asked["id"].clone(),
                }
                if theirs_out.write_all(format!("{message}\0").as_bytes()).is_err() {
                    return;
                }
            }
            order.clear();
        }
    });
    let (line, events) = Line::open(ours_in, ours_out);
    let line = Arc::new(line);
    let state = State { next: 1, user: true, page: "frame".into(), ..Default::default() };
    let (state, rules, screen) = (Arc::new(Mutex::new(state)), gate::Shared::default(), Screen::default());
    tokio::spawn(listen(events, line.clone(), state.clone(), rules.clone(), screen.clone()));
    Arc::new(Session {
        owner: "user".into(),
        line,
        page: "page".into(),
        state,
        rules,
        screen,
        turn: Default::default(),
        size: Default::default(),
        used: Mutex::new(Instant::now()),
        holds: Default::default(),
        end: CancellationToken::new(),
        started: Mutex::new(None),
    })
}

/// A picture of the stream. It is none, but nobody looks into it.
fn frame(words: &str) -> Value {
    let data = base64::engine::general_purpose::STANDARD.encode(words);
    let size = json!({ "deviceWidth": 960, "deviceHeight": 600, "pageScaleFactor": 1 });
    json!({ "method": "Page.screencastFrame", "params": { "data": data, "metadata": size, "sessionId": 1 } })
}

fn came(url: &str, missed: &str) -> Value {
    json!({ "method": "Page.frameNavigated", "params": { "frame": { "id": "frame", "url": url, "unreachableUrl": missed } } })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_way_back_is_asked_for_until_there_is_an_answer() {
    let mut asked = 0;
    let session = pretend(move |method, _| match method {
        "Page.navigate" => vec![(0, came("http://localhost/two", "")), (0, json!({ "result": {} }))],
        "Page.getNavigationHistory" => {
            asked += 1;
            let list = json!({ "currentIndex": 1, "entries": [{ "url": "http://localhost/one" }, { "url": "http://localhost/two" }] });
            let refused = json!({ "error": { "message": "Not attached to an active page" } });
            vec![(0, if asked < 4 { refused } else { json!({ "result": list }) })]
        }
        _ => vec![(0, json!({ "result": {} }))],
    });
    let view = View::new(session, &Film::new(), true);
    view.go(&Url::parse("http://localhost/two").unwrap(), &[], None).await.unwrap();
    until("the way back", async || view.shown().back).await;
}

#[tokio::test]
async fn what_is_said_late_about_the_page_before_does_not_count() {
    let session = pretend(|method, params| {
        let mut out = Vec::new();
        if method == "Page.navigate" && params["url"] == "http://localhost/there" {
            // More than anybody deals with in one go.
            out.extend((0..300).map(|n| (0, json!({ "method": "Nothing.new", "params": { "n": n } }))));
            out.push((0, came("chrome-error://chromewebdata/", "http://localhost/gone")));
            out.push((0, came("http://localhost/there", "")));
        }
        out.push((0, json!({ "result": {} })));
        out
    });
    let view = Arc::new(View::new(session, &Film::new(), true));
    let on_the_way = view.clone();
    let there = tokio::spawn(async move {
        on_the_way.go(&Url::parse("http://localhost/there").unwrap(), &[], None).await.unwrap();
    });
    tokio::task::yield_now().await;
    // There is only this thread, and it is held until all of that was said. So the answer is there before the end of it is
    // dealt with.
    std::thread::sleep(Duration::from_millis(300));
    there.await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let shown = view.shown();
    assert_eq!((shown.trouble.as_deref(), shown.url.as_str()), (None, "http://localhost/there"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_film_that_says_nothing_is_begun_again_while_somebody_looks() {
    let orders = Arc::new(Mutex::new(Vec::new()));
    let seen = orders.clone();
    let session = pretend(move |method, _| {
        held(&seen).push(method.to_string());
        let begun = held(&seen).iter().filter(|m| *m == "Page.startScreencast").count();
        match method {
            "Page.startScreencast" if begun == 2 => vec![(0, json!({ "result": {} })), (0, frame("here it is"))],
            "Page.captureScreenshot" => vec![(0, json!({ "error": { "message": "Unable to capture screenshot" } }))],
            _ => vec![(0, json!({ "result": {} }))],
        }
    });
    let film = Film::new();
    let view = View::new(session, &film, true);
    let begun = || held(&orders).iter().filter(|m| *m == "Page.startScreencast").count();
    // Nobody can see it, so nobody misses anything.
    view.fit(&ROOMY).await.unwrap();
    view.rest();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(begun() == 1 && !held(&orders).iter().any(|m| m == "Page.captureScreenshot"), "{:?}", held(&orders));
    held(&orders).clear();
    view.fit(&ROOMY).await.unwrap();
    until("a picture", async || film.pictures().borrow().as_ref().is_some_and(|p| p.bytes == b"here it is")).await;
    // Once it speaks, it is left alone.
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(begun(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_copied_before_the_page_has_seen_the_last_key() {
    let orders = Arc::new(Mutex::new(Vec::new()));
    let seen = orders.clone();
    let session = pretend(move |method, _| {
        held(&seen).push(method.to_string());
        vec![(if method.starts_with("Input.") { 100 } else { 0 }, json!({ "result": {} }))]
    });
    held(&session.state).url = "http://localhost/".into();
    let view = View::new(session, &Film::new(), true);
    view.act(&press("a", "", 2)).await.unwrap();
    assert!(timeout(Duration::from_millis(50), view.marked(false)).await.is_err());
    tokio::time::sleep(Duration::from_millis(400)).await;
    // The key goes down and up, and nobody has asked the page for anything yet.
    assert_eq!(*held(&orders), ["Input.dispatchKeyEvent", "Input.dispatchKeyEvent"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sharp_picture_that_never_comes_holds_up_nothing_and_is_asked_for_again() {
    let sharp = json!({ "result": { "data": base64::engine::general_purpose::STANDARD.encode("sharp") } });
    let mut asked = 0;
    let session = pretend(move |method, _| match method {
        "Page.startScreencast" => vec![(0, json!({ "result": {} })), (0, frame("one page"))],
        "Page.captureScreenshot" => {
            asked += 1;
            match asked {
                // Another page comes in that moment, and there is no answer about the one before it.
                1 => vec![(20, frame("the next page"))],
                2 => vec![(0, json!({ "error": { "message": "Unable to capture screenshot" } }))],
                _ => vec![(20, sharp.clone())],
            }
        }
        _ => vec![(0, json!({ "result": {} }))],
    });
    let film = Film::new();
    let view = View::new(session, &film, true);
    let start = Instant::now();
    view.fit(&ROOMY).await.unwrap();
    let mut pictures = film.pictures();
    let mut seen = Vec::new();
    while seen.last().is_none_or(|s| s != "sharp") {
        timeout(Duration::from_secs(3), pictures.changed()).await.expect("no picture came any more").unwrap();
        seen.push(String::from_utf8(pictures.borrow_and_update().as_ref().unwrap().bytes.clone()).unwrap());
    }
    assert!(seen.contains(&"the next page".to_string()) && start.elapsed() < Duration::from_secs(2), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_cannot_be_exact_works_too() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/where", ROOMY).await;
    s.f.browsers.get("user").unwrap().give_size(&ROOMY, false).await.unwrap();
    assert_eq!(size(&*s.sharp().await), (960, 600));
    view.act(&click(200.0, 125.0)).await.unwrap();
    s.title(&view, "0: 200 125").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_has_a_finger_instead_of_a_mouse() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/", Room { phone: true, width: 600.0, height: 633.0, ratio: 1.0 }).await;
    let first = s.sharp().await;
    assert_eq!(size(&first), (293, 633));
    assert_eq!((view.shown().size.width, view.shown().size.height), (390.0, 844.0));
    // The page is wider than a phone, so it is drawn smaller. What the user sees is what they press.
    let zoom = view.shown().size.zoom;
    assert!(zoom < 0.8, "{zoom}");
    let done = view.act(&click(200.0 * zoom, 125.0 * zoom)).await.unwrap();
    assert_eq!(done.cursor, None);
    s.title(&view, "clicked 1 by a finger").await;
    // So is one that knows nothing of phones.
    s.go(&view, "/old").await;
    s.sharp().await;
    let zoom = view.shown().size.zoom;
    assert!(zoom < 0.5, "{zoom}");
    let (x, y) = (350.0 * zoom, 245.0 * zoom);
    let there = view.at(x, y, false).await.unwrap();
    assert_eq!((there["kind"].as_str(), there["name"].as_str()), (Some("button"), Some("Old")));
    assert!((there["width"].as_f64().unwrap() - 300.0 * zoom).abs() < 1.0, "{there}");
    view.act(&click(x, y)).await.unwrap();
    s.title(&view, "hit").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pointing_at_something_says_what_it_is_and_where() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/", ROOMY).await;
    // On the bold word in the button, and the button is meant.
    let short = view.at(180.0, 125.0, false).await.unwrap();
    let want = json!({ "x": 100.0, "y": 100.0, "width": 200.0, "height": 50.0, "kind": "button", "name": "Buy now" });
    assert_eq!(short, want);
    let all = view.at(180.0, 125.0, true).await.unwrap();
    assert_eq!((all["trail"].as_str(), all["tag"].as_str()), (Some("button#go"), Some("button")));
    assert!(
        all["html"].as_str().unwrap().contains("class=\"big blue\"") && all["looks"]["font-size"].is_string(),
        "{all}"
    );
    let words = view.at(130.0, 408.0, true).await.unwrap();
    assert_eq!((words["kind"].as_str(), words["words"].as_str()), (Some("text"), Some("Some words here")));
    // What stands in a field stays there.
    let form = view.at(440.0, 312.0, true).await.unwrap();
    assert!(!form.to_string().contains("hunter2"), "{form}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cursor_that_blinks_does_not_make_the_page_flicker() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/", ROOMY).await;
    view.act(&click(200.0, 215.0)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let mut pictures = s.film.pictures();
    let end = Instant::now() + Duration::from_secs(3);
    let mut kinds = Vec::new();
    while Instant::now() < end {
        if timeout(Duration::from_millis(200), pictures.changed()).await.is_ok() {
            kinds.push(pictures.borrow_and_update().as_ref().unwrap().mime);
        }
    }
    assert!(kinds.len() < 14 && kinds.iter().all(|k| *k == "image/png"), "{kinds:?}");
    // Nobody looks any more: no pictures.
    view.rest();
    tokio::time::sleep(Duration::from_millis(500)).await;
    pictures.borrow_and_update();
    assert!(timeout(Duration::from_millis(1_500), pictures.changed()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_at_rest_stays_at_rest_on_every_screen() {
    let Some(s) = Stage::new().await else { return };
    let view = s.page("/long", ROOMY).await;
    let on = |width: f64, height: f64, ratio: f64| Room { width, height, ratio, phone: false };
    let phone = Room { phone: true, width: 390.0, height: 844.0, ratio: 1.4 };
    for room in [on(683.0, 818.0, 2.0), on(683.0, 818.0, 1.0), on(1_280.0, 800.0, 1.5), phone, ROOMY] {
        view.fit(&room).await.unwrap();
        let last = s.sharp().await;
        let mut pictures = s.film.pictures();
        pictures.borrow_and_update();
        // Making a sharp picture makes the browser send others. None of them is news.
        let more = timeout(Duration::from_millis(1_200), pictures.changed()).await;
        assert!(more.is_err(), "{room:?} {:?}", size(&last));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_of_an_agent_can_be_watched_and_not_touched() {
    let Some(s) = Stage::new().await else { return };
    let mut ctx = s.f.ctx();
    ctx.hosts = vec![s.base.trim_start_matches("http://").into()];
    let call = async |name: &str, args: Value| {
        let args = read_arguments(name, &args.to_string()).unwrap();
        let plan = plan_call(name, &args, &ctx).await.unwrap();
        run_call(name, &args, &plan, &ctx).await.unwrap().text
    };
    assert!(s.f.browsers.of_agent("test", "", &s.film).is_none() && s.f.browsers.agents().is_empty());
    let page = call("browser_open", json!({ "url": format!("{}/", s.base) })).await;
    until("its title", async || s.f.browsers.agents().first().is_some_and(|a| a.title == "Shop")).await;
    let open = s.f.browsers.agents();
    assert_eq!((open.len(), open[0].owner.as_str(), open[0].agent.as_str()), (1, "test", ""));
    let view = s.f.browsers.of_agent("test", "", &s.film).unwrap();
    view.fit(&ROOMY).await.unwrap();
    s.sharp().await;
    assert_eq!((view.shown().size.width, view.shown().size.height), (1_280.0, 800.0));
    for refused in [view.act(&click(200.0, 125.0)).await.map(|_| ()), view.reload().await, view.step(-1).await] {
        assert!(refused.unwrap_err().message.contains("You can look on"));
    }
    assert_eq!(view.at(180.0, 125.0, false).await.unwrap()["name"], "Buy now");
    // The agent works on, and the user sees it.
    let mut pictures = s.film.pictures();
    pictures.borrow_and_update();
    let at = page.find("button \"Buy now\"").unwrap();
    let n: u32 = page[page[..at].rfind('[').unwrap() + 1..at].trim().parse().unwrap();
    let said = call("browser_interact", json!({ "steps": [{ "do": "click", "on": n }] })).await;
    assert!(said.contains("Page: clicked 1"), "{said}");
    timeout(Duration::from_secs(4), pictures.changed()).await.unwrap().unwrap();
    // A page of the user is another browser and does not take the place of one of an agent.
    drop(view);
    let own = s.page("/second", ROOMY).await;
    assert_eq!(s.f.browsers.agents().len(), 1);
    assert_eq!(own.shown().title, "Second");
    s.f.browsers.end_for_user();
    until("it is gone", async || own.is_gone()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_without_a_server_is_shown_from_its_folder() {
    let Some(s) = Stage::new().await else { return };
    let page = "<title>One</title><link rel=stylesheet href=/look.css><h1>Hello</h1><button onclick=\"document.title='Two'\">Order now</button>";
    let f = Folder::new(&[("index.html", page), ("look.css", "h1{color:red}"), (".env", "KEY=1")]);
    let site = || Arc::new(Site::new(f.workspace.clone(), "Shop"));
    let own = site();
    let view = s.f.browsers.for_user("", &s.film).await.unwrap();
    view.fit(&ROOMY).await.unwrap();
    let address = Url::parse(&own.starts()[0]).unwrap();
    view.go(&address, &[], Some(own.clone())).await.unwrap();
    s.title(&view, "One").await;
    s.sharp().await;
    assert!(!own.changed() && !view.looks_after_itself());
    std::fs::write(f.workspace.root().join("look.css"), "h1{color:green;font-size:90px}").unwrap();
    assert!(own.changed());
    view.reload().await.unwrap();
    until("the new look", async || view.at(20.0, 60.0, true).await.is_some_and(|a| a["looks"]["font-size"] == "90px"))
        .await;

    // An agent may look at the same page. It is asked about like any other one, and nothing has to be on a list for it.
    let mut ctx = f.ctx();
    ctx.site = Some(site());
    let args = json!({ "url": "http://shop.localhost/" });
    let plan = plan_call("browser_open", &args, &ctx).await.unwrap();
    assert!(
        plan.access == Access::Network && plan.why.as_deref().is_some_and(|w| w.contains("a page of this project"))
    );
    let seen = run_call("browser_open", &args, &plan, &ctx).await.unwrap().text;
    assert!(seen.contains("Page: One") && seen.contains("# Hello"), "{seen}");
    // Once it is open there is nobody whom a button of it could reach, so not every press is a question.
    let button = seen[..seen.find(" button").unwrap()].rsplit('[').next().unwrap().parse::<u32>().unwrap();
    let press = json!({ "steps": [{ "do": "click", "on": button }] });
    let plan = plan_call("browser_interact", &press, &ctx).await.unwrap();
    assert_eq!((plan.access, &plan.risk, &plan.why), (Access::Read, &None, &None));
    let seen = run_call("browser_interact", &press, &plan, &ctx).await.unwrap().text;
    assert!(seen.contains("Page: Two"), "{seen}");
    let secret = json!({ "url": "http://shop.localhost/.env" });
    let plan = plan_call("browser_open", &secret, &ctx).await.unwrap();
    let seen = run_call("browser_open", &secret, &plan, &ctx).await.unwrap().text;
    assert!(seen.contains("Hidden files are not shown") && !seen.contains("KEY"), "{seen}");
    ctx.site = None;
    assert!(plan_call("browser_open", &args, &ctx).await.is_err());
}
