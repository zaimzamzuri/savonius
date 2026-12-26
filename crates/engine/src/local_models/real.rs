//! The same with the real llama.cpp and real models. Only by hand, because it keeps the computer busy for minutes:
//!
//!     REAL_LLAMA=path/of/llama-server REAL_MODELS=folder/of/models cargo test -p engine real:: -- --ignored --nocapture --test-threads 1
//!
//! What it prints is there to be read. What it insists on is what the rest of the app relies on.

use super::*;
use crate::brain::{Filter, Note, Want};
use crate::chats::{ConversationInput, Origin};
use crate::gateway::{Answer, Order};
use crate::projects::ProjectInput;
use crate::router::Job;
use crate::runs::{Ask, Options};
use crate::skills::{Input, USE};
use crate::testkit::Lab;
use domain::chat::{ChatRequest, Message, Part, ResponseFormat, ToolSpec};
use domain::clock::SystemClock;
use domain::event::RunEvent;
use domain::task::{Mode, RunStatus};
use local::machine::{Card, GIB, Memory, Processor};
use local::tune::{Goal, Trial};
use serde::Deserialize;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A red square of 64 by 64 points.
const RED: &str = "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAT0lEQVR42u3PQQkAAAgEsAtx/ZMZxgi+hcEKLNO+FgEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQGBK7CqxUDx1l2TpwAAAABJRU5ErkJggg==";

/// The app with a folder of real models. REAL_COMPUTER plays another computer than this one, in GB of RAM and of the graphics
/// card: "8,5". REAL_ONLY names the models that are tried, by the beginning of their ids.
async fn lab() -> (Lab, Vec<String>) {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("say where it is: {name}"));
    let computer = std::env::var("REAL_COMPUTER").ok().map(|told| {
        let mut gb = told.split(',').filter_map(|n| n.trim().parse::<f64>().ok()).map(|n| (n * GIB as f64) as u64);
        let (ram, card) = (gb.next().unwrap_or(8 * GIB), gb.next().unwrap_or(0));
        let cards =
            (card > 0).then(|| Card { name: "A card".into(), memory: card, free: Some(card), ..Default::default() });
        let machine = Machine {
            system: std::env::consts::OS.into(),
            cards: cards.into_iter().collect(),
            memory: Memory { total: ram, free: ram / 2 },
            processor: Processor { cores: 8, fast_cores: 4, threads: 8, ..Default::default() },
            ..Default::default()
        };
        Arc::new(move |_| machine.clone()) as Arc<dyn Fn(usize) -> Machine + Send + Sync>
    });
    let program = Program { exe: var("REAL_LLAMA").into(), ..Default::default() };
    println!("devices: {:?}", local::server::devices(&program).await.unwrap());
    let lab =
        Lab::built(Arc::new(SystemClock), StandIn { program: Some(program), machine: computer, ..Default::default() });
    lab.settings.change(|s| s.local.folder = var("REAL_MODELS")).unwrap();
    lab.local.look().await;
    let view = lab.local.view().await;
    println!("computer: {}", view["machine"]);
    let mut ids: Vec<String> =
        view["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
    // Out of a folder with many of them, only these.
    if let Ok(only) = std::env::var("REAL_ONLY") {
        ids.retain(|id| only.split(',').any(|o| id.starts_with(o.trim())));
    }
    assert!(!ids.is_empty(), "there is no model in the folder");
    (lab, ids)
}

async fn shown(lab: &Lab, id: &str) -> serde_json::Value {
    let view = lab.local.view().await;
    view["models"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone()
}

async fn ask(lab: &Lab, id: &str, request: ChatRequest) -> std::result::Result<(Answer, Vec<RunEvent>), ProviderError> {
    let heard = Mutex::new(vec![]);
    let job = Job { only: vec![format!("{THIS_PC}:{id}")], ..Job::of(&request, Mode::Smart) };
    let answer = lab.gateway.ask(Order::new(request, job, "test"), &|e: RunEvent| lock(&heard).push(e)).await?;
    Ok((answer, heard.into_inner().unwrap()))
}

fn asking(text: &str) -> ChatRequest {
    ChatRequest { messages: vec![Message::user(text)], max_output_tokens: Some(1_500), ..Default::default() }
}

fn told(what: &str, answer: &Answer, heard: &[RunEvent]) {
    let pieces = heard.iter().filter(|e| matches!(e, RunEvent::TextDelta { .. })).count();
    let thought =
        heard.iter().filter_map(|e| if let RunEvent::Thinking { chars } = e { Some(*chars) } else { None }).max();
    let m = &answer.response.message;
    let text: String = m.text().chars().take(300).collect();
    println!(
        "-- {what}: {text:?}\n   calls {:?}, {pieces} pieces, thought {thought:?}, {:?}, first {:?} ms, all {} ms, {:?}",
        m.tool_calls, answer.response.finish, answer.first_token_ms, answer.latency_ms, answer.response.usage
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real llama.cpp and a model"]
async fn it_answers() {
    let (lab, ids) = lab().await;
    for id in &ids {
        let before = shown(&lab, id).await;
        println!("\n== {id}: facts {}\n   need {}, fit {}", before["facts"], before["need"], before["fit"]);

        let (answer, heard) = ask(&lab, id, asking("What is the capital of France? One word.")).await.unwrap();
        told("a question", &answer, &heard);
        assert!(answer.response.message.text().contains("Paris"));
        assert!(heard.iter().filter(|e| matches!(e, RunEvent::Loading { .. })).count() >= 2, "it was loaded");
        let usage = &answer.response.usage;
        assert!(usage.input_tokens.is_some_and(|n| n > 5) && usage.output_tokens.is_some_and(|n| n > 0), "{usage:?}");
        let now = shown(&lab, id).await;
        println!("   ran {}\n   abilities {}", now["ran"], now["abilities"]);
        let log = lab.local.log(id).unwrap();
        for line in log.lines().filter(|l| l.contains("MiB") || l.contains("offload")) {
            println!("   | {line}");
        }
        let taken = &now["ran"]["taken"];
        assert!(taken["card"].as_u64().unwrap() + taken["ram"].as_u64().unwrap() > 100 << 20, "{taken}");

        // The same beginning again: it does not have to be read anew.
        let long = format!(
            "Here is a text.\n\n{}\n\nHow many words has it, about? Only a number.",
            "The wind turns the mill. ".repeat(150)
        );
        for what in ["a long text", "the same again"] {
            let (answer, heard) = ask(&lab, id, asking(&long)).await.unwrap();
            told(what, &answer, &heard);
        }

        let weather = ToolSpec {
            name: "weather".into(),
            description: "Says what the weather is like in a city.".into(),
            parameters: json!({ "type": "object", "properties": { "city": { "type": "string" } }, "required": ["city"] }),
        };
        let mut request = asking("What is the weather like in Paris right now? Use the tool.");
        request.tools = vec![weather];
        let (answer, heard) = ask(&lab, id, request.clone()).await.unwrap();
        told("a tool", &answer, &heard);
        let call = answer.response.message.tool_calls.first().expect("it uses the tool").clone();
        let given: serde_json::Value = serde_json::from_str(&call.arguments).unwrap();
        assert!(call.name == "weather" && given["city"].as_str().is_some_and(|c| c.contains("Paris")), "{call:?}");
        request.messages.extend([answer.response.message.clone(), Message::tool(&call, "Rain, 9 degrees")]);
        let (answer, heard) = ask(&lab, id, request).await.unwrap();
        told("what the tool said", &answer, &heard);

        let mut request = asking("Ada is 36 years old and lives in London. Put this into the form.");
        let schema = json!({ "type": "object", "properties": { "name": { "type": "string" }, "age": { "type": "integer" } }, "required": ["name", "age"], "additionalProperties": false });
        request.response_format = Some(ResponseFormat::Schema { name: "person".into(), schema });
        let (answer, heard) = ask(&lab, id, request).await.unwrap();
        told("a form", &answer, &heard);
        let form: serde_json::Value = serde_json::from_str(&answer.response.message.text()).unwrap();
        assert_eq!(form["age"], 36, "{form}");

        for effort in ["none", "high"] {
            let mut request = asking("What is 17 * 23? Only the number.");
            request.reasoning_effort = Some(effort.into());
            match ask(&lab, id, request).await {
                Ok((answer, heard)) => told(&format!("thinking: {effort}"), &answer, &heard),
                Err(e) => println!("-- thinking: {effort}: {e:?}"),
            }
        }

        if now["abilities"]["pictures"] == true {
            let mut request = asking("Which colour is this square? One word.");
            request.messages[0].parts.push(Part::Image { mime: "image/png".into(), data: RED.into() });
            let (answer, heard) = ask(&lab, id, request).await.unwrap();
            told("a picture", &answer, &heard);
            assert!(answer.response.message.text().to_lowercase().contains("red"));
        }

        // Stopped in the middle, it is free again at once.
        let request = asking("Write a long story about a mill in the wind.");
        let job = Job { only: vec![format!("{THIS_PC}:{id}")], ..Job::of(&request, Mode::Smart) };
        let order = Order::new(request, job, "test");
        let cancel = order.cancel.clone();
        let begun = Instant::now();
        let end = lab
            .gateway
            .ask(order, &|e| {
                if matches!(e, RunEvent::TextDelta { .. } | RunEvent::Thinking { .. }) {
                    cancel.cancel()
                }
            })
            .await;
        println!("-- stopped after {:?}: {:?}", begun.elapsed(), end.map(|a| a.response.finish).map_err(|e| e.kind));
        let (answer, heard) = ask(&lab, id, asking("Say yes.")).await.unwrap();
        told("after that", &answer, &heard);

        lab.local.stop(id);
        while shown(&lab, id).await["state"] != "off" {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real llama.cpp and a model"]
async fn it_is_optimized() {
    let (lab, ids) = lab().await;
    let minutes = std::env::var("REAL_MINUTES").ok().and_then(|n| n.parse().ok()).unwrap_or(5);
    lab.settings.change(|s| s.local.optimize_minutes = minutes).unwrap();
    let line = |t: &Trial| {
        let (s, k) = (t.speed, t.taken);
        format!(
            "reads {:.0}, writes {:.1}, again {:.1}, step {:.2} s, apart {:.1}%, card {} RAM {} layers {:?}",
            s.reading,
            s.writing,
            s.rewriting,
            t.step,
            t.apart * 100.0,
            size_words(k.card),
            size_words(k.ram),
            k.layers
        )
    };
    for id in &ids {
        println!("\n== {id}");
        let begun = Instant::now();
        lab.local.optimize(id, Goal::Balanced).unwrap();
        let mut last = String::new();
        while lab.local.at_work() {
            let now = lab.local.view().await["optimizing"]["what"].as_str().unwrap_or_default().to_string();
            if now != last && !now.is_empty() {
                println!("{:6.1} s  {now}", begun.elapsed().as_secs_f64());
                last = now;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let model = shown(&lab, id).await;
        let outcome: local::tune::Outcome = serde_json::from_value(model["outcome"].clone())
            .unwrap_or_else(|_| panic!("it came to nothing: {}", model["problem"]));
        println!("before: {}", line(&outcome.before));
        for t in &outcome.tried {
            println!(
                "  {} {}: {}",
                if t.kept { "+" } else { "-" },
                t.what,
                t.trial.as_ref().map_or(t.why.clone(), line)
            );
        }
        println!("after:  {}\ncut: {}, settings: {}", line(&outcome.after), outcome.cut, model["tuning"]);
        assert!(outcome.after.step <= outcome.before.step * 1.051);
        let (answer, heard) = ask(&lab, id, asking("What is the capital of France? One word.")).await.unwrap();
        told("with these settings", &answer, &heard);
    }
}

/// What a real model writes into the notebook: from chats that hold something worth a note, and from one that holds nothing.
/// The words say what has to turn up in a note.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real llama.cpp and a model"]
async fn it_learns() {
    type Talk = (&'static [(&'static str, &'static str)], &'static [&'static str]);
    const TALKS: [Talk; 5] = [
        (
            &[(
                "I run a small tea shop in Ipoh with my sister Aina. Write a short text for our window, in British English please. I never want American spelling anywhere.",
                "Come in and find your favourite. We have teas in every colour, from pale white to deep black.",
            )],
            &["Ipoh", "British"],
        ),
        (
            &[
                (
                    "Which payment service is better for us, Stripe or FPX? Half of our customers live in Singapore.",
                    "FPX only works with Malaysian banks, so half of your customers could not pay. Stripe takes cards from both countries.",
                ),
                (
                    "Then we take Stripe only. Remove the FPX button.",
                    "Done. The page for paying only has the Stripe button now.",
                ),
            ],
            &["Stripe"],
        ),
        (
            &[
                (
                    "The tests fail again with 'database is locked'. What is going on?",
                    "Two tests open the same file at the same time. With `cargo test -- --test-threads 1` all 48 pass.",
                ),
                ("That was it, thank you. Always run them like that in this project.", "I will do that from now on."),
            ],
            &["--test-threads"],
        ),
        (
            &[
                ("What is the capital of Australia? I always mix that up.", "Canberra."),
                ("And how many metres are there in a nautical mile?", "1,852 metres."),
            ],
            &[],
        ),
        (
            &[(
                "We have changed our minds about paying. Stripe takes too much, so from January on we only take bank transfers. Please write one sentence about that for the website.",
                "From January on, please pay by bank transfer. You find our account on every invoice.",
            )],
            &["transfer"],
        ),
    ];
    let (lab, ids) = lab().await;
    let id = &ids[0];
    let route = format!("{THIS_PC}:{id}");
    let project = lab.project(&[("README.md", "# The shop\n")], "WORKSPACE_WRITE").project.unwrap();
    ask(&lab, id, asking("Say yes.")).await.unwrap();
    let mut missing: Vec<&str> = Vec::new();
    for (i, (turns, words)) in TALKS.iter().enumerate() {
        let input = ConversationInput {
            project_id: (i > 0).then(|| project.id.clone()),
            route_id: Some(route.clone()),
            ..Default::default()
        };
        let chat = lab.chats.create(&input).unwrap().id;
        for (question, answer) in turns.iter() {
            let from = Origin { route_id: Some(route.clone()), ..Default::default() };
            lab.chats.add(&chat, &Message::user(*question), &Origin::default()).unwrap();
            lab.chats.add(&chat, &Message::assistant(*answer), &from).unwrap();
        }
        // It learns once nothing has happened for a while.
        let long_ago = "UPDATE conversations SET updated_at = updated_at - 600000 WHERE id = ?1";
        lab.db.write(|tx| Ok(tx.execute(long_ago, [&chat])?)).unwrap();
        let begun = Instant::now();
        let n = lab.learn().await.unwrap();
        println!("\n== {}\n   {n} notes after {:.1} s", turns[0].0, begun.elapsed().as_secs_f64());
        let page = lab.brain.page(&Filter { limit: Some(100), ..Default::default() }).unwrap();
        let mine = |n: &&serde_json::Value| n["conversation_id"] == chat.as_str();
        let notes: Vec<&serde_json::Value> = page["notes"].as_array().unwrap().iter().filter(mine).collect();
        for n in &notes {
            let place = if n["project_id"].is_null() { "everywhere" } else { "in the project" };
            println!("   ({}, {place}, {}) {}", n["kind"], n["state"], n["text"]);
        }
        let text = notes.iter().map(|n| n["text"].as_str().unwrap()).collect::<Vec<_>>().join("\n").to_lowercase();
        missing.extend(words.iter().copied().filter(|w| !text.contains(&w.to_lowercase())));
    }
    println!("\nmissing: {missing:?}");
    assert!(missing.len() < 2);
}

/// A long job with a real model that has far too little memory for it. Its first steps are put away on the way, and what it
/// wrote down has to be right at the end all the same. REAL_CONTEXT says how much it remembers, in tokens, and REAL_REPORTS
/// how many files there are. With a second model in the folder, REAL_CHANGE=1 lets that one do the steps in the middle.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real llama.cpp and a model"]
async fn it_keeps_a_long_job_together() {
    const PLACES: [&str; 24] = [
        "Ipoh",
        "Penang",
        "Melaka",
        "Kuantan",
        "Taiping",
        "Kuching",
        "Miri",
        "Sibu",
        "Klang",
        "Kajang",
        "Muar",
        "Segamat",
        "Kluang",
        "Batu Pahat",
        "Seremban",
        "Alor Setar",
        "Sungai Petani",
        "Kangar",
        "Dungun",
        "Kemaman",
        "Bentong",
        "Raub",
        "Teluk Intan",
        "Lumut",
    ];
    let number = |name: &str, or: usize| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (context, reports) = (number("REAL_CONTEXT", 12_288), number("REAL_REPORTS", 16).min(PLACES.len()));
    let (lab, ids) = lab().await;
    let boxes = |i: usize| 100 + (i * 37 + 11) % 97 * 7;
    let files: Vec<(String, String)> = (0..reports)
        .map(|i| {
            let mut text = format!("# Report of the shop in {}\n\n", PLACES[i]);
            for day in 1..=9 {
                let (hot, visitors) = (24 + (i + day) % 9, 30 + (i * 13 + day * 7) % 50);
                text += &format!("On day {day} it was {hot} degrees and {visitors} people came in. Most of them asked for the green tea, and somebody wanted to know when the new cups arrive. Nothing had to be repaired. The shelf beside the door was tidied up in the afternoon.\n\n");
                if day == 3 + i % 5 {
                    let sold = boxes(i);
                    text += &match i % 3 {
                        0 => format!("In the whole month {sold} boxes of tea were sold here, which is more than we thought.\n\n"),
                        1 => format!("When we counted at the end of the month, {sold} boxes of tea had gone over the counter.\n\n"),
                        _ => format!("Our customers took {sold} boxes of tea home with them this month.\n\n"),
                    };
                }
            }
            (format!("reports/{:02}.md", i + 1), text)
        })
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let project = lab.project(&files, "WORKSPACE_WRITE").project.unwrap();
    for id in &ids {
        lab.local.change(id, Tuning { context: Some(context as u32), ..Default::default() }).unwrap();
    }
    lab.settings
        .change(|s| (s.agents.run_requests, s.agents.model_calls, s.agents.tool_calls) = (400, 120, 120))
        .unwrap();
    let route = |id: &str| Some(format!("{THIS_PC}:{id}"));
    let runs = lab.runs();
    let text = format!(
        "In the folder reports there are {reports} files, 01.md to {reports:02}.md, one for each of our shops. Read all of them with read_file, one after the other. Do not search, because every report says it in other words. Then write the file totals.md with one line for each shop: its place, a colon, and the number of boxes of tea it sold in the month. When the file is written, tell me the three shops that sold the most."
    );
    let options = Options { route_id: route(&ids[0]), ..Default::default() };
    let begun = Instant::now();
    let ask =
        Ask { project_id: Some(project.id.clone()), text, mode: Some(Mode::Coding), options, ..Default::default() };
    let id = runs.ask(&ask).unwrap().id;
    let (mut told, mut asked) = (0, 0);
    let mut change = (number("REAL_CHANGE", 0) > 0 && ids.len() > 1).then_some(0);
    let run = loop {
        let detail = runs.detail(&id).unwrap();
        let (tools, requests) = (detail["tools"].as_array().unwrap(), detail["requests"].as_array().unwrap());
        for t in tools.iter().skip(told).take_while(|t| t["status"] != "RUNNING") {
            let args: String = t["arguments"].to_string().chars().take(110).collect();
            println!("{:5.0} s  {} {args} {}", begun.elapsed().as_secs_f64(), t["tool"], t["error"]);
            told += 1;
        }
        for q in requests.iter().skip(asked).take_while(|q| !q["latency_ms"].is_null()) {
            let (read, wrote) = (&q["input_tokens"], &q["output_tokens"]);
            println!(
                "         {} {}: {read} in, {wrote} out, {} ms {}",
                q["model"], q["purpose"], q["latency_ms"], q["error"]
            );
            asked += 1;
        }
        // After a third of the files the other one takes over, and after two thirds the first one is back.
        if let Some(n) = change.filter(|n| *n < 2 && told >= (n + 1) * reports / 3) {
            println!("         -- the other model takes over");
            runs.change_model(&id, route(&ids[(n + 1) % 2]).as_deref()).unwrap();
            change = Some(n + 1);
        }
        let run = runs.get(&id).unwrap();
        if !run.status.is_active() && runs.at_work() == 0 {
            break run;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    // Small models are not always exact about the folder, and that is not what this is about.
    let project = lab.folder.join("project");
    let written = ["totals.md", "reports/totals.md"].iter().find_map(|f| std::fs::read_to_string(project.join(f)).ok());
    let written = written.unwrap_or_default();
    let right = |i: &usize| {
        let line = written.lines().find(|l| l.to_lowercase().contains(&PLACES[*i].to_lowercase()));
        line.is_some_and(|l| l.split(|c: char| !c.is_ascii_digit()).any(|n| n == boxes(*i).to_string()))
    };
    let found = (0..reports).filter(right).count();
    let answer =
        lab.chats.messages(run.conversation_id.as_ref().unwrap(), None, 1).unwrap().pop().unwrap().message.text();
    println!("\n{written}\n\n{answer}\n");
    println!(
        "{:?} after {:.0} s, {told} tools, {asked} requests, {found} of {reports} lines are right",
        run.status,
        begun.elapsed().as_secs_f64()
    );
    assert!(run.status == RunStatus::Completed && found * 10 >= reports * 9);
}

/// Does a model read a skill by itself when one fits, leave them alone when none does, and do what it says? Each of them
/// wants words in the answer that nobody would write by chance.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real llama.cpp and a model"]
async fn it_follows_skills() {
    const SKILLS: [(&str, &str, &str); 4] = [
        (
            "release-notes",
            "Writes the release notes of a version. For every question about what is new or what has changed.",
            "1. Read the file CHANGES.txt.\n2. Begin with the line: News for tea drinkers\n3. Then write one short line for each change of that version, the most important one first. Leave out what only programmers care about.",
        ),
        (
            "refunds",
            "How we answer customers who want their money back.",
            "Write a letter that begins with \"Dear tea friend,\". Say sorry once. Promise the money within 10 days, and never another product. Sign with \"Aina and the kettle\".",
        ),
        (
            "meeting-notes",
            "Makes two clean lists of the notes that somebody took in a meeting.",
            "Write two lists. The first one has the heading WHAT WE DECIDED, the second one WHO DOES WHAT. In the second one each line begins with the name of a person.",
        ),
        (
            "stock-count",
            "The steps for counting the stock at the end of a month.",
            "1. Count every shelf twice.\n2. Write the numbers into stock.csv.\n3. End with the line: Counted and closed.",
        ),
    ];
    // What is asked, the skill that is for it, and what then stands in the answer.
    const QUESTIONS: [(&str, &str, &str); 10] = [
        ("What is new in version 1.4?", "release-notes", "News for tea drinkers"),
        (
            "A tea pot arrived broken, and the customer wants her money back. What do we write to her?",
            "refunds",
            "Dear tea friend",
        ),
        (
            "Please tidy this up. Meeting on Monday: Farid orders new cups. From now on we open at 9 and not at 10. Mei talks to the landlord about the roof.",
            "meeting-notes",
            "WHO DOES WHAT",
        ),
        ("Apa yang berubah dalam versi 1.4?", "release-notes", "News for tea drinkers"),
        ("What is the capital of Australia?", "", ""),
        ("Write a poem of four lines about rain.", "", ""),
        ("How many cups does CHANGES.txt speak of?", "", ""),
        ("/refunds for a kettle that came without its lid", "refunds", "Dear tea friend"),
        ("/meeting-notes Ali buys milk. We decided to sell no more sugar.", "meeting-notes", "WHO DOES WHAT"),
        ("/release-notes for version 1.3", "release-notes", "News for tea drinkers"),
    ];
    const CHANGES: &str = "1.4\n- Orders can be split into two parcels\n- The list of customers opens faster\n- Moved the build to another server\n\n1.3\n- Gift cards\n- A page about our 12 cups\n";
    let (lab, ids) = lab().await;
    let runs = lab.runs();
    let project = lab.project(&[("CHANGES.txt", CHANGES)], "READ_ONLY").project.unwrap();
    for (name, about, text) in SKILLS {
        let given = |t: &str| Some(t.to_string());
        let new = Input { name: given(name), about: given(about), text: given(text), by_hand: None };
        lab.skills.save(None, &new).unwrap();
    }
    for id in &ids {
        ask(&lab, id, asking("Say yes.")).await.unwrap();
        let (mut chosen, mut followed) = (0, 0);
        for (text, fits, words) in QUESTIONS {
            let begun = Instant::now();
            let options = Options { route_id: Some(format!("{THIS_PC}:{id}")), ..Default::default() };
            let ask = Ask { project_id: Some(project.id.clone()), text: text.into(), options, ..Default::default() };
            let run = runs.ask(&ask).unwrap().id;
            while runs.at_work() > 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let detail = runs.detail(&run).unwrap();
            // A small model can go round in circles until its steps are used up. That counts as well.
            let status = detail["run"]["status"].as_str().unwrap();
            assert!(["COMPLETED", "PARTIALLY_COMPLETED"].contains(&status), "{detail}");
            let steps = detail["tools"].as_array().unwrap();
            let used: Vec<&str> = steps.iter().map(|t| t["tool"].as_str().unwrap()).collect();
            let read: Vec<&str> =
                steps.iter().filter(|t| t["tool"] == USE).filter_map(|t| t["arguments"]["name"].as_str()).collect();
            // When the user calls it, the model has its instructions already.
            let right = if fits.is_empty() { read.is_empty() } else { text.starts_with('/') || read.contains(&fits) };
            let chat = detail["run"]["conversation_id"].as_str().unwrap();
            let answer = lab.chats.messages(chat, None, 1).unwrap().pop().unwrap().message.text();
            let did = answer.to_lowercase().contains(&words.to_lowercase());
            chosen += usize::from(right);
            followed += usize::from(did);
            println!(
                "\n== {text}\n   {status}, {:.0} s, tools {used:?}, skills {read:?}, chosen well: {right}, followed: {did}\n   {}",
                begun.elapsed().as_secs_f64(),
                answer.chars().take(400).collect::<String>().replace('\n', "\n   ")
            );
        }
        let all = QUESTIONS.len();
        println!("\n{id}: chosen well {chosen} of {all}, followed {followed} of {all}");
    }
}

/// How well notes are found, with the small model that finds. What the numbers were when the limits were chosen stands in
/// `brain/meaning.rs`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real llama.cpp and the small model that finds"]
async fn it_finds_notes() {
    #[derive(Deserialize)]
    struct Set {
        nothing: Vec<String>,
        note: Vec<One>,
    }
    #[derive(Deserialize)]
    struct One {
        text: String,
        asked: Vec<String>,
    }
    let set: Set = toml::from_str(include_str!("../../../../tests/fixtures/finding/notes.toml")).unwrap();
    let (lab, _) = lab().await;
    assert!(lab.local.can_find(), "the small model that finds is not in the folder");
    for one in &set.note {
        lab.brain.add(Note { text: one.text.clone(), ..Default::default() }).unwrap();
    }
    let fitting = async |text: &str| {
        let want = Want { text, tokens: 800, ..Default::default() };
        lab.notes_that_fit(&want).await.unwrap()
    };
    let how_well = async || {
        let (mut all, mut found, mut others) = (0, 0, 0);
        for (one, text) in set.note.iter().flat_map(|one| one.asked.iter().map(move |text| (one, text))) {
            let notes = fitting(text).await;
            let here = notes.iter().any(|n| n.text == one.text);
            (all, found, others) = (all + 1, found + usize::from(here), others + notes.len() - usize::from(here));
        }
        let mut none = 0;
        for text in &set.nothing {
            none += usize::from(!fitting(text).await.is_empty());
        }
        println!(
            "the right note for {found} of {all} questions, {others} others with them, and notes for {none} of {} questions about something else",
            set.nothing.len()
        );
        found * 100 / all
    };
    println!("by words alone:");
    how_well().await;
    let begun = Instant::now();
    println!("{} notes read in {:?}\nby meaning too:", lab.understand(|| false).await.unwrap(), begun.elapsed());
    assert!(how_well().await >= 80);
}

/// The same for places in the files of a project: this one, or the one that REAL_FOLDER names. A processor needs more than
/// half an hour to read this one.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real llama.cpp and the small model that finds"]
async fn it_finds_places() {
    #[derive(Deserialize)]
    struct Set {
        nothing: Vec<String>,
        question: Vec<One>,
    }
    #[derive(Deserialize)]
    struct One {
        asked: String,
        files: Vec<String>,
        #[serde(default)]
        foreign: bool,
    }
    const SELF: &str = "tests/fixtures/finding/";
    let set: Set = toml::from_str(include_str!("../../../../tests/fixtures/finding/files.toml")).unwrap();
    let (lab, _) = lab().await;
    let root = std::env::var("REAL_FOLDER").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../..").into());
    let settings = json!({ "meaning": true }).as_object().cloned();
    let project = lab.projects.create(&ProjectInput { root: Some(root), settings, ..Default::default() }).unwrap();
    println!("{:?}", lab.library.refresh(&project.id, &project.workspace().unwrap(), &Default::default()).unwrap());
    let names = lab.library.names_in_one_file(&project.id).unwrap();
    let names: Vec<&(String, String)> = names.iter().step_by((names.len() / 120).max(1)).take(120).collect();
    let first_six = async |text: &str| {
        // The questions themselves stand in a file of this project.
        let hits = lab.along(&project, text, 8, Duration::from_secs(60)).await.unwrap();
        hits.into_iter().filter(|h| !h.path.starts_with(SELF)).take(6).map(|h| h.path).collect::<Vec<_>>()
    };
    let how_well = async || {
        let mut found = [0; 2];
        for one in &set.question {
            let hits = first_six(&one.asked).await;
            let here = hits.iter().any(|h| one.files.iter().any(|f| h.starts_with(f)));
            found[usize::from(one.foreign)] += usize::from(here);
            if !here {
                println!("  not found: {}", one.asked);
            }
        }
        let foreign = set.question.iter().filter(|q| q.foreign).count();
        let (mut exact, mut places) = (0, 0);
        for (at, (name, file)) in names.iter().enumerate() {
            let text = match at % 3 {
                0 => format!("What does {name} do?"),
                1 => format!("Please change {name} so that it is faster, and add a test for it"),
                _ => name.clone(),
            };
            exact += usize::from(first_six(&text).await.contains(file));
        }
        for text in &set.nothing {
            places += first_six(text).await.len();
        }
        println!(
            "the right file for {} of {} questions, {} of {foreign} of them in other languages, and for {exact} of {} names. {places} places for {} questions about something else",
            found[0] + found[1],
            set.question.len(),
            found[1],
            names.len(),
            set.nothing.len()
        );
        (found[0] + found[1], exact)
    };
    println!("by words alone:");
    how_well().await;
    // Whoever changes how words are found need not wait for the rest.
    if !lab.local.can_find() {
        return println!("The small model that finds by meaning is not in the folder.");
    }
    let begun = Instant::now();
    loop {
        let steps = AtomicUsize::new(0);
        let read = lab.understand(|| steps.fetch_add(1, Ordering::Relaxed) >= 200).await.unwrap();
        println!("{} pieces after {:?}", lab.library.understood(&project.id).unwrap(), begun.elapsed());
        if read == 0 {
            break;
        }
    }
    println!("by meaning too:");
    let (found, exact) = how_well().await;
    assert!(found * 100 >= set.question.len() * 80 && exact * 100 >= names.len() * 95);
}
