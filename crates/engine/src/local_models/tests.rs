//! The life of a model, with a program in the place of llama.cpp that this test program plays itself.

use super::*;
use crate::brain::{Note, YOU};
use crate::desk::Desk;
use crate::gateway::{Answer, Order};
use crate::router::Job;
use crate::runs::{Ask, Options};
use crate::testkit::{DAILY, Lab, ended, listed};
use domain::chat::{ChatRequest, Message};
use domain::clock::SystemClock;
use domain::cost::CostClass;
use domain::event::RunEvent;
use domain::task::{Mode, RunStatus};
use local::machine::{Card, GIB, MIB, Maker, Memory, Processor};
use local::pretend::{self, BY_NAME, SLOWLY};
use local::program::{Build, Packed};
use local::sample::Sample;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) const SMALL: &str = "small:q4_k_m";
const OTHER: &str = "other:q4_k_m";

/// Not a test: the others start this program once more with this name, and then it plays llama.cpp.
#[test]
#[ignore = "started by other tests"]
fn play() {
    pretend::play();
}

/// A computer with room for so many models at a time.
pub(crate) fn stand_in(room: usize) -> StandIn {
    let machine = move |loaded: usize| Machine {
        system: "windows-x64".into(),
        cards: vec![Card {
            name: "Pretend RTX".into(),
            maker: Maker::Nvidia,
            memory: 12 * GIB,
            free: Some(GIB + room.saturating_sub(loaded) as u64 * 1_200 * MIB),
            ..Default::default()
        }],
        memory: Memory { total: 32 * GIB, free: GIB },
        processor: Processor { cores: 8, fast_cores: 8, threads: 16, ..Default::default() },
        ..Default::default()
    };
    StandIn {
        program: Some(pretend::program("local_models::tests::play", BY_NAME)),
        machine: Some(Arc::new(machine)),
        ..Default::default()
    }
}

pub(crate) fn sample(name: &str) -> Sample {
    Sample::model(name).number("llama.context_length", 65_536)
}

async fn lab(names: &[&str], room: usize) -> Lab {
    lab_on(names, stand_in(room)).await
}

async fn lab_on(names: &[&str], computer: StandIn) -> Lab {
    let lab = Lab::built(Arc::new(SystemClock), computer);
    for name in names {
        let folder = lab.local.folder().join("maker").join(format!("{name}-GGUF"));
        sample(name).write(&folder.join(format!("{name}-Q4_K_M.gguf")));
    }
    lab.local.look().await;
    lab
}

/// Asks the models with these names and no others. Gives back what was said before the answer as well.
pub(crate) async fn ask(
    desk: &Desk,
    text: &str,
    only: &[&str],
) -> (std::result::Result<Answer, ProviderError>, Vec<String>) {
    let heard = Mutex::new(vec![]);
    let request = ChatRequest { messages: vec![Message::user(text)], ..Default::default() };
    let only = only.iter().map(|id| if id.starts_with("acc") { id.to_string() } else { format!("{THIS_PC}:{id}") });
    let job = Job { only: only.collect(), ..Job::of(&request, Mode::Smart) };
    let sink = |e: RunEvent| {
        if let RunEvent::Loading { reason } = e {
            lock(&heard).push(reason);
        }
    };
    let answer = desk.gateway.ask(Order::new(request, job, "test"), &sink).await;
    (answer, heard.into_inner().unwrap())
}

fn text(answer: std::result::Result<Answer, ProviderError>) -> String {
    answer.unwrap().response.message.text()
}

pub(crate) fn awake(desk: &Desk) -> Vec<String> {
    let mut all: Vec<String> = desk.registry.home(THIS_PC).awake.into_iter().collect();
    all.sort();
    all
}

pub(crate) async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..3_000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it never came to this: {what}");
}

pub(crate) async fn shown(desk: &Desk, id: &str) -> Value {
    let all = desk.local.view().await;
    all["models"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap_or_else(|| panic!("{all}")).clone()
}

/// The drive with somebody's models may be one that can only be read, and by choosing it nothing is written there.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_holds_models_is_taken_as_it_is() {
    let lab = lab(&[], 1).await;
    let shelf = lab.data.join("shelf");
    // With a folder of this name the app cannot write its trial file, as on a drive that takes nothing.
    std::fs::create_dir_all(shelf.join(".can-write")).unwrap();
    let to = shelf.to_str().unwrap();
    assert!(!lab.local.may_move(to).unwrap_err().message.is_empty(), "an empty one is tried out first");
    sample("Small").write(&shelf.join("maker").join("Small-GGUF").join("Small-Q4_K_M.gguf"));
    lab.local.may_move(to).unwrap();
}

/// A Mac does not say how much its graphics part has in use, and all of it is in the one memory of the computer.
#[tokio::test(flavor = "multi_thread")]
async fn on_a_mac_our_own_models_count_and_the_memory_that_is_free() {
    let mac = |most: u64, free: u64| StandIn {
        machine: Some(Arc::new(move |_| Machine {
            system: "macos-aarch64".into(),
            cards: vec![Card { maker: Maker::Apple, memory: most, shared: true, ..Default::default() }],
            memory: Memory { total: 64 * GIB, free },
            ..Default::default()
        })),
        ..stand_in(1)
    };
    for (most, stay) in [(2_000 * MIB, false), (6 * GIB, true)] {
        let lab = lab_on(&["Small", "Other"], mac(most, 40 * GIB)).await;
        assert_eq!(lab.local.machine(true).await.card_free(), most);
        ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
        assert_eq!(lab.local.machine(true).await.card_free(), most - 1_100 * MIB);
        ask(&lab, "Hello", &[OTHER]).await.0.unwrap();
        assert_eq!(awake(&lab).len(), if stay { 2 } else { 1 }, "{most}");
    }
    let lab = lab_on(&["Small"], mac(6 * GIB, 3 * GIB)).await;
    assert_eq!(lab.local.machine(true).await.card_free(), 3 * GIB, "never more than there is at all");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_loads_the_model_and_the_next_one_finds_it() {
    let lab = lab(&["Small"], 1).await;
    assert!(lab.local.is_ready() && awake(&lab).is_empty());
    let before = shown(&lab, SMALL).await;
    assert_eq!(
        (before["state"].as_str(), before["fit"].as_str(), &before["ran"]),
        (Some("off"), Some("card"), &Value::Null)
    );

    let (answer, heard) = ask(&lab, "Hello", &[SMALL]).await;
    let answer = answer.unwrap();
    assert_eq!(answer.response.message.text(), "This is small:q4_k_m.");
    assert_eq!((answer.route.provider_id.as_str(), answer.route.class), (THIS_PC, CostClass::OwnComputer));
    assert_eq!(heard, ["Loading Small Q4_K_M into memory.", ""]);
    assert_eq!(awake(&lab), [SMALL]);
    let (answer, heard) = ask(&lab, "Hello again", &[SMALL]).await;
    assert_eq!((text(answer).as_str(), heard.len()), ("This is small:q4_k_m.", 0));

    let now = shown(&lab, SMALL).await;
    assert_eq!((now["state"].as_str(), now["ran"]["taken"]["card"].as_u64()), (Some("ready"), Some(1_100 * MIB)));
    assert!(now["used_at"].is_i64() && lab.local.log(SMALL).unwrap().contains("offloaded"));
    let caps = &lab.registry.routes(crate::registry::Which::NotPaid).unwrap()[0].route.caps;
    assert_eq!((caps.context_window, caps.parallel_tools), (Some(32_768), Some(true)), "as the model said itself");
    assert_eq!(caps.reasoning_levels, Vec::<String>::new(), "the file says that it does not think");

    // What is written down about it is there after the next start.
    let again = lab.start_again_with(stand_in(1));
    again.local.look().await;
    assert_eq!(shown(&again, SMALL).await["ran"], now["ran"]);
    lab.local.stop(SMALL);
    until("it leaves", || awake(&lab).is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_model_has_read_leaves_the_memory_with_it() {
    let lab = lab(&["Small"], 1).await;
    let runs = lab.runs();
    let ask = async |text: &str, chat: Option<String>| {
        let options = Options { route_id: Some(format!("{THIS_PC}:{SMALL}")), ..Default::default() };
        let ask = Ask { conversation_id: chat, text: text.into(), options, ..Default::default() };
        let run = ended(&runs, &runs.ask(&ask).unwrap().id).await;
        assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&run.id));
        run.conversation_id
    };
    // Not before the first answer does the app know what this model can do.
    let chat = ask("What time is it?", None).await;
    ask("And in Kuala Lumpur?", chat.clone()).await;
    let read = || lab.warm.of(chat.as_ref().unwrap()).unwrap();
    let first = read();
    lab.brain.add(Note { text: "The shop is in Ipoh.".into(), source: YOU.into(), ..Default::default() }).unwrap();
    ask("And in Ipoh?", chat.clone()).await;
    assert_eq!((read().system, read().before.len()), (first.system, 4), "it goes on from what it has read");
    lab.local.stop(SMALL);
    until("it leaves", || awake(&lab).is_empty()).await;
    ask("And now?", chat.clone()).await;
    assert!(read().system.contains("The shop is in Ipoh."), "it begins anew: {}", read().system);
}

#[tokio::test(flavor = "multi_thread")]
async fn where_there_is_room_for_one_the_other_leaves() {
    let lab = lab(&["Small", "Other"], 1).await;
    // The second question comes while the first answer is being written. It is finished before its model leaves.
    let (slow, (other, heard)) = tokio::join!(ask(&lab, SLOWLY, &[SMALL]), async {
        until("the first one works", || lab.local.loaded(SMALL).is_some_and(|m| m.is_busy())).await;
        ask(&lab, "Hello", &[OTHER]).await
    });
    assert_eq!((text(slow.0).as_str(), text(other).as_str()), ("This is small:q4_k_m.", "This is other:q4_k_m."));
    assert_eq!(heard, ["Small Q4_K_M leaves the memory first, to make room.", "Loading Other Q4_K_M into memory.", ""]);
    assert_eq!(awake(&lab), [OTHER]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_on_its_way_out_is_waited_for() {
    let lab = lab(&["Small", "Other", "Third"], 2).await;
    ask(&lab, "Hello", &[OTHER]).await.0.unwrap();
    // New settings while it writes an answer, and the next step of the same work right after that.
    let next = async |id: &'static str, change: bool| {
        let writes = || lab.local.loaded(SMALL).is_some_and(|m| m.is_busy());
        tokio::join!(ask(&lab, SLOWLY, &[SMALL]), async {
            until("it writes", writes).await;
            if change {
                lab.local.change(SMALL, Tuning { context: Some(8_192), ..Default::default() }).unwrap();
            } else {
                lab.local.stop(SMALL);
            }
            ask(&lab, "Hello", &[id]).await
        })
    };
    let (slow, (again, heard)) = next(SMALL, true).await;
    assert_eq!([text(slow.0), text(again)], ["This is small:q4_k_m."; 2]);
    assert_eq!(heard, ["Small Q4_K_M leaves the memory first, to make room.", "Loading Small Q4_K_M into memory.", ""]);
    assert_eq!(awake(&lab), [OTHER, SMALL]);
    let (slow, (third, _)) = next("third:q4_k_m", false).await;
    assert_eq!((text(slow.0).as_str(), text(third).as_str()), ("This is small:q4_k_m.", "This is third:q4_k_m."));
    assert_eq!(awake(&lab), [OTHER, "third:q4_k_m"], "nobody else had to go");
}

#[tokio::test(flavor = "multi_thread")]
async fn where_there_is_room_for_two_both_stay() {
    let lab = lab(&["Small", "Other"], 2).await;
    let (one, two, three) =
        tokio::join!(ask(&lab, SLOWLY, &[SMALL]), ask(&lab, "Hello", &[OTHER]), ask(&lab, "Hello", &[SMALL]));
    assert!([text(one.0), text(three.0)].iter().all(|t| t.contains("small")) && text(two.0).contains("other"));
    assert_eq!(awake(&lab), [OTHER, SMALL]);
}

#[tokio::test(flavor = "multi_thread")]
async fn too_little_memory_is_said_before_anything_starts() {
    let lab = lab(&["Small"], 0).await;
    let e = ask(&lab, "Hello", &[SMALL]).await.0.unwrap_err();
    assert!(e.kind == ErrorKind::LocalModelFailed && e.message.contains("not enough free memory"), "{e:?}");
    // The user may know better.
    lab.local.start(SMALL, true).unwrap();
    until("it is loaded", || awake(&lab) == [SMALL]).await;
    assert_eq!(shown(&lab, SMALL).await["problem"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_goes_wrong_is_said_and_the_cloud_takes_over() {
    let id = "no-memory:q4_k_m";
    let mut lab = lab(&["no-memory", "Small-damaged"], 2).await;
    let e = ask(&lab, "Hello", &[id]).await.0.unwrap_err();
    assert!(e.kind == ErrorKind::LocalModelFailed && e.message.contains("not enough memory for the model"), "{e:?}");
    assert!(shown(&lab, id).await["problem"].as_str().unwrap().contains("not enough memory"));

    // Something was changed, so it is asked once more, and then another route answers.
    lab.local.change(id, Tuning { context: Some(8_192), ..Default::default() }).unwrap();
    assert_eq!(shown(&lab, id).await["problem"], Value::Null);
    lab.settings.change(|s| s.routing.own_computers = "first".into()).unwrap();
    let account = lab.add("cloud", DAILY, "", vec![listed("glm-5.3", 128_000, "")]).await;
    let answer = ask(&lab, "Hello", &[id, &format!("{account}:glm-5.3")]).await.0.unwrap();
    assert_eq!((answer.route.provider_id.as_str(), answer.attempts), ("cloud", 2));
    let e = ask(&lab, "Hello", &["small-damaged:q4_k_m"]).await.0.unwrap_err();
    assert!(e.message.contains("download it again"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_ends_by_itself_is_noticed() {
    let id = "dies:q4_k_m";
    let lab = lab(&["dies"], 1).await;
    // On a slow computer it ends before the answer comes. Then that is what is said.
    if let Err(e) = ask(&lab, "Hello", &[id]).await.0 {
        assert!(e.message.contains("not enough memory"), "{e:?}");
    }
    until("it is gone", || awake(&lab).is_empty()).await;
    assert!(shown(&lab, id).await["problem"].as_str().unwrap().contains("not enough memory"));
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_needs_it_so_it_leaves() {
    let lab = lab(&["Small"], 1).await;
    lab.local.change(SMALL, Tuning { idle_minutes: Some(1), ..Default::default() }).unwrap();
    ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
    lab.local.tidy();
    assert_eq!(awake(&lab), [SMALL], "it was needed a moment ago");
    // A computer that was just switched on does not know a time that long ago.
    if let Some(before) = Instant::now().checked_sub(Duration::from_secs(61)) {
        *lock(&lab.local.loaded(SMALL).unwrap().used_at) = before;
        lab.local.tidy();
        until("it leaves", || awake(&lab).is_empty()).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_that_is_stopped_stops_the_loading() {
    let lab = lab(&["Small"], 1).await;
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let told = move |_: &str| stop.cancel();
    let e = lab.local.ready(SMALL, &cancel, &told).await.err().unwrap();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert!(awake(&lab).is_empty() && lab.local.state().starting.is_empty());
    assert_eq!(shown(&lab, SMALL).await["problem"], Value::Null, "nothing is wrong with it");
}

// What comes from the internet ---------------------------------------------------------------------

/// Answers like Hugging Face for one model with these files, maker/Small-GGUF. They only come while `open` says so.
pub(crate) struct Faces {
    pub(crate) address: String,
    pub(crate) open: Arc<AtomicBool>,
}

impl Faces {
    pub(crate) async fn start(files: Vec<(&'static str, Vec<u8>)>) -> Self {
        let about = json!({ "id": "maker/Small-GGUF", "sha": "0123456789abcdef", "gated": false, "cardData": { "license": "apache-2.0" } });
        Self::of(about, files).await
    }

    pub(crate) async fn of(about: Value, files: Vec<(&'static str, Vec<u8>)>) -> Self {
        let folder = local::sample::folder();
        let sum = |bytes: &[u8]| {
            std::fs::write(folder.join("one"), bytes).unwrap();
            tools::hash_file(&folder.join("one")).unwrap()
        };
        // Small texts lie in Git itself, and have no other sum than that of Git.
        let entry = |(path, bytes): &(&str, Vec<u8>)| match path.ends_with(".json") {
            true => json!({ "type": "file", "path": path, "size": bytes.len(), "oid": local::fetch::git_sum(bytes) }),
            false => json!({ "type": "file", "path": path, "size": bytes.len(), "lfs": { "oid": sum(bytes) } }),
        };
        let tree = Value::Array(files.iter().map(entry).collect()).to_string();
        std::fs::remove_dir_all(&folder).unwrap();
        let repo = about["id"].as_str().unwrap().to_string();
        let (page, tree_at) = (format!("/api/models/{repo}"), format!("/api/models/{repo}/tree/"));
        let files_at = format!("/{repo}/resolve/0123456789abcdef/");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let open = Arc::new(AtomicBool::new(true));
        let (all, door) = (Arc::new((files, tree, about.to_string(), [page, tree_at, files_at])), open.clone());
        tokio::spawn(async move {
            while let Ok((mut guest, _)) = listener.accept().await {
                let (all, door) = (all.clone(), door.clone());
                tokio::spawn(async move {
                    let mut head = vec![0; 8_192];
                    let n = guest.read(&mut head).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&head[..n]).into_owned();
                    let path = head.split(' ').nth(1).unwrap_or_default().to_string();
                    let (files, tree, about, [page, tree_at, files_at]) = &*all;
                    let body: Option<&[u8]> = match path.as_str() {
                        p if p == page => Some(about.as_bytes()),
                        p if p.starts_with(tree_at) => Some(tree.as_bytes()),
                        p => {
                            while !door.load(Ordering::SeqCst) {
                                tokio::time::sleep(Duration::from_millis(10)).await;
                            }
                            let name = p.strip_prefix(files_at.as_str()).unwrap_or_default();
                            files.iter().find(|(n, _)| *n == name).map(|(_, bytes)| bytes.as_slice())
                        }
                    };
                    let status = if body.is_some() { "200 OK" } else { "404 Not Found" };
                    let body = body.unwrap_or_default();
                    let head =
                        format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                    let _ = guest.write_all(head.as_bytes()).await;
                    let _ = guest.write_all(body).await;
                });
            }
        });
        Self { address, open }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_comes_from_hugging_face_and_goes_again() {
    let eyes = Sample::empty("clip").tensor("v.blk.0.attn_q.weight", 64);
    let files = vec![("Small-Q4_K_M.gguf", sample("Small").bytes()), ("mmproj-Small-Q8_0.gguf", eyes.bytes())];
    let faces = Faces::start(files).await;
    let stand_in = StandIn { home: Some(faces.address.clone()), ..stand_in(1) };
    let lab = Lab::built(Arc::new(SystemClock), stand_in.clone());
    let page = lab.local.page_of("maker/Small-GGUF").await.unwrap();
    assert_eq!((page["usual"].as_str(), page["licence"].as_str()), (Some("Q4_K_M"), Some("apache-2.0")), "{page}");
    assert_eq!((page["variants"][0]["fit"].as_str(), page["eyes"][0]["label"].as_str()), (Some("card"), Some("Q8_0")));

    let wish =
        |files: &[&str]| Wish { repo: "maker/Small-GGUF".into(), files: files.iter().map(|f| f.to_string()).collect() };
    let both = wish(&["Small-Q4_K_M.gguf", "mmproj-Small-Q8_0.gguf"]);
    let e = lab.local.order(&wish(&["Small-Q8_0.gguf"])).await.unwrap_err();
    assert!(e.message.contains("not on the page"), "{e:?}");
    faces.open.store(false, Ordering::SeqCst);
    let d = lab.local.order(&both).await.unwrap();
    assert_eq!((d.name.as_str(), d.files.last().unwrap().file.path.as_str()), ("Small-Q4_K_M", "Small-Q4_K_M.gguf"));
    assert!(lab.local.order(&both).await.unwrap_err().message.contains("already on its way"));
    assert!(lab.local.may_move("").unwrap_err().message.contains("on its way"));
    assert_eq!(lab.local.view().await["downloads"][0]["state"], "loading");
    lab.local.stop_download(&d.id).unwrap();
    until("it stops", || lab.local.downloads().unwrap()[0].state == "stopped" && !lab.local.at_work()).await;

    // After the next start it still waits until the user lets it go on.
    let again = lab.start_again_with(stand_in);
    again.local.look().await;
    again.local.tidy();
    assert!(!again.local.at_work() && again.local.has_downloads() && !again.local.is_ready());
    faces.open.store(true, Ordering::SeqCst);
    again.local.resume_download(&d.id).unwrap();
    until("it is here", || again.local.is_ready() && !again.local.at_work()).await;
    assert!(!again.local.has_downloads());
    let there = again.local.model(SMALL).unwrap();
    assert_eq!((there.eyes.len(), &there.problem), (1, &None));
    assert!(again.local.order(&both).await.unwrap_err().message.contains("already here"));
    assert_eq!(text(ask(&again, "Hello", &[SMALL]).await.0), "This is small:q4_k_m.");
    assert!(shown(&again, SMALL).await["abilities"]["pictures"] == true, "the file for pictures came along");

    again.local.delete(SMALL).await.unwrap();
    assert!(!again.local.is_ready() && !again.local.folder().join("maker").exists());
    assert!(again.registry.routes(crate::registry::Which::NotPaid).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_that_is_given_up_leaves_nothing() {
    let faces = Faces::start(vec![("Small-Q4_K_M.gguf", sample("Small").bytes())]).await;
    let lab = Lab::built(Arc::new(SystemClock), StandIn { home: Some(faces.address.clone()), ..stand_in(1) });
    faces.open.store(false, Ordering::SeqCst);
    let wish = Wish { repo: "maker/Small-GGUF".into(), files: vec!["Small-Q4_K_M.gguf".into()] };
    let d = lab.local.order(&wish).await.unwrap();
    until("its folder is there", || lab.local.folder().join("maker").exists()).await;
    lab.local.give_up_download(&d.id).await.unwrap();
    assert!(!lab.local.has_downloads() && !lab.local.folder().join("maker").exists());
    assert!(lab.local.stop_download(&d.id).unwrap_err().message.contains("no longer"));
}

#[tokio::test(flavor = "multi_thread")]
async fn llama_cpp_is_put_in_place_once() {
    let packed = Packed { name: "none.zip".into(), size: 5, sha256: "0".repeat(64), ..Default::default() };
    let build = Build {
        id: "pretend".into(),
        name: "Pretend".into(),
        system: "windows-x64".into(),
        maker: Some(Maker::Nvidia),
        driver: None,
        compute: None,
        compute_most: None,
        any_card: false,
        macos: 0,
        files: vec![packed],
    };
    let builds = Builds {
        version: "b2".into(),
        released: String::new(),
        licence: "MIT".into(),
        page: String::new(),
        address: "http://127.0.0.1:1/".into(),
        builds: vec![build],
        ..Builds::own().unwrap()
    };
    let stand_in = StandIn { builds: Some(builds), ..stand_in(1) };
    let lab = Lab::built(Arc::new(SystemClock), stand_in.clone());
    let place = lab.local.folder().join("maker").join("Small-Q4_K_M.gguf");
    sample("Small").write(&place);
    lab.local.look().await;
    assert!(!lab.local.is_ready());
    let e = ask(&lab, "Hello", &[SMALL]).await.0.unwrap_err();
    assert!(e.message.contains("llama.cpp"), "it says what is missing: {e:?}");

    lab.local.install(Runs::Llama).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    let engine = lab.local.view().await["engine"].clone();
    assert_eq!((engine["state"].as_str(), engine["choices"][0]["fits"].as_bool()), (Some("missing"), Some(true)));
    assert!(engine["problem"].as_str().unwrap().contains("cannot be reached"), "{engine}");

    // As if it had been downloaded and unpacked, and one of an earlier version beside it.
    let exe = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    let root = lab.data.join("llama.cpp");
    for folder in ["b2-pretend", "b1-pretend"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join(exe), "").unwrap();
    }
    lab.local.install(Runs::Llama).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    let engine = lab.local.view().await["engine"].clone();
    assert_eq!(
        (engine["state"].as_str(), engine["there"]["devices"][0].as_str()),
        (Some("ready"), Some("Pretend RTX (12 GB)"))
    );
    assert_eq!(engine["there"]["card"], true, "a build for cards of one maker works on the card too");
    assert!(lab.local.is_ready() && !root.join("b1-pretend").exists());
    assert_eq!(text(ask(&lab, "Hello", &[SMALL]).await.0), "This is small:q4_k_m.");

    // The next version of the app wants another one.
    let mut newer = stand_in.clone();
    newer.builds.as_mut().unwrap().version = "b3".into();
    let next = lab.start_again_with(newer);
    next.local.look().await;
    let engine = next.local.view().await["engine"].clone();
    assert_eq!((engine["state"].as_str(), engine["old"].as_str()), (Some("old"), Some("b2")));
    assert!(!next.local.is_ready());
    lab.local.uninstall(Runs::Llama).await.unwrap();
    assert!(!lab.local.is_ready() && !root.join("b2-pretend").exists() && place.exists(), "the models stay");
}

/// Exit codes of other systems have no room for this one.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_part_of_windows_stops_the_installation_at_once() {
    let build = |id: &str| Build {
        id: id.into(),
        name: format!("The {id}"),
        system: "windows-x64".into(),
        maker: None,
        driver: None,
        compute: None,
        compute_most: None,
        any_card: false,
        macos: 0,
        files: vec![Packed { name: format!("{id}.zip"), size: 5, sha256: "0".repeat(64), ..Default::default() }],
    };
    let builds = Builds {
        title: "llama.cpp".into(),
        program: "llama-server".into(),
        starts: "b".into(),
        version: "b2".into(),
        released: String::new(),
        licence: "MIT".into(),
        page: String::new(),
        address: "http://127.0.0.1:1/".into(),
        builds: vec![build("first"), build("second")],
        parts: vec![],
    };
    let program = pretend::program("local_models::tests::play", "no-runtime");
    let lab =
        Lab::built(Arc::new(SystemClock), StandIn { builds: Some(builds), program: Some(program), ..stand_in(1) });
    let here = lab.data.join("llama.cpp").join("b2-first");
    std::fs::create_dir_all(&here).unwrap();
    std::fs::write(here.join("llama-server.exe"), "").unwrap();
    lab.local.install(Runs::Llama).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    let engine = lab.local.view().await["engine"].clone();
    let problem = engine["problem"].as_str().unwrap();
    assert!(problem.contains(local::server::RUNTIME) && problem.contains("The first"), "{problem}");
    assert!(here.exists(), "it is not loaded a second time after that");
}

// MLX ----------------------------------------------------------------------------------------------

const APPLE: &str = "qwen3-0.6b:mlx-4bit";

/// A Mac with this macOS, and an MLX for macOS 15 and newer whose files cannot be fetched.
fn mac(macos: u32) -> StandIn {
    let machine = move |_| Machine {
        system: "macos-aarch64".into(),
        macos,
        cards: vec![Card { maker: Maker::Apple, memory: 6 * GIB, shared: true, ..Default::default() }],
        memory: Memory { total: 16 * GIB, free: 12 * GIB },
        ..Default::default()
    };
    let mut mlx = Other::mlx().unwrap();
    mlx.program.address = "http://127.0.0.1:1/".into();
    mlx.program.builds.retain(|b| b.id == "macos-15");
    let build = &mut mlx.program.builds[0];
    build.files = vec![Packed { name: "none.whl".into(), size: 5, sha256: "0".repeat(64), ..Default::default() }];
    let program = pretend::program("local_models::tests::play", pretend::MLX);
    StandIn { machine: Some(Arc::new(machine)), other: Some((mlx, program)), ..stand_in(1) }
}

/// As if MLX had been downloaded and unpacked.
fn put_mlx(lab: &Lab) -> std::path::PathBuf {
    let version = Other::mlx().unwrap().program.version;
    let bin = lab.data.join("mlx").join(format!("{version}-macos-15")).join("python").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join(format!("python3{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
    bin
}

fn shelf(lab: &Lab, name: &str) -> std::path::PathBuf {
    lab.local.folder().join("mlx-community").join(name)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mac_runs_both_kinds_of_models() {
    let lab = Lab::built(Arc::new(SystemClock), mac(26));
    sample("Small").write(&lab.local.folder().join("maker").join("Small-Q4_K_M.gguf"));
    local::sample::mlx(&shelf(&lab, "Qwen3-0.6B-4bit"), "qwen3");
    lab.local.look().await;
    let state = async |which: &str| lab.local.view().await[which]["state"].as_str().map(String::from);
    assert_eq!((state("engine").await.as_deref(), state("other").await.as_deref()), (Some("ready"), Some("missing")));
    let e = ask(&lab, "Hello", &[APPLE]).await.0.unwrap_err();
    assert!(e.message.contains("MLX") && e.message.contains("not installed"), "it says what is missing: {e:?}");
    assert_eq!(text(ask(&lab, "Hello", &[SMALL]).await.0), "This is small:q4_k_m.", "the others do not need it");

    lab.local.install(Runs::Mlx).unwrap();
    assert!(lab.local.install(Runs::Mlx).unwrap_err().message.contains("MLX is already being installed"));
    until("the installation ends", || !lab.local.at_work()).await;
    let view = lab.local.view().await;
    assert!(view["other"]["problem"].as_str().unwrap().contains("cannot be reached"), "{}", view["other"]);
    assert_eq!((&view["engine"]["problem"], view["engine"]["state"].as_str()), (&Value::Null, Some("ready")));
    put_mlx(&lab);
    lab.local.install(Runs::Mlx).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    let there = lab.local.view().await["other"].clone();
    assert_eq!((there["state"].as_str(), &there["problem"]), (Some("ready"), &Value::Null));
    assert_eq!(there["there"]["devices"][0], "Apple M1 (5.3 GB)");

    assert_eq!(text(ask(&lab, "Hello", &[APPLE]).await.0), "This is Qwen3-0.6B-4bit.", "it is told the folder");
    let now = shown(&lab, APPLE).await;
    assert_eq!((now["runs"].as_str(), now["state"].as_str()), (Some("mlx"), Some("ready")));
    assert_eq!(now["ran"]["taken"]["card"].as_u64(), Some(1_100 * MIB));
    assert!(lab.local.log(APPLE).unwrap().contains("MLX0"));
    let routes = lab.registry.routes(crate::registry::Which::NotPaid).unwrap();
    let caps = |id: &str| routes.iter().find(|r| r.route.upstream_id == id).unwrap().route.caps.clone();
    assert_eq!((caps(APPLE).json_mode, caps(APPLE).structured_output), (Some(false), Some(false)));
    assert_eq!((caps(SMALL).json_mode, caps(APPLE).context_window), (Some(true), Some(32_768)));

    // What only llama.cpp has is not taken for a wish that is fulfilled.
    let e = lab.local.change(APPLE, Tuning { card_layers: Some(3), ..Default::default() }).unwrap_err();
    assert!(e.message.contains("MLX has no such setting"), "{e:?}");
    lab.local.change(APPLE, Tuning { context: Some(4_096), ..Default::default() }).unwrap();
    assert!(lab.local.optimize(APPLE, Goal::Balanced).unwrap_err().message.contains("settings of llama.cpp"));
    ask(&lab, "Hello", &[APPLE]).await.0.unwrap();
    assert_eq!(shown(&lab, APPLE).await["abilities"]["context"], 4_096);

    // It is there after the next start, and going it leaves llama.cpp and all models.
    let next = lab.start_again_with(mac(26));
    next.local.look().await;
    assert_eq!(next.local.view().await["other"]["state"], "ready");
    next.local.uninstall(Runs::Mlx).await.unwrap();
    assert!(!lab.data.join("mlx").read_dir().unwrap().any(|e| e.unwrap().path().is_dir()));
    let view = next.local.view().await;
    assert_eq!((view["other"]["state"].as_str(), view["engine"]["state"].as_str()), (Some("missing"), Some("ready")));
    assert_eq!(view["models"].as_array().unwrap().len(), 2);
}

/// A Mac with 7 GB called a model of 0.3 GB too large, because a conversation of the usual length would need 3.5 GB.
#[tokio::test(flavor = "multi_thread")]
async fn on_a_small_mac_a_conversation_with_mlx_remembers_less() {
    let free = Arc::new(AtomicU64::new(3_600 * MIB));
    let now = free.clone();
    let machine = move |_| Machine {
        system: "macos-aarch64".into(),
        macos: 26,
        cards: vec![Card { maker: Maker::Apple, memory: 4_778 * MIB, shared: true, ..Default::default() }],
        memory: Memory { total: 7 * GIB, free: now.load(Ordering::Relaxed) },
        ..Default::default()
    };
    let lab = Lab::built(Arc::new(SystemClock), StandIn { machine: Some(Arc::new(machine)), ..mac(26) });
    let folder = shelf(&lab, "Qwen3-0.6B-4bit");
    local::sample::mlx(&folder, "qwen3");
    let about = json!({
        "model_type": "qwen3", "hidden_size": 1_024, "head_dim": 128, "num_hidden_layers": 28, "num_attention_heads": 16,
        "num_key_value_heads": 8, "max_position_embeddings": 40_960, "quantization": { "group_size": 64, "bits": 4 }
    });
    std::fs::write(folder.join("config.json"), about.to_string()).unwrap();
    put_mlx(&lab);
    lab.local.install(Runs::Mlx).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    lab.local.look().await;
    let window = || {
        let routes = lab.registry.routes(crate::registry::Which::NotPaid).unwrap();
        routes.iter().find(|r| r.route.upstream_id == APPLE).unwrap().route.caps.context_window
    };
    let seen = async || {
        let m = shown(&lab, APPLE).await;
        (m["context"].as_u64().unwrap(), m["fit"].as_str().unwrap().to_string())
    };
    assert_eq!(seen().await, (16_384, "card".into()));
    ask(&lab, "Hello", &[APPLE]).await.0.unwrap();
    assert_eq!((shown(&lab, APPLE).await["abilities"]["context"].as_u64(), window()), (Some(16_384), Some(16_384)));

    // Other programs have taken a lot since then.
    lab.local.stop(APPLE);
    until("it has left", || lab.local.state().leaving.is_empty()).await;
    free.store(2_200 * MIB, Ordering::Relaxed);
    ask(&lab, "Hello", &[APPLE]).await.0.unwrap();
    assert_eq!((seen().await.0, window()), (8_192, Some(8_192)));
    lab.local.stop(APPLE);
    until("it has left", || lab.local.state().leaving.is_empty()).await;
    assert_eq!(seen().await.0, 16_384, "the next start can have more room");

    // What the user has chosen stays, and it is said when that has no room.
    lab.local.change(APPLE, Tuning { context: Some(32_768), ..Default::default() }).unwrap();
    assert_eq!(seen().await.0, 32_768);
    let e = ask(&lab, "Hello", &[APPLE]).await.0.unwrap_err();
    assert!(e.message.contains("not enough free memory"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_for_mlx_comes_from_hugging_face() {
    let folder = local::sample::folder();
    local::sample::mlx(&folder, "qwen3");
    let names = ["config.json", "model.safetensors", "tokenizer.json", "tokenizer_config.json"];
    let files = names.map(|n| (n, std::fs::read(folder.join(n)).unwrap())).to_vec();
    std::fs::remove_dir_all(folder).unwrap();
    let repo = "mlx-community/Qwen3-0.6B-4bit";
    let about = json!({ "id": repo, "sha": "0123456789abcdef", "gated": false, "tags": ["mlx"], "config": { "model_type": "qwen3" } });
    let faces = Faces::of(about, files).await;
    let lab = Lab::built(Arc::new(SystemClock), StandIn { home: Some(faces.address.clone()), ..mac(26) });
    put_mlx(&lab);
    lab.local.install(Runs::Mlx).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    let page = lab.local.page_of(repo).await.unwrap();
    assert_eq!(
        (page["runs"].as_str(), page["variants"][0]["label"].as_str()),
        (Some("mlx"), Some("MLX 4bit")),
        "{page}"
    );
    let wish = |files: &[&str]| Wish { repo: repo.into(), files: files.iter().map(|f| f.to_string()).collect() };
    let e = lab.local.order(&wish(&["model.safetensors"])).await.unwrap_err();
    assert!(e.message.contains("not on the page"), "a part of it is no model: {e:?}");
    let d = lab.local.order(&wish(&names)).await.unwrap();
    assert_eq!(d.name, "Qwen3-0.6B MLX 4bit");
    assert_eq!(d.files.last().unwrap().file.path, "model.safetensors", "the weights come last");
    until("it is here", || lab.local.is_ready() && !lab.local.at_work()).await;
    assert!(shelf(&lab, "Qwen3-0.6B-4bit").join("config.json").is_file());
    assert!(lab.local.order(&wish(&names)).await.unwrap_err().message.contains("already here"));
    assert_eq!(text(ask(&lab, "Hello", &[APPLE]).await.0), "This is Qwen3-0.6B-4bit.");
    lab.local.delete(APPLE).await.unwrap();
    assert!(!lab.local.folder().join("mlx-community").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn where_mlx_cannot_be() {
    // An older macOS could be brought up to date.
    let lab = Lab::built(Arc::new(SystemClock), mac(14));
    lab.local.look().await;
    let mlx = lab.local.view().await["other"].clone();
    assert!(mlx["lacks"].as_str().unwrap().contains("macOS 15 or newer"), "{mlx}");
    assert_eq!(mlx["choices"], json!([]));
    lab.local.install(Runs::Mlx).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    assert!(lab.local.view().await["other"]["problem"].as_str().unwrap().contains("macOS 15 or newer"));

    // Another computer never can, and does not count models for it as its own.
    let lab = lab_on(&["Small"], stand_in(1)).await;
    local::sample::mlx(&shelf(&lab, "Qwen3-0.6B-4bit"), "qwen3");
    lab.local.look().await;
    let view = lab.local.view().await;
    assert_eq!((&view["other"], view["models"].as_array().unwrap().len()), (&Value::Null, 1));
    for e in [lab.local.install(Runs::Mlx).unwrap_err(), lab.local.search("x", Runs::Mlx).await.unwrap_err()] {
        assert!(e.message.contains("only runs on Macs"), "{e:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_mlx_cannot_run_says_why() {
    let lab = Lab::built(Arc::new(SystemClock), mac(26));
    put_mlx(&lab);
    lab.local.install(Runs::Mlx).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    for name in ["Damaged-4bit", "No-Memory-4bit", "Too-New-4bit"] {
        local::sample::mlx(&shelf(&lab, name), "qwen3");
    }
    local::sample::mlx(&shelf(&lab, "Later-4bit"), "tomorrow");
    lab.local.look().await;
    for (id, words) in [
        ("damaged:mlx-4bit", "damaged or not complete"),
        ("no-memory:mlx-4bit", "not enough memory"),
        ("too-new:mlx-4bit", "newer than the MLX"),
        ("later:mlx-4bit", "does not know this kind of model (tomorrow)"),
    ] {
        let e = ask(&lab, "Hello", &[id]).await.0.unwrap_err();
        assert!(e.message.contains(words), "{id}: {e:?}");
        assert!(shown(&lab, id).await["problem"].as_str().unwrap().contains(words), "{id}");
    }
}

// OpenVINO -----------------------------------------------------------------------------------------

const INTEL: &str = "qwen3-0.6b:openvino-int4";

/// A PC with a processor by Intel that has graphics in it, and beside it a card by another maker that a game is using.
fn intel() -> StandIn {
    let machine = move |_| Machine {
        system: "windows-x86_64".into(),
        cards: vec![Card { maker: Maker::Nvidia, memory: 12 * GIB, free: Some(GIB), ..Default::default() }],
        built_in: vec![Card { name: "UHD Graphics".into(), maker: Maker::Intel, ..Default::default() }],
        memory: Memory { total: 16 * GIB, free: 9 * GIB },
        ..Default::default()
    };
    let mut other = Other::openvino().unwrap();
    other.program.address = "http://127.0.0.1:1/".into();
    let program = pretend::program("local_models::tests::play", pretend::OPENVINO);
    StandIn { machine: Some(Arc::new(machine)), other: Some((other, program)), ..stand_in(1) }
}

/// With these models, and as if OpenVINO had been downloaded and unpacked.
async fn on_intel(names: &[&str]) -> Lab {
    let lab = Lab::built(Arc::new(SystemClock), intel());
    for name in names {
        local::sample::openvino(&lab.local.folder().join("OpenVINO").join(name), "qwen3", false);
    }
    let version = Other::openvino().unwrap().program.version;
    let home = lab.data.join("openvino").join(format!("{version}-windows")).join("ovms");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join(format!("ovms{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
    lab.local.install(Runs::OpenVino).unwrap();
    until("the installation ends", || !lab.local.at_work()).await;
    lab.local.look().await;
    lab
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_with_a_chip_by_intel_runs_models_for_openvino() {
    let lab = on_intel(&["Qwen3-0.6B-int4-ov"]).await;
    let there = lab.local.view().await["other"].clone();
    assert_eq!((there["runs"].as_str(), there["state"].as_str()), (Some("openvino"), Some("ready")), "{there}");
    assert_eq!(there["there"]["devices"], json!(["UHD Graphics"]), "what it will work on");
    let before = shown(&lab, INTEL).await;
    assert_eq!((before["fit"].as_str(), before["context"].as_u64()), (Some("ram"), Some(32_768)), "{before}");
    assert_eq!(text(ask(&lab, "Hello", &[INTEL]).await.0), "This is qwen3-0.6b:openvino-int4.");
    let now = shown(&lab, INTEL).await;
    assert_eq!((now["runs"].as_str(), now["state"].as_str()), (Some("openvino"), Some("ready")));
    // It says nothing about its models itself, so this comes from the files.
    let able = &now["abilities"];
    assert_eq!((able["tools"].as_bool(), able["context"].as_u64()), (Some(true), Some(32_768)), "{able}");
    assert_eq!(able["build"], "OpenVINO 2026.5.1");
    let routes = lab.registry.routes(crate::registry::Which::NotPaid).unwrap();
    let caps = &routes.iter().find(|r| r.route.upstream_id == INTEL).unwrap().route.caps;
    assert_eq!((caps.json_mode, caps.structured_output, caps.tools), (Some(false), Some(true), Some(true)));
    assert_eq!(caps.context_window, Some(32_768));

    let e = lab.local.change(INTEL, Tuning { card_layers: Some(3), ..Default::default() }).unwrap_err();
    assert!(e.message.contains("OpenVINO has no such setting"), "{e:?}");
    lab.local.change(INTEL, Tuning { context: Some(4_096), card_layers: Some(0), ..Default::default() }).unwrap();
    assert!(lab.local.optimize(INTEL, Goal::Balanced).unwrap_err().message.contains("finds its own"));
    ask(&lab, "Hello", &[INTEL]).await.0.unwrap();
    assert_eq!(shown(&lab, INTEL).await["abilities"]["context"], 4_096);

    let e = lab.local.search("x", Runs::Mlx).await.unwrap_err();
    assert!(e.message.contains("only runs on Macs"), "{e:?}");
    lab.local.uninstall(Runs::OpenVino).await.unwrap();
    assert_eq!(lab.local.view().await["other"]["state"], "missing");
    assert!(ask(&lab, "Hello", &[INTEL]).await.0.unwrap_err().message.contains("OpenVINO, the program that runs this"));

    let lab = lab_on(&["Small"], stand_in(1)).await;
    assert!(lab.local.install(Runs::OpenVino).unwrap_err().message.contains("processor or graphics by Intel"));
}

/// The driver of a graphics part can be too old, or lack what a model needs.
#[tokio::test(flavor = "multi_thread")]
async fn without_the_graphics_part_the_processor_works_alone() {
    let lab = on_intel(&["No-Graphics-int4-ov"]).await;
    let id = "no-graphics:openvino-int4";
    ask(&lab, "Hello", &[id]).await.0.unwrap();
    let alone = || lab.local.state().plain.contains(id);
    assert!(alone(), "the next start does not try it again");
    assert_eq!(lab.local.loaded(id).unwrap().settings.card_layers, Some(0));
    let now = shown(&lab, id).await;
    assert_eq!((&now["problem"], &now["tuning"]["card_layers"]), (&Value::Null, &Value::Null), "nobody chose that");
    lab.local.change(id, Tuning { context: Some(4_096), ..Default::default() }).unwrap();
    assert!(!alone(), "with other settings it may work");
}

// Optimize -----------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn optimize_keeps_what_helps_here() {
    let lab = lab(&["Small"], 1).await;
    ask(&lab, "Hello", &[SMALL]).await.0.unwrap();
    lab.local.optimize(SMALL, Goal::Balanced).unwrap();
    assert!(lab.registry.home(THIS_PC).busy.is_some_and(|b| b.contains("Small Q4_K_M")));
    assert!(lab.local.optimize(SMALL, Goal::Balanced).unwrap_err().message.contains("Optimize"));
    assert!(ask(&lab, "Hello", &[SMALL]).await.0.unwrap_err().message.contains("Optimize"));
    until("Optimize is done", || !lab.local.at_work()).await;
    let kept = lab.local.kept(&lab.local.model(SMALL).unwrap());
    let out = kept.outcome.clone().unwrap_or_else(|| panic!("{:?}", lab.local.state().problems));
    let speeds = |t: &local::tune::Trial| (t.speed.reading.round(), t.speed.writing.round());
    assert_eq!((speeds(&out.before), speeds(&out.after)), ((1_000.0, 40.0), (2_000.0, 60.0)), "{out:?}");
    assert_eq!((kept.tuning.micro_batch, kept.tuning.context), (Some(1_024), Some(65_536)));
    assert_eq!(kept.tuning, out.after.tuning);
    let now = shown(&lab, SMALL).await;
    assert_eq!(
        (now["tuned_here"].as_bool(), now["state"].as_str(), now["context"].as_u64()),
        (Some(true), Some("off"), Some(65_536))
    );
    assert!(lab.registry.home(THIS_PC).busy.is_none());
    assert_eq!(text(ask(&lab, "Hello", &[SMALL]).await.0), "This is small:q4_k_m.");
    assert_eq!(shown(&lab, SMALL).await["abilities"]["context"], 65_536);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_optimize_changes_nothing() {
    let lab = lab(&["Small", "no-memory"], 1).await;
    lab.local.optimize(SMALL, Goal::Fastest).unwrap();
    until("one try is done", || lab.local.state().optimizing.as_ref().is_none_or(|o| !o.tried.is_empty())).await;
    lab.local.stop_optimizing();
    until("it stops", || !lab.local.at_work()).await;
    assert_eq!(lab.local.kept(&lab.local.model(SMALL).unwrap()).tuning, Tuning::default());
    assert_eq!(shown(&lab, SMALL).await["problem"], Value::Null);
    assert_eq!(text(ask(&lab, "Hello", &[SMALL]).await.0), "This is small:q4_k_m.");

    let id = "no-memory:q4_k_m";
    lab.local.optimize(id, Goal::Fastest).unwrap();
    until("it gives up", || !lab.local.at_work()).await;
    assert!(shown(&lab, id).await["problem"].as_str().unwrap().contains("not enough memory"));
}

#[test]
fn how_long_a_model_should_think() {
    let words = |known: &[&str]| levels(&known.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    assert_eq!(words(&[]), ["none", "high"]);
    assert_eq!(words(&["Low", "medium", "high"]), ["low", "medium", "high"]);
    assert_eq!(words(&["medium", "high"]), ["none", "medium", "high"]);
}
