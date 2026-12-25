//! A computer that helps, made by hand, so that it can also behave badly. Real ones are tried in crates/api/tests/pcs.

use super::*;
use crate::local_models::StandIn;
use crate::testkit::Lab;
use domain::clock::{ManualClock, SystemClock};
use link::{Door, Line};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::DropGuard;

const SHOWN: &str = "7k3mxw9qhd2t";

/// Lets in everybody.
struct Anyone;
impl Keeper for Anyone {
    fn knows(&self, _: &Key) -> bool {
        true
    }
    fn code(&self) -> Option<link::Code> {
        Some(link::Code { text: SHOWN.into(), lost: false })
    }
    fn wrong(&self) {}
    fn paired(&self, _: &str, _: Key, _: &str) -> Option<String> {
        Some("BEDROOM".into())
    }
}

/// What it says to a question, piece by piece.
enum Word {
    Says(String),
    Waits(u64),
    /// Nothing more comes, and the line stays open until the other side ends it.
    Silence,
}
use Word::{Says, Silence, Waits};

type Answer = (u16, Vec<Word>);
type Script = Arc<dyn Fn(&str) -> Answer + Send + Sync>;

struct Puppet {
    at: String,
    /// Lines that were ended from the other side while nothing was said.
    ended: Arc<AtomicUsize>,
    _open: DropGuard,
}

async fn puppet(script: impl Fn(&str) -> Answer + Send + Sync + 'static) -> Puppet {
    let (script, ended, stop): (Script, _, _) =
        (Arc::new(script), Arc::new(AtomicUsize::new(0)), CancellationToken::new());
    let me = Arc::new(Identity::new().unwrap());
    let mut door = Door::open(Ipv4Addr::LOCALHOST, 0, me, Arc::new(Anyone), stop.clone()).await.unwrap();
    let (at, count) = (format!("127.0.0.1:{}", door.port), ended.clone());
    tokio::spawn(async move {
        while let Some((line, _)) = door.next().await {
            tokio::spawn(speak(line, script.clone(), count.clone()));
        }
    });
    Puppet { at, ended, _open: stop.drop_guard() }
}

async fn speak(mut line: Line, script: Script, ended: Arc<AtomicUsize>) {
    let (mut asked, mut some) = (Vec::new(), [0; 1_000]);
    let head = loop {
        if let Some(end) = asked.windows(4).position(|w| w == b"\r\n\r\n") {
            break end + 4;
        }
        let Ok(n @ 1..) = line.read(&mut some).await else { return };
        asked.extend_from_slice(&some[..n]);
    };
    let text = String::from_utf8_lossy(&asked[..head]).to_lowercase();
    let size = text.split("content-length: ").nth(1).and_then(|t| t.split("\r\n").next()?.parse().ok()).unwrap_or(0);
    let mut rest = vec![0; size + head - asked.len()];
    line.read_exact(&mut rest).await.unwrap();
    let (status, words) = script(text.split(' ').nth(1).unwrap());
    let head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n");
    line.write_all(head.as_bytes()).await.unwrap();
    line.flush().await.unwrap();
    for word in words {
        match word {
            Says(what) => {
                if line.write_all(format!("{what}\n").as_bytes()).await.is_err() || line.flush().await.is_err() {
                    return;
                }
            }
            Waits(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
            Silence => {
                let _ = line.read(&mut some).await;
                ended.fetch_add(1, Ordering::SeqCst);
                return;
            }
        }
    }
    let _ = line.shutdown().await;
}

fn about(protocol: u32, name: &str, models: usize) -> Word {
    let model = |i: usize| ListedModel { id: format!("model-{i}:q4_0"), free: true, ..Default::default() };
    let models = (0..models).map(model).collect();
    let about = About { protocol, version: "9.9.9".into(), name: name.into(), models, ..Default::default() };
    Says(serde_json::to_string(&News::About(Box::new(about))).unwrap())
}

fn news(what: TurnNews) -> Word {
    Says(serde_json::to_string(&what).unwrap())
}

fn main_pc(clock: SharedClock) -> Lab {
    let pcs = Some(Nearby { name: "DESK".into(), places: Arc::default() });
    Lab::built(clock, StandIn { pcs, ..Default::default() })
}

/// Waits until it is in this state, and says why.
async fn is(lab: &Lab, id: &str, state: &str) -> String {
    for _ in 0..1_000 {
        let all = lab.pcs.helpers();
        let one = all.iter().find(|h| h["id"] == id).unwrap_or_else(|| panic!("{all:?}"));
        if one["state"] == state {
            return one["why"].as_str().unwrap_or_default().to_string();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it never was {state}: {:?}", lab.pcs.helpers());
}

fn count(lab: &Lab, what: &str) -> i64 {
    lab.db.read(|c| Ok(c.query_row(&format!("SELECT count(*) FROM {what}"), [], |r| r.get(0))?)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_says_nothing_any_more_counts_as_gone() {
    let turns = AtomicUsize::new(0);
    let helper = puppet(move |path| {
        let mut words = match path {
            "/watch" => vec![about(PROTOCOL, "BEDROOM", 1)],
            _ => vec![news(TurnNews::Told("Loading Small".into()))],
        };
        if path == "/turn" && turns.fetch_add(1, Ordering::SeqCst) == 0 {
            words.push(news(TurnNews::Ready("turn_1".into())));
        }
        words.push(Silence);
        (200, words)
    })
    .await;
    let lab = main_pc(Arc::new(SystemClock));
    let id = lab.pcs.add(&helper.at, SHOWN).await.unwrap().id;
    is(&lab, &id, "on").await;
    let (told, go_on) = (Mutex::new(vec![]), CancellationToken::new());
    let turn = lab.pcs.ready(&id, "model-0:q4_0", &go_on, &|what| lock(&told).push(what.to_string())).await.unwrap();
    assert_eq!(*lock(&told), ["BEDROOM: Loading Small"]);
    assert!(turn.address.starts_with("http://127.0.0.1:") && turn.address.ends_with("/turn/turn_1"));
    let begun = Instant::now();
    assert_eq!(turn.end().await, "BEDROOM was gone in the middle of the answer.");
    assert!(begun.elapsed() < lab.pcs.pace.silence * 2, "{:?}", begun.elapsed());
    assert!(is(&lab, &id, "off").await.contains("BEDROOM does not answer."));
    is(&lab, &id, "on").await;

    // Whoever stops while the model is still being loaded waits for nothing, and the other computer learns of it.
    let before = helper.ended.load(Ordering::SeqCst);
    let stop = CancellationToken::new();
    let stopped = lab.pcs.ready(&id, "model-0:q4_0", &stop, &|_| stop.cancel()).await.err().unwrap();
    assert_eq!(stopped.kind, ErrorKind::Cancelled);
    for _ in 0..100 {
        if helper.ended.load(Ordering::SeqCst) > before {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the helper still waits for a question");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_this_app_does_not_understand_is_not_asked() {
    let odd = Arc::new(Mutex::new(vec![about(PROTOCOL + 1, "BEDROOM", 1), Silence]));
    let says = odd.clone();
    let helper = puppet(move |_| {
        let again = lock(&says).iter().map(|w| if let Says(w) = w { Says(w.clone()) } else { Silence }).collect();
        (200, again)
    })
    .await;
    let lab = main_pc(Arc::new(SystemClock));
    let id = lab.pcs.add(&helper.at, SHOWN).await.unwrap().id;
    let why = is(&lab, &id, "off").await;
    assert!(why.contains("BEDROOM has version 9.9.9") && why.contains("Bring both up to date"), "{why}");
    assert!(!lab.pcs.is_ready() && count(&lab, "model_routes") == 0);
    let asked = lab.pcs.ready(&id, "model-0:q4_0", &CancellationToken::new(), &|_| {}).await.err().unwrap();
    assert_eq!((asked.kind, asked.message), (ErrorKind::LocalModelFailed, why));

    // As soon as both understand each other it goes on by itself. More than anybody has is cut short.
    *lock(&odd) = vec![about(PROTOCOL, &format!("  The\n\u{7} {}", "x".repeat(500)), MOST_MODELS + 5), Silence];
    is(&lab, &id, "on").await;
    let name = lab.pcs.name_of(&id).unwrap();
    assert!(name.starts_with("The xxx") && name.chars().count() == 60, "{name:?}");
    assert_eq!(count(&lab, "model_routes"), MOST_MODELS as i64);

    // What it says next is no news, or never ends.
    for strange in ["{\"about\":7}".to_string(), "x".repeat(5 << 20)] {
        *lock(&odd) = vec![about(PROTOCOL, "BEDROOM", 1), Says(strange), Silence];
        is(&lab, &id, "off").await;
        *lock(&odd) = vec![about(PROTOCOL, "BEDROOM", 1), Silence];
        is(&lab, &id, "on").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_comes_back_of_one_that_was_taken_away() {
    let helper = puppet(|path| match path {
        // It has something new to tell all the time.
        "/watch" => (200, (0..2_000).flat_map(|i| [about(PROTOCOL, "BEDROOM", 1 + i % 2), Waits(1)]).collect()),
        _ => (200, vec![]),
    })
    .await;
    let lab = main_pc(Arc::new(SystemClock));
    for _ in 0..10 {
        let id = lab.pcs.add(&helper.at, SHOWN).await.unwrap().id;
        is(&lab, &id, "on").await;
        lab.pcs.remove(&id).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let left = ["pcs", "providers WHERE id GLOB 'pc_*'", "provider_accounts", "model_routes"];
        assert_eq!((left.map(|table| count(&lab, table)), lab.pcs.helpers().len()), ([0; 4], 0));
    }
}

/// The user says that this PC no longer helps the main one, and that one is calling at the same moment.
#[tokio::test(flavor = "multi_thread")]
async fn a_main_pc_that_was_sent_away_is_not_written_down_again() {
    let lab = main_pc(Arc::new(SystemClock));
    for _ in 0..60 {
        let key = Identity::new().unwrap().key;
        lab.pcs.invite();
        let code = lab.pcs.open_code().unwrap().text;
        assert_eq!(lab.pcs.paired(&code, key, "STUDY").as_deref(), Some("DESK"));
        let pcs = lab.pcs.clone();
        let calls = std::thread::spawn(move || (0..20).for_each(|_| drop(pcs.listens(&key))));
        std::thread::sleep(Duration::from_micros(300));
        lab.pcs.forget_main().unwrap();
        calls.join().unwrap();
        assert_eq!((count(&lab, "pcs"), lab.pcs.main().is_none()), (0, true));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helper_says_in_its_own_words_what_is_wrong() {
    let no = |kind: &str| Says(json!({ "error": { "kind": kind, "message": "No room on the disk." } }).to_string());
    let helper = puppet(move |path| match path.split('?').next().unwrap() {
        "/watch" => (200, vec![about(PROTOCOL, "BEDROOM", 1), Silence]),
        "/turn" => (503, vec![no("local_model_failed")]),
        "/voice/setup" => (409, vec![no("refused")]),
        "/voice/view" => (404, vec![no("not_found")]),
        "/voice/say" => (400, vec![no("invalid_request")]),
        _ => (500, vec![Says("<html>".into())]),
    })
    .await;
    let lab = main_pc(Arc::new(SystemClock));
    let id = lab.pcs.add(&helper.at, SHOWN).await.unwrap().id;
    is(&lab, &id, "on").await;
    let turn = lab.pcs.ready(&id, "x", &CancellationToken::new(), &|_| {}).await.err().unwrap();
    assert_eq!((turn.message.as_str(), turn.reached), ("BEDROOM: No room on the disk.", false));
    let how = Voice::default();
    let kinds = [
        lab.pcs.voice(&id, "setup", &json!({})).await.unwrap_err(),
        lab.pcs.voice(&id, "view", &json!({})).await.unwrap_err(),
        lab.pcs.say(&id, "x", &how).await.unwrap_err(),
        lab.pcs.hear(&id, vec![1], &how).await.unwrap_err(),
    ];
    assert!(kinds[..3].iter().all(|k| k.message == "No room on the disk."), "{kinds:?}");
    assert!(kinds[3].message.contains("answered with an error (500"), "{kinds:?}");
    let kinds = kinds.map(|k| k.kind);
    assert_eq!(kinds, [FailureKind::Refused, FailureKind::NotFound, FailureKind::Invalid, FailureKind::Failed]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_ends_after_a_while_and_after_some_guesses() {
    let clock = ManualClock::at(1_800_000_000_000);
    let lab = main_pc(clock.clone());
    let (pcs, stop) = (lab.pcs.clone(), CancellationToken::new());
    let _open = stop.clone().drop_guard();
    let me = pcs.identity().unwrap();
    let door = Door::open(Ipv4Addr::LOCALHOST, 0, me.clone(), pcs.clone(), stop).await.unwrap();
    let at = format!("127.0.0.1:{}", door.port);
    let other = Identity::new().unwrap();
    let pair = async |code: &str| link::pair(&at, &other, code, "STUDY").await;
    let code = || pcs.open_code().unwrap().text;

    pcs.invite();
    let first = code();
    assert_eq!(pcs.add(&at, &first).await.unwrap_err().kind, FailureKind::Failed);
    assert!(pcs.add(&at, &first).await.unwrap_err().message.contains("the PC you are sitting at"));
    assert!(pcs.main().is_none() && pcs.helpers().is_empty(), "it does not help itself");
    for _ in 0..TRIES {
        assert_eq!(pair("aaaaaaaaaaaa").await, Err(Trouble::WrongCode));
    }
    assert!(pcs.open_code().unwrap().is_lost() && !pcs.sign(1).open);
    assert_eq!(pair(&first).await, Err(Trouble::TooOften), "now not even the right one counts");
    pcs.invite();
    let second = code();
    assert!(first != second && pcs.sign(1).open);
    clock.advance(CODE);
    assert_eq!(pair(&second).await, Err(Trouble::NoCode));
    pcs.invite();
    let third = code();
    clock.advance(CODE - 1);
    assert_eq!(pair(&third).await, Ok((me.key, "DESK".into())));
    assert_eq!(pcs.main().unwrap().0.name, "STUDY");
    assert_eq!(pair(&third).await, Err(Trouble::NoCode), "it lets in one");
}

#[tokio::test]
async fn what_speaks_of_an_unknown_pc_goes_when_the_app_starts() {
    let lab = main_pc(Arc::new(SystemClock));
    let model = ListedModel { id: "small:q4_0".into(), free: true, ..Default::default() };
    lab.registry.set_this_pc(vec![model.clone()]).unwrap();
    lab.registry.set_other_pc("pc_gone", "ATTIC", vec![model]).unwrap();
    let work = [("chat", "pc_gone"), ("review", "pc_gone:small:q4_0"), ("coding", "this-pc:small:q4_0")];
    lab.settings.change(|s| s.pcs.work = work.map(|(a, b)| (a.into(), b.into())).into()).unwrap();
    lab.pcs.start().await.unwrap();
    let accounts: Vec<String> = lab.registry.accounts().unwrap().into_iter().map(|a| a.id).collect();
    assert_eq!(accounts, [THIS_PC]);
    assert_eq!(lab.settings.get().pcs.work, BTreeMap::from([("coding".into(), "this-pc:small:q4_0".into())]));
}

#[tokio::test]
async fn whoever_looks_for_a_helper_asks_where_it_answers() {
    let lab = Lab::empty();
    lab.settings.change(|s| s.pcs.port = 5_000).unwrap();
    assert_eq!(lab.pcs.place(), (Ipv4Addr::UNSPECIFIED, 5_000));
    assert_eq!(lab.pcs.sign_at(5_000), link::PORT, "nobody could know another one");
    assert_eq!(lab.pcs.sign(5_000).port, 5_000);
}
