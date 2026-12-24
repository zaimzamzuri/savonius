use super::*;
use domain::clock::ManualClock;
use std::sync::Mutex;
use store::MemorySecrets;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What the stand-in for the service says about the account, and how many searches it was asked for.
#[derive(Default)]
struct Service {
    used: f64,
    limit: Option<f64>,
    /// The status of the next searches. Empty: they work.
    fails: Option<u16>,
    searches: usize,
    asked: usize,
}

struct Lab {
    all: Arc<Searches>,
    service: Arc<Mutex<Service>>,
    clock: Arc<ManualClock>,
    secrets: Arc<MemorySecrets>,
    db: Arc<Db>,
    settings: Shared,
    address: String,
}

/// Answers like Tavily, and at "/own/search" like a SearXNG server.
async fn stand_in(service: Arc<Mutex<Service>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let service = service.clone();
            tokio::spawn(async move {
                let mut text = String::new();
                let mut piece = [0u8; 4096];
                // The body comes with the head or right after it, and all of ours end with a brace.
                while let Ok(n) = stream.read(&mut piece).await {
                    text.push_str(&String::from_utf8_lossy(&piece[..n]));
                    if n == 0 || (text.contains("\r\n\r\n") && (text.starts_with("GET") || text.ends_with('}'))) {
                        break;
                    }
                }
                let (status, body) = {
                    let mut s = service.lock().unwrap();
                    let hits = |of: &str| json!({ "results": [{ "title": of, "url": "https://a.example", "content": "x" }], "usage": { "credits": 1 } });
                    if text.starts_with("GET /own/search") {
                        (200, hits("from my server"))
                    } else if !text.contains("tvly-good-key") {
                        (401, json!({ "detail": { "error": "Unauthorized" } }))
                    } else if text.starts_with("GET /usage") {
                        s.asked += 1;
                        let account =
                            json!({ "current_plan": "Researcher", "plan_usage": s.used, "plan_limit": s.limit });
                        (200, json!({ "key": { "usage": 0, "limit": null }, "account": account }))
                    } else if let Some(status) = s.fails {
                        (status, json!({ "detail": { "error": "No." } }))
                    } else {
                        s.searches += 1;
                        s.used += 1.0;
                        (200, hits("from Tavily"))
                    }
                };
                let body = body.to_string();
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(format!("{head}{body}").as_bytes()).await;
            });
        }
    });
    address
}

impl Lab {
    async fn new(limit: Option<f64>) -> Self {
        let service = Arc::new(Mutex::new(Service { limit, ..Default::default() }));
        let address = stand_in(service.clone()).await;
        let clock = ManualClock::at_time("2026-12-25T10:00:00Z");
        let db = Arc::new(Db::memory().unwrap());
        let settings = Shared::load(db.clone()).unwrap();
        let secrets = Arc::new(MemorySecrets::default());
        let all = Arc::new(Self::open(&db, &clock, &settings, &secrets, &address));
        Self { all, service, clock, secrets, db, settings, address }
    }

    fn open(
        db: &Arc<Db>,
        clock: &Arc<ManualClock>,
        settings: &Shared,
        secrets: &Arc<MemorySecrets>,
        address: &str,
    ) -> Searches {
        Searches::new(
            db.clone(),
            clock.clone(),
            settings.clone(),
            secrets.clone(),
            Arc::default(),
            Arc::new(Hub::new(db.clone(), clock.clone())),
            Arc::new(Web::new("test/1").unwrap()),
            Tavily::new("test/1", address).unwrap(),
        )
        .unwrap()
    }

    async fn ask(&self) -> std::result::Result<String, String> {
        self.ask_for(Sensitivity::Normal).await
    }
    async fn ask_for(&self, sensitivity: Sensitivity) -> std::result::Result<String, String> {
        let reach = self.all.reach(sensitivity).ok_or("nothing to search with")?;
        reach.search("tea", 5).await.map(|f| f.with).map_err(|e| e.message)
    }
    fn place(&self) -> String {
        self.all.reach(Sensitivity::Normal).unwrap().place()
    }
    fn left(&self) -> f64 {
        self.all.state().unwrap()["tavily"]["left"].as_f64().unwrap()
    }
    fn searches(&self) -> usize {
        self.service.lock().unwrap().searches
    }
}

#[tokio::test]
async fn a_key_is_kept_only_when_it_works_and_never_in_the_database() {
    let lab = Lab::new(Some(1000.0)).await;
    assert!(!lab.all.ready() && lab.all.connect("tvly-wrong-key").await.unwrap_err().contains("does not know"));
    assert!(lab.secrets.list().is_empty() && !lab.all.ready());
    lab.all.connect(" tvly-good-key ").await.unwrap();
    assert!(lab.all.ready() && lab.place() == "Tavily");
    let state = lab.all.state().unwrap();
    assert_eq!((state["tavily"]["left"].as_f64(), state["tavily"]["hint"].as_str()), (Some(1000.0), Some("-key")));
    let kept: String =
        lab.db.read(|c| Ok(c.query_row("SELECT group_concat(value_json) FROM settings", [], |r| r.get(0))?)).unwrap();
    assert!(!kept.contains("tvly"), "{kept}");
    assert_eq!(lab.ask().await.as_deref(), Ok("Tavily"));
    lab.all.disconnect().unwrap();
    assert!(!lab.all.ready() && lab.secrets.list().is_empty() && lab.all.state().unwrap()["tavily"].is_null());
}

#[tokio::test]
async fn searches_stop_when_the_free_ones_are_used_up() {
    let lab = Lab::new(Some(3.0)).await;
    lab.all.connect("tvly-good-key").await.unwrap();
    for left in [2.0, 1.0, 0.0] {
        lab.ask().await.unwrap();
        assert_eq!(lab.left(), left);
    }
    let why = lab.ask().await.unwrap_err();
    assert!(why.contains("used up (3 a month)"), "{why}");
    lab.clock.advance(3 * MINUTE);
    lab.ask().await.unwrap_err();
    assert_eq!(lab.searches(), 3, "nothing went out that was not proven to be free");
    // A new month there.
    lab.service.lock().unwrap().used = 0.0;
    lab.clock.advance(3 * MINUTE);
    lab.ask().await.unwrap();
    assert_eq!(lab.left(), 2.0);
}

#[tokio::test]
async fn what_other_programs_used_counts_and_the_numbers_are_not_asked_for_all_the_time() {
    let lab = Lab::new(Some(1000.0)).await;
    lab.all.connect("tvly-good-key").await.unwrap();
    for _ in 0..5 {
        lab.ask().await.unwrap();
    }
    assert_eq!(lab.service.lock().unwrap().asked, 1);
    lab.service.lock().unwrap().used = 1000.0;
    lab.clock.advance(HOUR);
    assert!(lab.ask().await.unwrap_err().contains("used up"));
    // It says so itself, before our numbers do.
    lab.service.lock().unwrap().used = 0.0;
    lab.clock.advance(HOUR);
    lab.service.lock().unwrap().fails = Some(432);
    assert!(lab.ask().await.unwrap_err().contains("used up"));
    assert_eq!(lab.left(), 0.0);
}

#[tokio::test]
async fn a_plan_without_a_number_is_not_used() {
    let lab = Lab::new(None).await;
    lab.all.connect("tvly-good-key").await.unwrap();
    assert!(lab.ask().await.unwrap_err().contains("does not say how many"));
    assert_eq!(lab.searches(), 0);
}

#[tokio::test]
async fn only_what_may_have_been_answered_counts() {
    let lab = Lab::new(Some(1000.0)).await;
    lab.all.connect("tvly-good-key").await.unwrap();
    lab.service.lock().unwrap().fails = Some(400);
    assert!(lab.ask().await.unwrap_err().contains("400"));
    assert_eq!(lab.left(), 1000.0, "refused, so nothing was used");
    lab.service.lock().unwrap().fails = Some(500);
    lab.ask().await.unwrap_err();
    assert_eq!(lab.left(), 999.0, "nobody knows, so it counts");
    // The app ends in the middle of a search.
    std::mem::forget(lab.all.hold().ok());
    let again = Lab::open(&lab.db, &lab.clock, &lab.settings, &lab.secrets, &lab.address);
    assert_eq!(again.state().unwrap()["tavily"]["left"].as_f64(), Some(998.0));
}

#[tokio::test]
async fn words_of_a_careful_project_never_go_to_a_service_that_keeps_them() {
    let lab = Lab::new(Some(1000.0)).await;
    lab.all.connect("tvly-good-key").await.unwrap();
    for careful in [Sensitivity::NoTraining, Sensitivity::Private] {
        assert_eq!(lab.ask_for(careful).await.unwrap_err(), "nothing to search with");
    }
    lab.settings.change(|s| s.tools.search_url = format!("{}/own", lab.address)).unwrap();
    let host = lab.address.trim_start_matches("http://").to_string();
    assert_eq!(lab.ask_for(Sensitivity::Private).await, Ok(host));
    // Also when that one does not answer.
    lab.settings.change(|s| s.tools.search_url = "http://127.0.0.1:9".into()).unwrap();
    lab.ask_for(Sensitivity::Private).await.unwrap_err();
    assert_eq!(lab.searches(), 0);
}

#[tokio::test]
async fn the_users_own_server_helps_out_or_comes_first() {
    let lab = Lab::new(Some(1.0)).await;
    lab.settings.change(|s| s.tools.search_url = format!("{}/own", lab.address)).unwrap();
    let host = lab.address.trim_start_matches("http://").to_string();
    assert_eq!(lab.ask().await, Ok(host.clone()), "without a key there is only that one");
    lab.all.connect("tvly-good-key").await.unwrap();
    assert_eq!(lab.ask().await.as_deref(), Ok("Tavily"));
    assert_eq!(lab.ask().await, Ok(host.clone()), "the free ones are used up");
    lab.settings.change(|s| s.tools.search_first = "own".into()).unwrap();
    assert_eq!((lab.place(), lab.ask().await), (host.clone(), Ok(host)));
    lab.settings.change(|s| s.tools.search_url = "http://127.0.0.1:9".into()).unwrap();
    let why = lab.ask().await.unwrap_err();
    assert!(why.contains("used up"), "both reasons are named: {why}");
}
