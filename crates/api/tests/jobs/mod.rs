//! Other AIs of the user, such as Claude Code, hand in jobs over MCP: who may, where a job works, and what they hear of it.

use super::*;
use mcp::{Block, MODERN, Me, Peer, Target};
use reqwest::Response;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Another AI, with a key of its own.
struct Other {
    url: String,
    key: String,
    client: Client,
}

impl House {
    async fn jobs(&self, scopes: Value) -> Other {
        let mut all = json!({ "format": "mcp" });
        all.as_object_mut().unwrap().extend(scopes.as_object().unwrap().clone());
        let (address, key) = self.public(all).await;
        Other { url: address.replace("/v1", "/mcp"), key, client: self.client.clone() }
    }
    /// The id of its only key.
    async fn key(&self) -> String {
        self.get("/keys").await[0]["id"].as_str().unwrap().into()
    }
    /// A folder with one file, as a project with these rights.
    async fn shop(&self, name: &str, folder: &str, rights: &str) -> (PathBuf, Value) {
        let root = self.folder.join(folder);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("prices.txt"), "Green tea 12\n").unwrap();
        let made = json!({ "root": root, "name": name, "permission_mode": rights });
        (root, self.post("/projects", made).await["id"].clone())
    }
    async fn status(&self, run: &str) -> String {
        self.get(&format!("/runs/{run}")).await["run"]["status"].as_str().unwrap().into()
    }
}

impl Other {
    /// One request, as clients of the older versions send it.
    async fn send(&self, method: &str, params: Value) -> Response {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        self.client.post(&self.url).bearer_auth(&self.key).json(&body).send().await.unwrap()
    }
    async fn tools(&self) -> Value {
        self.send("tools/list", json!({})).await.json::<Value>().await.unwrap()["result"]["tools"].clone()
    }
    /// What can be said when a job is started, field by field.
    async fn fields(&self) -> Value {
        self.tools().await[0]["inputSchema"]["properties"].clone()
    }
    /// What a tool says. Err: it did not work.
    async fn call(&self, tool: &str, args: Value) -> Result<String, String> {
        let r: Value = self.send("tools/call", json!({ "name": tool, "arguments": args })).await.json().await.unwrap();
        let text = r["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{r}")).to_string();
        if r["result"]["isError"] == true { Err(text) } else { Ok(text) }
    }
    /// Starts a job and returns its id.
    async fn start(&self, args: Value) -> String {
        let said = self.call("start_job", args).await.unwrap();
        said.split_whitespace().find(|w| w.starts_with("run_")).unwrap_or_else(|| panic!("{said}")).to_string()
    }
    async fn end(&self, job: &str) -> String {
        let begun = std::time::Instant::now();
        let said = self.call("check_job", json!({ "job": job, "wait_seconds": 30 })).await.unwrap();
        assert!(begun.elapsed() < Duration::from_secs(25), "it is told as soon as the job is over: {said}");
        said
    }
}

fn write(path: &str) -> Reply {
    Reply::Tools(vec![("write_file".into(), json!({ "path": path, "content": "Tea\n" }).to_string())])
}
fn say(text: &str) -> Reply {
    Reply::Text(text.into())
}
/// Everything that a model was told before the question, and the names of its tools.
fn told(body: &Value) -> (String, Vec<String>) {
    let tools = body["tools"].as_array().into_iter().flatten().map(|t| t["function"]["name"].as_str().unwrap().into());
    (body["messages"][0]["content"].as_str().unwrap().into(), tools.collect())
}
/// Times are different in every run.
fn without_times(text: &str) -> String {
    let text = text.split("after ").map(|p| p.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' '));
    text.collect::<Vec<_>>().join("after N ")
}

const MODEL: &str = "gpt-oss-120b";

#[tokio::test(flavor = "multi_thread")]
async fn another_ai_hands_in_a_job_and_reads_what_came_of_it() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    let (root, shop) = h.shop("Shop", "shop", "WORKSPACE_WRITE").await;
    let ai = h.jobs(json!({ "projects": [shop] })).await;
    assert_eq!(ai.call("list_jobs", json!({})).await.unwrap(), "You have handed in no job yet.");
    mock.will(MODEL, [write("list.md"), say("The list is in list.md.")]);
    let said = ai.call("start_job", json!({ "task": "Write a list of our teas." })).await.unwrap();
    assert!(said.contains(" has begun in \"Shop\". It goes on also when nobody waits for it."), "{said}");
    let id = said.split_whitespace().nth(2).unwrap().to_string();
    assert_eq!(
        without_times(&ai.end(&id).await),
        format!(
            "The job {id} in \"Shop\": done, after N second.\n\nChanged files:\nlist.md\n\nThe answer:\nThe list is in list.md."
        )
    );
    assert_eq!(std::fs::read_to_string(root.join("list.md")).unwrap(), "Tea\n");
    let list = without_times(&ai.call("list_jobs", json!({})).await.unwrap());
    assert_eq!(list, format!("- {id}: done, after N second. Write a list of our teas."));

    // The model knows who has asked, and the user finds the job in the app, out of the way of their own chats.
    let (system, tools) = told(&mock.seen().iter().rfind(|s| s.path.contains("chat")).unwrap().body);
    assert!(system.contains("Another program has handed in this job"), "{system}");
    assert!(tools.contains(&"write_file".into()) && !tools.contains(&"run_as_admin".into()), "{tools:?}");
    let run = h.get(&format!("/runs/{id}")).await["run"].clone();
    let chat = run["conversation_id"].as_str().unwrap();
    let away = h.get("/conversations?archived=true").await;
    assert_eq!((&away[0]["id"], &away[0]["title"]), (&json!(chat), &json!("Test: Write a list of our teas")));
    assert!(h.get("/conversations").await.as_array().unwrap().is_empty());

    // While it is at work, its plan and its last steps are told.
    let plan = json!({ "steps": [{ "text": "Look at the prices", "state": "done" }, { "text": "Write the list", "state": "doing" }] });
    mock.will(
        MODEL,
        [
            Reply::Tools(vec![
                ("read_file".into(), json!({ "path": "prices.txt" }).to_string()),
                ("write_file".into(), json!({ "path": "half.md", "content": "Tea\n" }).to_string()),
                ("update_plan".into(), plan.to_string()),
            ]),
            Reply::Hang("Now".into()),
        ],
    );
    let id = ai.start(json!({ "task": "Look at the prices." })).await;
    let mut said = String::new();
    for _ in 0..500 {
        said = ai.call("check_job", json!({ "job": id })).await.unwrap();
        if said.contains("The plan:") && said.contains("Read prices.txt") && said.contains("half.md") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(said.contains(": at work for ") && said.ends_with("Ask again until it is over."), "{said}");
    assert!(said.contains("The plan:\n[x] Look at the prices\n[>] Write the list"), "{said}");
    let steps = said.split_once("The last steps:\n").unwrap().1;
    assert!(steps.starts_with("- ") && steps.contains("- Read prices.txt\n"), "{said}");
    assert_eq!(ai.call("stop_job", json!({ "job": id })).await.unwrap(), format!("The job {id} ends now."));
    let said = ai.end(&id).await;
    let done = format!("The job {id} in \"Shop\": stopped.\n\nChanged files:\nhalf.md");
    assert!(said.starts_with(&done), "what it has done until then is told: {said}");
    let empty = ai.call("start_job", json!({ "task": " \n" })).await.unwrap_err();
    assert!(empty.contains("Say in \"task\" what has to be done."), "{empty}");
    let about = async || ai.tools().await[1]["description"].as_str().unwrap().to_string();
    assert!(about().await.contains("Jobs are kept for 90 days."));
    h.set(json!({ "data": { "keep_run_days": 0 } })).await;
    assert!(!about().await.contains("kept for"), "they are kept for good");
    let again = ai.call("stop_job", json!({ "job": id })).await.unwrap();
    assert!(again.contains("is over already"), "{again}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_there_to_say_yes_so_it_is_refused() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    let (careful, one) = h.shop("Careful", "careful", "ASK_BEFORE_WRITE").await;
    let (_, two) = h.shop("Open", "open", "APPROVED_AUTOMATION").await;
    let ai = h.jobs(json!({ "projects": [one, two] })).await;
    let project = ai.fields().await["project"].clone();
    assert_eq!(project["enum"], json!(["Careful", "Open", "none"]));
    let about = project["description"].as_str().unwrap();
    assert!(
        about.contains(
            "\"Careful\": changes need a yes of the user, whom nobody can ask, so it only looks at the files,"
        ),
        "{about}"
    );
    assert!(
        about.contains("\"Open\": it can change files and run the project's own tests, checks and builds."),
        "{about}"
    );
    assert_eq!(ai.tools().await[0]["annotations"]["destructiveHint"], true);

    mock.will(MODEL, [write("list.md"), say("I could not write it.")]);
    let id = ai.start(json!({ "task": "Write a list.", "project": "Careful" })).await;
    let said = ai.end(&id).await;
    assert!(said.contains("in \"Careful\": done") && said.ends_with("The answer:\nI could not write it."), "{said}");
    assert!(!said.contains("Changed files") && !careful.join("list.md").exists());
    let step = h.get(&format!("/runs/{id}")).await["tools"][0].clone();
    assert!(step["error"].as_str().unwrap().contains("nobody is there to give it"), "{step}");
    assert!(h.get("/approvals").await.as_array().unwrap().is_empty(), "nobody is asked");

    // Without a project there are no files and no tools, only an answer.
    mock.will(MODEL, [say("Green.")]);
    let id = ai.start(json!({ "task": "Which colour is tea?", "project": "none" })).await;
    let said = ai.end(&id).await;
    assert!(said.starts_with(&format!("The job {id}: done")) && said.ends_with("The answer:\nGreen."), "{said}");
    assert!(told(&mock.seen().last().unwrap().body).1.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_works_only_in_the_projects_of_its_key() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    mock.thinks(|_| Some(say("Done.")));
    let (_, one) = h.shop("Shop", "one", "WORKSPACE_WRITE").await;
    let (_, two) = h.shop("Shop", "two", "READ_ONLY").await;
    let (_, odd) = h.shop("none", "odd", "READ_ONLY").await;
    let (_, _) = h.shop("Secret", "secret", "WORKSPACE_WRITE").await;
    let ai = h.jobs(json!({ "projects": [one, two, odd] })).await;
    let names = json!(["Shop", "Shop (2)", "none (2)", "none"]);
    assert_eq!(ai.fields().await["project"]["enum"], names);
    assert!(!ai.tools().await.to_string().contains("Secret"), "not even its name is told");
    let where_to = ai.call("start_job", json!({ "task": "Look." })).await.unwrap_err();
    assert!(
        where_to.contains("Say in \"project\" where: \"Shop\", \"Shop (2)\", \"none (2)\", or \"none\""),
        "{where_to}"
    );
    let other = ai.call("start_job", json!({ "task": "Look.", "project": "Secret" })).await.unwrap_err();
    assert!(other.contains("Secret"), "{other}");
    let id = ai.start(json!({ "task": "Look.", "project": "Shop (2)" })).await;
    assert!(ai.end(&id).await.contains("in \"Shop (2)\": done"));
    assert_eq!(h.get(&format!("/runs/{id}")).await["run"]["project_id"], two);

    // With one project it works there without being told so. One that is gone does not count.
    for gone in [&one, &odd] {
        let (status, _) = h.call(Method::DELETE, &format!("/projects/{}", gone.as_str().unwrap()), None).await;
        assert!(status.is_success());
    }
    let start = ai.tools().await[0].clone();
    let field = &start["inputSchema"]["properties"]["project"];
    assert_eq!(field["enum"], json!(["Shop", "none"]));
    assert!(field["description"].as_str().unwrap().contains("Without this it works there, too."), "{field}");
    assert_eq!(start["annotations"]["destructiveHint"], false, "it can only look there");
    let id = ai.start(json!({ "task": "Look again." })).await;
    assert_eq!(h.get(&format!("/runs/{id}")).await["run"]["project_id"], two);
    ai.end(&id).await;

    // A key without a project only gets answers, and is told so.
    let (status, _) = h
        .call(
            Method::PATCH,
            &format!("/keys/{}", h.key().await),
            Some(json!({ "name": "Test", "scopes": { "format": "mcp" } })),
        )
        .await;
    assert!(status.is_success());
    let start = ai.tools().await[0].clone();
    assert!(start["inputSchema"]["properties"].get("project").is_none(), "{start}");
    assert!(start["description"].as_str().unwrap().contains("has no files and no tools"), "{start}");
    assert_eq!(start["annotations"]["destructiveHint"], false);
    let id = ai.start(json!({ "task": "Which colour is tea?" })).await;
    ai.end(&id).await;
    assert!(told(&mock.seen().last().unwrap().body).1.is_empty());
    // It cannot be given one that is not there.
    let lost = json!({ "name": "Test", "scopes": { "format": "mcp", "projects": [two, "prj_nothing"] } });
    assert!(h.call(Method::POST, "/keys", Some(lost)).await.0.is_client_error());
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_hears_of_a_job_that_is_not_theirs() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    mock.thinks(|_| Some(say("The word is Assam.")));
    let ai = h.jobs(json!({})).await;
    let id = ai.start(json!({ "task": "Think of a word." })).await;
    ai.end(&id).await;
    let own = h.post("/ask", json!({ "text": "My own question", "mode": "instant" })).await;
    h.ended(&own).await;
    let made = h.post("/keys", json!({ "name": "Another", "scopes": { "format": "mcp" } })).await;
    let another = Other { url: ai.url.clone(), key: made["secret"].as_str().unwrap().into(), client: h.client.clone() };
    assert_eq!(another.call("list_jobs", json!({})).await.unwrap(), "You have handed in no job yet.");
    let own = own["id"].as_str().unwrap();
    for (who, job) in [(&another, id.as_str()), (&another, own), (&ai, own), (&ai, "run_nothing"), (&ai, "")] {
        let no = format!("There is no job \"{job}\" of yours. list_jobs shows those there are.");
        for (tool, args) in [
            ("check_job", json!({ "job": job })),
            ("stop_job", json!({ "job": job })),
            ("start_job", json!({ "task": "Which word was it?", "after": job })),
        ] {
            assert_eq!(who.call(tool, args).await.unwrap_err(), no, "{tool}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_can_go_on_with_an_earlier_one() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    let (_, one) = h.shop("Shop", "one", "WORKSPACE_WRITE").await;
    let (_, two) = h.shop("Site", "two", "WORKSPACE_WRITE").await;
    let ai = h.jobs(json!({ "projects": [one, two] })).await;
    mock.will(MODEL, [say("The word is Assam."), say("It was Assam.")]);
    let first = ai.start(json!({ "task": "Think of a word.", "project": "Shop" })).await;
    ai.end(&first).await;
    let next = json!({ "task": "Which word was it?", "after": first });
    let second = ai.start(next.clone()).await;
    assert!(ai.end(&second).await.ends_with("The answer:\nIt was Assam."), "each job tells its own answer");
    assert!(ai.end(&first).await.ends_with("The answer:\nThe word is Assam."));
    assert!(mock.seen().last().unwrap().body["messages"].to_string().contains("The word is Assam."));
    let run = async |id: &str| h.get(&format!("/runs/{id}")).await["run"].clone();
    let (a, b) = (run(&first).await, run(&second).await);
    assert_eq!((&a["conversation_id"], &a["project_id"]), (&b["conversation_id"], &b["project_id"]));

    // It stays where it was.
    let there = json!({ "task": "Go on.", "after": first, "project": "Site" });
    let no = ai.call("start_job", there).await.unwrap_err();
    assert!(no.contains("works where that one did"), "{no}");
    let same = json!({ "task": "Go on.", "after": first, "project": "Shop" });
    mock.will(MODEL, [Reply::Hang("Well".into())]);
    let third = ai.start(same).await;
    for _ in 0..500 {
        if mock.calls_to(MODEL) == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let no = ai.call("start_job", json!({ "task": "Go on.", "after": third })).await.unwrap_err();
    assert!(no.contains("still at work"), "{no}");
    let no = ai.call("start_job", next.clone()).await.unwrap_err();
    assert!(no.contains("answer") || no.contains("at work"), "the earlier one is over, but not the conversation: {no}");
    ai.call("stop_job", json!({ "job": third })).await.unwrap();
    ai.end(&third).await;

    // What the user has said there since is not for the program.
    mock.will(MODEL, [say("Yours.")]);
    let own = h
        .post("/ask", json!({ "text": "Between us", "conversation_id": a["conversation_id"], "mode": "instant" }))
        .await;
    h.ended(&own).await;
    let no = ai.call("start_job", next.clone()).await.unwrap_err();
    assert!(no.contains("The user has gone on with this conversation in the app."), "{no}");

    // A project that the key has lost takes its earlier jobs along.
    let path = format!("/keys/{}", h.key().await);
    let less = json!({ "name": "Test", "scopes": { "format": "mcp", "projects": [two] } });
    assert!(h.call(Method::PATCH, &path, Some(less)).await.0.is_success());
    let no = ai.call("start_job", next.clone()).await.unwrap_err();
    assert!(no.contains("does not let you work in the project of that job any more"), "{no}");
    // The user has deleted the conversation, and with it everything that was done there.
    let chat = format!("/conversations/{}", a["conversation_id"].as_str().unwrap());
    assert!(h.call(Method::DELETE, &chat, None).await.0.is_success());
    let no = ai.call("start_job", next).await.unwrap_err();
    assert!(no.contains("There is no job"), "{no}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_says_who_works_and_it_never_costs_anything() {
    let h = House::new().await;
    let mock =
        h.connect("groq", json!([model(MODEL, "0"), model("llama-3.3-70b", "0"), model("gold-1", "0.01")])).await;
    mock.thinks(|_| Some(say("Done.")));
    let ai = h.jobs(json!({})).await;
    let ways = ai.fields().await["way"]["enum"].clone();
    assert_eq!(ways, json!(["smart", "coding", "deep-work", "consensus", "instant"]));
    let id = ai.start(json!({ "task": "Which colour?", "way": "consensus" })).await;
    ai.end(&id).await;
    assert_eq!(h.get(&format!("/runs/{id}")).await["run"]["mode"], "consensus");
    assert!(mock.calls_to(MODEL) > 0 && mock.calls_to("llama-3.3-70b") > 0);

    let path = format!("/keys/{}", h.key().await);
    let with = |model: &str| Some(json!({ "name": "Test", "scopes": { "format": "mcp", "model": model } }));
    // One way for everything.
    assert!(h.call(Method::PATCH, &path, with("orchestrator/coding")).await.0.is_success());
    assert!(ai.fields().await.get("way").is_none());
    let id = ai.start(json!({ "task": "Which colour?" })).await;
    ai.end(&id).await;
    assert_eq!(h.get(&format!("/runs/{id}")).await["run"]["mode"], "coding");

    // One model for everything. Several opinions would need several. The app would choose one of these two by itself, so
    // each of them has its turn.
    for (chosen, other) in [(MODEL, "llama-3.3-70b"), ("llama-3.3-70b", MODEL)] {
        assert!(h.call(Method::PATCH, &path, with(&format!("groq/{chosen}"))).await.0.is_success());
        assert_eq!(ai.fields().await["way"]["enum"], json!(["smart", "coding", "deep-work", "instant"]));
        let before = (mock.calls_to(chosen), mock.calls_to(other));
        for way in ["smart", "instant"] {
            let id = ai.start(json!({ "task": "Which colour?", "way": way })).await;
            assert!(ai.end(&id).await.contains(": done"));
        }
        assert_eq!((mock.calls_to(chosen), mock.calls_to(other)), (before.0 + 2, before.1), "nobody takes over");
    }
    let before = mock.calls_to("llama-3.3-70b");

    // A model that costs money cannot be chosen, and one that begins to is not asked any more, whatever else is allowed.
    let (status, no) = h.call(Method::PATCH, &path, with("groq/gold-1")).await;
    assert!(status == 400 && no["error"]["message"].as_str().unwrap().contains("costs money"), "{no}");
    h.set(json!({ "cost": { "strict_free": false } })).await;
    mock.stage().models = Some(json!({ "data": [model(MODEL, "0"), model("llama-3.3-70b", "0.01")] }));
    let account = h.get("/providers").await.as_array().unwrap().iter().find(|p| p["id"] == "groq").unwrap()["accounts"]
        [0]["id"]
        .clone();
    h.post("/models/refresh", json!({ "account_id": account })).await;
    let no = ai.call("start_job", json!({ "task": "Which colour?" })).await.unwrap_err();
    assert!(no.contains("costs money") && no.contains("Settings > Other programs"), "{no}");
    assert_eq!(mock.calls_to("llama-3.3-70b"), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_stops_waiting_does_not_stop_the_job() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    let ai = h.jobs(json!({})).await;
    mock.will(MODEL, [Reply::Late(Duration::from_millis(1_500), Box::new(say("Here I am.")))]);
    let id = ai.start(json!({ "task": "Take your time." })).await;
    let begun = std::time::Instant::now();
    let args = json!({ "job": id, "wait_seconds": 30 });
    tokio::time::timeout(Duration::from_millis(300), ai.call("check_job", args)).await.unwrap_err();
    assert!(ai.call("check_job", json!({ "job": id })).await.unwrap().contains(": at work for "));
    assert!(begun.elapsed() < Duration::from_millis(1_400), "without a wish to wait the answer comes at once");
    // Whoever waits hears it as soon as it is over.
    assert!(ai.end(&id).await.ends_with("The answer:\nHere I am."));
    assert!(begun.elapsed() < Duration::from_secs(12), "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_waits_for_free_allowance_says_until_when() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    mock.thinks(|_| Some(Reply::limited("Limit reached for requests per day", 7_200)));
    h.set(json!({ "routing": { "max_wait_seconds": 1 } })).await;
    let ai = h.jobs(json!({})).await;
    let id = ai.start(json!({ "task": "Which colour?" })).await;
    for _ in 0..500 {
        if h.status(&id).await == "WAITING_FOR_QUOTA" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let begun = std::time::Instant::now();
    let said = ai.call("check_job", json!({ "job": id, "wait_seconds": 1 })).await.unwrap();
    assert!(
        said.contains(": waits until free allowance is back, ")
            && said.ends_with("Nothing is gained by asking before."),
        "{said}"
    );
    assert!(begun.elapsed() >= Duration::from_secs(1), "it may still come to an end while somebody waits");
    // Without the user nothing would come of it, so nobody is kept waiting.
    h.set(json!({ "agents": { "go_on": false } })).await;
    let begun = std::time::Instant::now();
    let said = ai.call("check_job", json!({ "job": id, "wait_seconds": 20 })).await.unwrap();
    assert!(
        said.contains("The user can let it go on in the app.") && begun.elapsed() < Duration::from_secs(10),
        "{said}"
    );
    ai.call("stop_job", json!({ "job": id })).await.unwrap();
    assert_eq!(h.status(&id).await, "CANCELLED");
}

#[tokio::test(flavor = "multi_thread")]
async fn jobs_end_with_the_key_or_the_project_they_were_handed_in_with() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    mock.thinks(|_| Some(Reply::Hang("Well".into())));
    let (_, one) = h.shop("Shop", "one", "WORKSPACE_WRITE").await;
    let (_, two) = h.shop("Site", "two", "WORKSPACE_WRITE").await;
    let ai = h.jobs(json!({ "projects": [one, two] })).await;
    let mut all = vec![];
    for place in ["Shop", "Site", "none"] {
        all.push(ai.start(json!({ "task": "Wait.", "project": place })).await);
    }
    let path = format!("/keys/{}", h.key().await);
    let change = async |scopes: Value| {
        let body = json!({ "name": "Another name", "scopes": scopes });
        let (status, why) = h.call(Method::PATCH, &path, Some(body)).await;
        assert!(status.is_success(), "{why}");
    };
    let over = async |id: &str| {
        for _ in 0..200 {
            if h.status(id).await == "CANCELLED" {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    };
    change(json!({ "format": "mcp", "projects": [one, two] })).await;
    change(json!({ "format": "mcp", "projects": [two] })).await;
    assert!(over(&all[0]).await, "the project is not the key's any more");
    assert_ne!(h.status(&all[1]).await, "CANCELLED");
    assert_ne!(h.status(&all[2]).await, "CANCELLED");
    change(json!({ "format": "openai" })).await;
    assert!(over(&all[1]).await && over(&all[2]).await, "a key for asking models hands in no jobs");
    change(json!({ "format": "mcp" })).await;
    let last = ai.start(json!({ "task": "Wait." })).await;
    // The user's own work has nothing to do with it.
    let own = h.post("/ask", json!({ "text": "My own question", "mode": "instant" })).await;
    let (status, _) = h.call(Method::DELETE, &path, None).await;
    assert!(status.is_success() && over(&last).await, "nobody could ask for it any more");
    assert_ne!(h.status(own["id"].as_str().unwrap()).await, "CANCELLED");
    assert_eq!(ai.send("tools/list", json!({})).await.status(), 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn so_many_jobs_at_once_and_no_more() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    mock.thinks(|_| Some(Reply::Hang("Well".into())));
    let ai = h.jobs(json!({})).await;
    let mut all = vec![];
    for i in 0..8 {
        all.push(ai.start(json!({ "task": format!("Wait {i}.") })).await);
    }
    let no = ai.call("start_job", json!({ "task": "One more." })).await.unwrap_err();
    assert!(no.contains("8 of your jobs are still open"), "{no}");
    assert_eq!(ai.call("list_jobs", json!({})).await.unwrap().lines().count(), 8);
    ai.call("stop_job", json!({ "job": all[3] })).await.unwrap();
    ai.end(&all[3]).await;
    ai.start(json!({ "task": "One more." })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_kind_of_key_has_its_own_address() {
    let h = House::new().await;
    let ai = h.jobs(json!({})).await;
    let made = h.post("/keys", json!({ "name": "Editor", "scopes": { "format": "openai" } })).await;
    let editor = made["secret"].as_str().unwrap();
    let v1 = ai.url.replace("/mcp", "/v1");
    let why = async |r: reqwest::RequestBuilder| {
        let r = r.send().await.unwrap();
        let status = r.status().as_u16();
        let body: Value = r.json().await.unwrap_or_default();
        (status, body["error"]["message"].as_str().unwrap_or_default().to_string())
    };
    let ping = || h.client.post(&ai.url).json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }));
    let (status, text) = why(h.client.get(format!("{v1}/models")).bearer_auth(&ai.key)).await;
    assert!(status == 403 && text.contains("the address that ends with /mcp"), "{status} {text}");
    let (status, text) = why(ping().bearer_auth(editor)).await;
    assert!(status == 403 && text.contains("This key is for asking models."), "{status} {text}");
    for r in [ping(), ping().bearer_auth("sav-wrong")] {
        let (status, text) = why(r).await;
        assert!(status == 401 && text.contains("Settings > Other programs"), "{status} {text}");
    }
    assert_eq!(why(ping().header("x-api-key", &ai.key)).await.0, 200, "some programs send it like this");

    // A page in the browser, and a site that points its own name at this computer.
    let good = || ping().bearer_auth(&ai.key);
    assert_eq!(why(good()).await.0, 200);
    for (name, value) in [("host", "evil.example"), ("origin", "https://evil.example"), ("origin", "null")] {
        let (status, text) = why(good().header(name, value)).await;
        assert!(status == 403 && text.contains("only to programs on this computer"), "{name}: {value}");
    }
    assert_eq!(why(good().header("origin", "http://localhost:3000")).await.0, 200);

    let odd = |method: Method, path: &str| h.client.request(method, ai.url.replace("/mcp", path)).bearer_auth(&ai.key);
    for method in [Method::GET, Method::DELETE] {
        assert_eq!(why(odd(method, "/mcp")).await.0, 405, "there are no sessions and no streams");
    }
    for path in ["/.well-known/oauth-protected-resource", "/.well-known/oauth-authorization-server/mcp"] {
        let r = h.client.get(ai.url.replace("/mcp", path)).send().await.unwrap();
        assert_eq!(r.status(), 404, "a program that looks for a page to sign in hears that there is none");
    }
    // One says how much it is going to send, and another one just sends.
    let host = ai.url.trim_start_matches("http://").trim_end_matches("/mcp");
    let large = 4 * 1024 * 1024 + 1;
    let (says, sends) =
        (format!("Content-Length: {large}\r\n\r\n"), format!("Transfer-Encoding: chunked\r\n\r\n{large:x}\r\n"));
    for (how, body) in [(says, vec![]), (sends, vec![b' '; large])] {
        let head = format!("POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\n{how}", ai.key);
        let (mut read, mut write) = tokio::net::TcpStream::connect(host).await.unwrap().into_split();
        tokio::spawn(async move {
            write.write_all(head.as_bytes()).await.unwrap();
            write.write_all(&body).await.unwrap();
            std::future::pending::<()>().await;
        });
        let mut answer = vec![0; 4_000];
        let n = tokio::time::timeout(Duration::from_secs(5), read.read(&mut answer)).await.unwrap().unwrap();
        assert!(answer[..n].starts_with(b"HTTP/1.1 413"), "{}", String::from_utf8_lossy(&answer[..n]));
    }

    h.set(json!({ "api": { "requests_per_minute": 2 } })).await;
    let mut last = good().send().await.unwrap();
    for _ in 0..12 {
        last = good().send().await.unwrap();
    }
    assert_eq!(last.status(), 429);
    assert!(last.headers()["retry-after"].to_str().unwrap().parse::<u32>().unwrap() > 0);
}

/// The app's own client, which other tool servers know it by, against the app's own server.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_of_the_newest_version_gets_along_with_it() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    mock.thinks(|_| Some(say("Green.")));
    let ai = h.jobs(json!({})).await;
    let me = Me { name: "tester".into(), title: String::new(), version: "1".into() };
    let limit = Duration::from_secs(40);
    let headers = vec![("Authorization".to_string(), format!("Bearer {}", ai.key))];
    let peer = Peer::connect(Target::Web { url: ai.url.parse().unwrap(), headers }, me, limit, "").await.unwrap();
    let hello = peer.hello();
    assert_eq!((hello.protocol.as_str(), hello.version.as_str()), (MODERN, domain::brand::VERSION));
    assert!(hello.instructions.contains("Hand in a job with start_job."), "{}", hello.instructions);
    let tools = peer.tools(limit).await.unwrap().tools;
    let names: Vec<_> = tools.iter().map(|t| (t.name.as_str(), t.read_only)).collect();
    assert_eq!(names, [("start_job", false), ("check_job", true), ("stop_job", false), ("list_jobs", true)]);
    let stop = tokio_util::sync::CancellationToken::new();
    let call = async |i: usize, args: Value| match &peer.call(&tools[i], &args, &stop, limit).await.unwrap().blocks[..]
    {
        [Block::Text(text)] => text.clone(),
        other => panic!("{other:?}"),
    };
    let said = call(0, json!({ "task": "Which colour is tea?" })).await;
    let id = said.split_whitespace().nth(2).unwrap();
    assert!(call(1, json!({ "job": id, "wait_seconds": 30 })).await.ends_with("The answer:\nGreen."));
}

/// Plays a team of one: the plan, the work, the check, and the words at the end.
fn team(body: &Value) -> Option<Reply> {
    let (_, tools) = told(body);
    let has = |name: &str| tools.iter().any(|t| t == name);
    let with = |name: &str, args: Value| Some(Reply::Tools(vec![(name.into(), args.to_string())]));
    let messages = body["messages"].as_array().unwrap();
    if has("submit_plan") {
        let part = json!({ "key": "list", "title": "Part list", "role": "writer", "objective": "Write all of our teas into the file list.md.", "depends_on": [],
            "files": ["list.md"], "done_when": ["It is there."] });
        with("submit_plan", json!({ "summary": "One part.", "tasks": [part] }))
    } else if has("submit_review") {
        with("submit_review", json!({ "ok": true, "problems": [] }))
    } else if messages.last().unwrap().to_string().contains("A team of agents worked on this goal") {
        Some(say("The team is done."))
    } else if has("write_file") && !messages.iter().any(|m| m["role"] == "tool") {
        Some(write("list.md"))
    } else {
        Some(say("It is written."))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_says_whether_its_work_is_in_the_project() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    mock.thinks(team);
    let (open, one) = h.shop("Open", "open", "WORKSPACE_WRITE").await;
    let (careful, two) = h.shop("Careful", "careful", "ASK_BEFORE_WRITE").await;
    let ai = h.jobs(json!({ "projects": [one, two] })).await;
    for (name, root, put) in [("Open", open, true), ("Careful", careful, false)] {
        let id = ai.start(json!({ "task": "Write a list.", "project": name, "way": "deep-work" })).await;
        let said = ai.end(&id).await;
        let words = match put {
            true => "Changed files:\nlist.md\n\nThe answer:\nThe team is done.",
            false => "as the file changes.patch of this job:\nlist.md\n\nThe answer:\nThe team is done.",
        };
        assert!(said.ends_with(words) && said.contains(if put { ": done, " } else { ": done in part, " }), "{said}");
        assert_eq!(root.join("list.md").exists(), put, "{said}");
        let kept = h.get(&format!("/runs/{id}")).await["artifacts"].clone();
        assert!(kept.as_array().unwrap().iter().any(|a| a["name"] == "changes.patch"), "{kept}");
    }
    // Everybody in it knows that nobody can be asked.
    let all: Vec<_> = mock.seen().iter().filter(|s| s.path.contains("chat")).map(|s| told(&s.body)).collect();
    let at_work: Vec<_> = all.iter().filter(|(_, tools)| tools.iter().any(|t| t == "read_file")).collect();
    assert!(at_work.len() > 3, "{all:?}");
    for (system, _) in at_work {
        assert!(system.contains("Another program has handed in this job"), "{system}");
    }

    // While it is at work, its parts are told.
    mock.thinks(|body| match team(body) {
        Some(Reply::Tools(all)) if all[0].0 == "write_file" => Some(Reply::Hang("Well".into())),
        other => other,
    });
    let id = ai.start(json!({ "task": "Write a list.", "project": "Open", "way": "deep-work" })).await;
    let mut said = String::new();
    for _ in 0..500 {
        said = ai.call("check_job", json!({ "job": id })).await.unwrap();
        if said.contains("[>] Part list") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(said.contains("\n\nThe plan:\n[x] Make a plan\n[>] Part list\n\n"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_went_wrong_is_told_and_long_lists_are_cut() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model(MODEL, "0")])).await;
    let ai = h.jobs(json!({})).await;
    mock.will(MODEL, [Reply::error(400, "The question makes no sense.")]);
    let id = ai.start(json!({ "task": "?!" })).await;
    let said = ai.end(&id).await;
    assert!(said.contains(": failed, after ") && said.lines().count() > 2, "{said}");
    assert!(!said.contains("The answer:"), "{said}");

    // What a run writes down at its end, in all its kinds.
    let told = async |status: &str, result: Value| {
        let text = result.to_string();
        let write = |tx: &store::Transaction| {
            Ok(tx.execute(
                "UPDATE runs SET result_json = ?1, status = ?2, error = NULL WHERE id = ?3",
                [&text, status, &id],
            )?)
        };
        h.app.desk.db.write(write).unwrap();
        ai.end(&id).await
    };
    let files: Vec<Value> = (0..53).map(|i| json!({ "path": format!("part{i}.txt") })).collect();
    let said =
        told("PARTIALLY_COMPLETED", json!({ "changed": files, "tests": false, "note": "It ran out of steps." })).await;
    assert!(said.contains(": done in part, after "), "{said}");
    assert!(said.contains("\npart49.txt\nand 3 more\n\nThe tests of the project failed."), "{said}");
    assert!(said.contains("\n\nIt ran out of steps.\n\nChanged files:\npart0.txt\n"), "{said}");
    let said = told("COMPLETED", json!({ "changed": [], "tests": true })).await;
    assert!(said.ends_with(".\n\nThe tests of the project passed."), "{said}");
    for (status, words) in [("PAUSED", "paused by the user"), ("INTERRUPTED", "broken off, because the app was closed")]
    {
        let said = told(status, Value::Null).await;
        assert!(
            said.contains(&format!(": {words}.")) && said.contains("The user can let it go on in the app."),
            "{said}"
        );
    }

    mock.thinks(|_| Some(say("Done.")));
    let mut last = String::new();
    for i in 0..20 {
        last = ai.start(json!({ "task": format!("Job number {i}") })).await;
        ai.end(&last).await;
    }
    let list = ai.call("list_jobs", json!({})).await.unwrap();
    assert!(list.starts_with(&format!("- {last}: done")) && list.lines().count() == 20, "{list}");
    assert!(!list.contains(&id), "the oldest one has no place any more");
}
