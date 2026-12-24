//! The same with the real llama.cpp and real models. Only by hand, because it keeps the computer busy for minutes:
//!
//!     REAL_LLAMA=path/of/llama-server REAL_MODELS=folder/of/models cargo test -p engine real:: -- --ignored --nocapture --test-threads 1
//!
//! What it prints is there to be read. What it insists on is what the rest of the app relies on.

use super::*;
use crate::gateway::{Answer, Order};
use crate::router::Job;
use crate::testkit::Lab;
use domain::chat::{ChatRequest, Message, Part, ResponseFormat, ToolSpec};
use domain::clock::SystemClock;
use domain::event::RunEvent;
use domain::task::Mode;
use local::machine::{Card, GIB, Memory, Processor};
use local::tune::{Goal, Trial};
use serde_json::json;

/// A red square of 64 by 64 points.
const RED: &str = "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAT0lEQVR42u3PQQkAAAgEsAtx/ZMZxgi+hcEKLNO+FgEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQGBK7CqxUDx1l2TpwAAAABJRU5ErkJggg==";

/// The app with a folder of real models. Where it cannot read the computer yet, REAL_COMPUTER says what there is, in GB of
/// RAM and of the graphics card: "8,5".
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
    let ids: Vec<String> =
        view["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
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
