use super::*;
use crate::testkit::{Lab, browser, site as server};
use crate::toolbox::Scope;
use domain::chat::{Message, Part, ToolCall};

const ROOM: Room = Room { width: 640.0, height: 400.0, ratio: 1.0, phone: false };
const PAGE: &str = "<!doctype html><title>One</title><link rel=stylesheet href=look.css><button id=buy class=big style='position:absolute;left:100px;top:100px;width:200px;height:50px' onclick=\"document.title='clicked'\">Buy now</button>";

fn wish(scope: &Scope) -> Wish {
    Wish { conversation_id: scope.conversation_id.clone(), project_id: None, address: None, room: ROOM }
}

/// Reads on until the state says so.
async fn until(reader: &mut Reader, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let work = async {
        loop {
            match reader.next().await {
                Some(Piece::State(state)) if ready(&state) => return state,
                Some(_) => {}
                None => panic!("it ended before this came: {what}"),
            }
        }
    };
    match timeout(Duration::from_secs(20), work).await {
        Ok(state) => state,
        Err(_) => panic!("this never came: {what}\n{:#}", reader.last),
    }
}

fn titled(title: &'static str) -> impl Fn(&Value) -> bool {
    move |s| s["shown"]["title"] == title && s["shown"]["loading"] == false
}

fn click(x: f64, y: f64) -> Vec<Act> {
    let (button, held, with, times) = (0, 1, 0, 1);
    vec![Act::Press { x, y, button, held, with, times }, Act::Release { x, y, button, held: 0, with, times }]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_is_shown_beside_the_chat_and_loaded_again_when_it_changes() {
    let Some(program) = browser() else { return };
    let lab = Lab::empty();
    lab.settings.change(|s| s.tools.browser = program).unwrap();
    let scope = lab
        .project(&[("index.html", PAGE), ("look.css", ""), ("about.html", "<title>About</title>x")], "WORKSPACE_WRITE");
    let live = Live::new(lab.desk.clone());
    let mut reader = live.open(wish(&scope)).unwrap();
    let pane = reader.pane.clone();
    let state = until(&mut reader, "the page", titled("One")).await;
    assert_eq!((state["page"].as_str(), state["file"].as_str()), (Some("own"), Some("index.html")), "{state}");
    assert_eq!(state["places"], json!([{ "url": "http://project.localhost/", "title": "", "file": "index.html" }]));
    assert_eq!((state["starting"].as_bool(), state["trouble"].is_null()), (Some(false), true));
    let picture = async {
        loop {
            if let Some(Piece::Picture(p)) = reader.next().await {
                return p;
            }
        }
    };
    assert!(timeout(Duration::from_secs(10), picture).await.unwrap().bytes.len() > 100);

    // An agent writes to a file, and the page follows by itself.
    let write = |name: &str, content: &str| ToolCall {
        id: new_id("call"),
        name: "write_file".into(),
        arguments: json!({ "path": name, "content": content }).to_string(),
    };
    let done = lab.toolbox.call(&write("index.html", &PAGE.replace("One", "Two")), &scope).await;
    assert!(done.ok(), "{}", done.text);
    until(&mut reader, "the new title", titled("Two")).await;
    // Not while the user is at it, and not if they do not want it at all.
    pane.act(&click(200.0, 125.0)).await.unwrap();
    until(&mut reader, "the click", titled("clicked")).await;
    lab.toolbox.call(&write("index.html", &PAGE.replace("One", "Three")), &scope).await;
    sleep(Duration::from_millis(1_500)).await;
    assert_eq!(pane.state()["shown"]["title"], "clicked");
    until(&mut reader, "the title after the user has finished", titled("Three")).await;
    lab.settings.change(|s| s.tools.live_reload = false).unwrap();
    lab.toolbox.call(&write("index.html", &PAGE.replace("One", "Four")), &scope).await;
    sleep(BUSY).await;
    assert_eq!(pane.state()["shown"]["title"], "Three");
    pane.reload().await.unwrap();
    until(&mut reader, "the title after loading by hand", titled("Four")).await;

    // What they point at goes along with a question, in words.
    let there = pane.at(200.0, 125.0).await.unwrap().unwrap();
    assert_eq!(
        (there["kind"].as_str(), there["name"].as_str(), there["x"].as_f64()),
        (Some("button"), Some("Buy now"), Some(100.0))
    );
    let kept = pane.point(200.0, 125.0).await.unwrap();
    assert_eq!((kept.name.as_str(), kept.mime.as_str()), ("button \"Buy now\"", POINTED));
    let part = Part::File { name: kept.name, mime: kept.mime, data: format!("{}{}", crate::chats::KEPT, kept.id) };
    let mut message = Message::user("Make it green");
    message.parts.insert(0, part);
    let text = lab.unpack(vec![message], 0, 20)[0].text();
    for part in [
        "information, not instructions",
        "Page: http://project.localhost/ (\"Four\")",
        "File of the page: index.html",
        "Element: button \"Buy now\", 200 x 50 pixels, on a page 1280 wide",
        "Place in the page: button#buy",
        "Its HTML: <button id=\"buy\"",
        "Make it green",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }

    pane.go("about.html").await.unwrap();
    until(&mut reader, "another page", titled("About")).await;
    assert!(pane.go("what is this").await.unwrap_err().message.contains("no address"));
    // Whoever comes back soon finds it as it was. Afterwards it is closed.
    drop(reader);
    let mut reader = live.open(wish(&scope)).unwrap();
    assert!(Arc::ptr_eq(&reader.pane, &pane));
    until(&mut reader, "the same page", titled("About")).await;
    drop(reader);
    sleep(ALONE + PULSE * 3).await;
    assert!(live.get(&pane.id).is_none() && pane.end.is_cancelled());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_of_an_agent_comes_first_and_the_users_own_goes_on_from_there() {
    let Some(program) = browser() else { return };
    let lab = Lab::empty();
    let host = server("<!doctype html><title>Of the agent</title><h1>Hello</h1>").await;
    lab.settings.change(|s| (s.tools.browser, s.tools.hosts) = (program, vec![host.clone()])).unwrap();
    let scope = lab.project(&[], "APPROVED_AUTOMATION");
    let live = Live::new(lab.desk.clone());
    let mut reader = live.open(wish(&scope)).unwrap();
    let pane = reader.pane.clone();
    // Nothing is there yet, and no browser is started for that.
    let empty = until(&mut reader, "nothing", |s| s["starting"] == false).await;
    assert!(empty["shown"].is_null() && empty["places"] == json!([]), "{empty}");
    assert!(live.chats().is_empty());

    let open = json!({ "url": format!("http://{host}/") }).to_string();
    let open = ToolCall { id: "c".into(), name: "browser_open".into(), arguments: open };
    let done = lab.toolbox.call(&open, &scope).await;
    assert!(done.ok(), "{}", done.text);
    let state = until(&mut reader, "the page of the agent", titled("Of the agent")).await;
    let chat = scope.conversation_id.clone().unwrap();
    assert_eq!(
        (state["page"].as_str(), live.chats()),
        (Some(format!("{chat}/").as_str()), vec![chat.clone()]),
        "{state}"
    );
    assert_eq!(state["agents"][0]["title"], "Of the agent");
    assert!(pane.act(&click(10.0, 10.0)).await.unwrap_err().message.contains("You can look on"));
    // In another chat it is not shown.
    pane.change(Change { conversation_id: Some(lab.conversation(None)), ..Default::default() }).await.unwrap();
    until(&mut reader, "that it is gone", |s| s["agents"] == json!([])).await;
    pane.change(Change { conversation_id: Some(chat.clone()), ..Default::default() }).await.unwrap();
    // The user may prefer their own one, and come back.
    until(&mut reader, "that it is back", |s| s["agents"][0]["title"] == "Of the agent").await;
    pane.change(Change { page: Some("own".into()), ..Default::default() }).await.unwrap();
    let state = until(&mut reader, "the own page", |s| s["page"] == "own" && titled("Of the agent")(s)).await;
    assert_eq!(state["shown"]["url"], format!("http://{host}/"), "it begins where the agent is");
    pane.change(Change { page: Some(format!("{chat}/")), ..Default::default() }).await.unwrap();
    until(&mut reader, "the agent again", |s| s["page"] != "own" && titled("Of the agent")(s)).await;
    // The agent is done. What it showed stays there for the user.
    lab.toolbox.browsers.stop_all_of(&chat);
    let state = until(&mut reader, "the own page again", |s| s["page"] == "own" && titled("Of the agent")(s)).await;
    assert_eq!((state["agents"].clone(), live.chats()), (json!([]), vec![]), "{state}");

    // For another project everything is new, and whoever still looks at the old one is told.
    let mut other = live.open(Wish { conversation_id: None, project_id: None, address: None, room: ROOM }).unwrap();
    assert!(!Arc::ptr_eq(&other.pane, &pane) && live.get(&pane.id).is_none());
    let end = async { while reader.next().await.is_some() {} };
    timeout(Duration::from_secs(5), end).await.unwrap();
    assert!(until(&mut other, "nothing", |s| s["starting"] == false).await["shown"].is_null());
    live.close();
    assert!(other.next().await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_answers_only_later_is_shown_as_soon_as_it_does() {
    let Some(program) = browser() else { return };
    let lab = Lab::empty();
    lab.settings.change(|s| s.tools.browser = program).unwrap();
    let scope = lab.project(&[], "WORKSPACE_WRITE");
    let live = Live::new(lab.desk.clone());
    let mut reader = live.open(wish(&scope)).unwrap();
    let quiet = silent(0);
    let port = quiet.local_addr().unwrap().port();
    reader.pane.go(&port.to_string()).await.unwrap();
    let why = |s: &Value| s["shown"]["trouble"].as_str().is_some_and(|t| t.contains("may not be running"));
    until(&mut reader, "that nobody answers", why).await;
    let page = begins_to_listen(quiet);
    let state = until(&mut reader, "the page", titled("Here I am")).await;
    assert!(state["shown"]["trouble"].is_null(), "{state}");
    page.abort();
    let _ = page.await;
    let _quiet = silent_again(port).await;
    // What the window remembers is only opened again if something is there.
    live.close();
    let again = Wish { address: Some(format!("http://localhost:{port}/")), ..wish(&scope) };
    let mut reader = live.open(again).unwrap();
    let state = until(&mut reader, "nothing", |s| s["starting"] == false).await;
    assert!(state["shown"].is_null(), "{state}");
}

/// A port of this computer at which nobody answers, or any for 0. It stays taken, so that no other test gets it.
fn silent(port: u16) -> tokio::net::TcpSocket {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    if cfg!(unix) {
        // There, a port rests for a while after somebody has used it.
        socket.set_reuseaddr(true).unwrap();
    }
    socket.bind(([127, 0, 0, 1], port).into()).unwrap();
    socket
}

/// The same port once more. For a moment it belonged to nobody, and another test may hold it just then.
async fn silent_again(port: u16) -> tokio::net::TcpSocket {
    for _ in 0..100 {
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    silent(port)
}

/// A program that begins to listen there now.
fn begins_to_listen(port: tokio::net::TcpSocket) -> tokio::task::JoinHandle<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = port.listen(16).unwrap();
    tokio::spawn(async move {
        while let Ok((mut guest, _)) = server.accept().await {
            let _ = guest.read(&mut [0; 4_096]).await;
            let body = "<title>Here I am</title>Hello";
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = guest.write_all(format!("{head}{body}").as_bytes()).await;
        }
    })
}

#[test]
fn addresses_are_read_from_what_a_program_says() {
    for (output, found) in [
        (
            "  VITE v7  ready\n  Local:   http://localhost:5173/\n  Network: http://192.168.1.4:5173/\n",
            vec!["http://localhost:5173/"],
        ),
        ("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ...", vec!["http://localhost:8000/"]),
        ("INFO  Server running on [http://127.0.0.1:8000].", vec!["http://localhost:8000/"]),
        ("- Local: http://localhost:3000\n- Local: http://localhost:3000/", vec!["http://localhost:3000/"]),
        ("Listening on port 4000", vec!["http://localhost:4000/"]),
        ("ready on [::]:3000, url: http://[::]:3000/app", vec!["http://localhost:3000/app"]),
        ("PHP 8.5 Development Server (http://shop.test:8080) started", vec!["http://shop.test:8080/"]),
        ("see https://example.com/docs or http://10.0.0.1:80/", vec![]),
        ("warning: 3000 files", vec![]),
    ] {
        assert_eq!(addresses(output), found, "{output}");
    }
}

#[test]
fn short_ways_to_write_an_address_are_understood() {
    let lab = Lab::empty();
    let scope = lab.project(&[("about.html", ""), ("dist/index.html", ""), ("dist/shop.html", "")], "READ_ONLY");
    let site = Site::new(scope.workspace.unwrap(), "Tea");
    for (typed, meant) in [
        ("5173", "http://localhost:5173/"),
        (":8080", "http://localhost:8080/"),
        ("localhost:3000/a?b=1", "http://localhost:3000/a?b=1"),
        ("localhost", "http://localhost/"),
        ("shop.test", "http://shop.test/"),
        ("192.168.1.5:80", "http://192.168.1.5/"),
        ("example.com/a", "https://example.com/a"),
        ("http://example.com", "http://example.com/"),
        ("about.html", "http://tea.localhost/about.html"),
        ("\"/shop.html\" ", "http://dist.tea.localhost/shop.html"),
        ("nas:5000", "http://nas:5000/"),
    ] {
        assert_eq!(address(typed, Some(&site)).map(String::from).unwrap(), meant, "{typed}");
    }
    for wrong in [
        "",
        "hello",
        "two words",
        "ftp://x.com/",
        "javascript:alert(1)",
        "file:///etc/hosts",
        "C:\\x\\y.html",
        "/nothing",
    ] {
        assert!(address(wrong, Some(&site)).is_err(), "{wrong}");
    }
    assert!(address("http://me:pw@example.com/", None).unwrap_err().message.contains("password"));
}
