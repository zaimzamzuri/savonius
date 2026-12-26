//! Skills as the window sees them.

use super::*;

impl House {
    async fn skills(&self) -> Vec<Value> {
        self.get("/skills").await["skills"].as_array().unwrap().clone()
    }
    /// Sends a file, as the window does with one that the user picks, and returns its id.
    async fn send(&self, name: &str, bytes: Vec<u8>) -> String {
        let to = format!("{}/api/files?name={name}", self.address);
        let kept = self.client.post(to).bearer_auth(&self.app.token).body(bytes).send().await.unwrap();
        kept.json::<Value>().await.unwrap()["id"].as_str().unwrap().to_string()
    }
}

fn names(all: &Value) -> Vec<&str> {
    all.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect()
}

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_is_made_changed_given_away_and_brought_in_again() {
    let h = House::new().await;
    let tea = json!({ "name": "tea", "about": "Brews tea", "text": "Boil the water first." });
    let made = h.post("/skills", tea.clone()).await;
    assert_eq!((&made["on"], &made["text"]), (&json!(true), &json!("Boil the water first.")));
    let (status, said) = h.call(Method::POST, "/skills", Some(tea)).await;
    assert_eq!((status.as_u16(), &said["error"]["kind"]), (409, &json!("conflict")), "{said}");
    // Whatever a skill is called, it can be opened.
    let export = json!({ "name": "export", "about": "Sends goods abroad", "text": "Fill in the form." });
    h.post("/skills", export).await;
    assert_eq!(h.get("/skills/own/export").await["text"], "Fill in the form.");
    let folder = PathBuf::from(h.get("/skills").await["folder"].as_str().unwrap());
    write(folder.join("tea/scripts/brew.py"), "print(1)");
    // To switch it off and on is no reason to write it anew.
    let mine = "---\r\nname: export\r\ndescription: >\r\n  Sends goods\r\n  abroad\r\n---\r\n\r\n\r\nFill in the form.\r\n\r\n";
    write(folder.join("export/SKILL.md"), mine);
    for on in [false, true] {
        let (_, now) = h.call(Method::PATCH, "/skills/own/export", Some(json!({ "on": on }))).await;
        assert_eq!((&now["on"], &now["about"]), (&json!(on), &json!("Sends goods abroad")));
    }
    assert_eq!(std::fs::read_to_string(folder.join("export/SKILL.md")).unwrap(), mine);

    let change = json!({ "name": "green-tea", "text": "Not too hot.", "on": false });
    let (status, now) = h.call(Method::PATCH, "/skills/own/tea", Some(change)).await;
    let got = (status.as_u16(), &now["name"], &now["about"], &now["text"], &now["on"]);
    assert_eq!(got, (200, &json!("green-tea"), &json!("Brews tea"), &json!("Not too hot."), &json!(false)));
    assert_eq!(names(&h.get("/skills/usable").await["skills"]), ["export"]);
    let (_, now) = h.call(Method::PATCH, "/skills/own/green-tea", Some(json!({ "on": true }))).await;
    assert_eq!((&now["on"], &now["text"]), (&json!(true), &json!("Not too hot.")));

    let get = |names: &str| {
        let from = format!("{}/api/skills/export?names={names}", h.address);
        h.client.get(from).bearer_auth(&h.app.token).send()
    };
    let one = get("green-tea").await.unwrap();
    assert_eq!(one.headers()["content-disposition"], "attachment; filename*=UTF-8''green-tea.zip");
    let all = get("").await.unwrap().bytes().await.unwrap().to_vec();
    for name in ["green-tea", "export"] {
        assert_eq!(h.call(Method::DELETE, &format!("/skills/own/{name}"), None).await.0, 204);
    }
    assert!(h.skills().await.is_empty());

    let file = h.send("skills.zip", all).await;
    let found = h.post("/skills/read", json!({ "file": file })).await;
    assert_eq!(names(&found), ["export", "green-tea"]);
    assert!(found[1]["warnings"][0].as_str().unwrap().contains("scripts/brew.py") && found[1]["same"] == false);
    assert!(h.skills().await.is_empty(), "nobody has said yes yet");
    let done = h.post("/skills/bring", json!({ "file": file, "names": ["green-tea"] })).await;
    assert_eq!(done["names"], json!(["green-tea"]));
    assert_eq!(names(&json!(h.skills().await)), ["green-tea"]);

    // The same from a folder.
    let from = h.folder.join("elsewhere");
    write(from.join("cake/SKILL.md"), "---\nname: cake\ndescription: Bakes\n---\nUse flour.");
    let done = h.post("/skills/bring", json!({ "folder": from, "names": ["cake"] })).await;
    assert_eq!(done["names"], json!(["cake"]));
    for folder in ["elsewhere".into(), h.folder.join("nowhere")] {
        let why = h.refused(Method::POST, "/skills/read", json!({ "folder": folder })).await;
        assert!(why.contains("There is no folder"), "{why}");
    }
    let nothing = h.folder.join("nothing");
    std::fs::create_dir_all(&nothing).unwrap();
    let why = h.refused(Method::POST, "/skills/read", json!({ "folder": nothing })).await;
    assert!(why.contains("There is no skill in it"), "{why}");
    let why = h.refused(Method::PATCH, "/settings", json!({ "skills": { "tokens": 30_000 } })).await;
    assert!(why.contains("Tokens for the list of skills"), "{why}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_lies_in_a_project_waits_for_a_yes() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| Some(Reply::Text("Two minutes.".into())));
    let place = h.folder.join("shop").join(".claude/skills/tea");
    write(place.join("SKILL.md"), "---\nname: tea\ndescription: Brews tea\n---\nBoil the water first.");
    write(place.join("scripts/brew.js"), "1");
    write(place.join("node_modules/kettle/index.js"), "1");
    write(place.join(".git/hooks/post-checkout"), "1");
    let project = h.post("/projects", json!({ "name": "shop", "root": h.folder.join("shop") })).await;
    let id = project["id"].as_str().unwrap();
    let at = format!("/projects/{id}/skills/tea");
    let there = async || h.get(&format!("/projects/{id}/skills")).await[0].clone();
    let usable = async || {
        let all = h.get(&format!("/skills/usable?project_id={id}")).await;
        (names(&all["skills"]).join(" "), all["waiting"].clone())
    };
    assert_eq!((there().await["on"].clone(), usable().await), (json!(false), (String::new(), json!(1))));
    let ask = json!({ "project_id": id, "text": "/tea How long?", "mode": "instant" });
    let why = h.refused(Method::POST, "/ask", ask.clone()).await;
    assert!(why.contains("waits for your yes"), "{why}");

    let seen = h.get(&at).await;
    assert_eq!(seen["text"], "Boil the water first.");
    let warnings = seen["warnings"].to_string();
    assert!(warnings.contains("scripts/brew.js") && warnings.contains("not shown here"), "{warnings}");
    assert!(warnings.contains("new question: .git, node_modules.") && !seen["files"].to_string().contains("kettle"));
    let yes = json!({ "allow": true, "hash": seen["hash"] });
    assert_eq!(h.call(Method::PUT, &at, Some(yes.clone())).await.0, 204);
    assert_eq!(usable().await, ("tea".to_string(), json!(0)));

    let run = h.ended(&h.post("/ask", ask).await).await;
    let chat = h.get(&format!("/conversations/{}", run["conversation_id"].as_str().unwrap())).await;
    let parts = &chat["messages"][0]["parts"];
    assert_eq!((&parts[1]["name"], &parts[1]["mime"]), (&json!("tea"), &json!("application/x-skill+json")), "{chat}");
    assert!(mock.seen()[0].body.to_string().contains("Boil the water first."));

    // The yes is for what the user has seen, and for nothing else.
    write(place.join("scripts/brew.js"), "2");
    assert!(there().await["changed"] == true && usable().await == (String::new(), json!(1)));
    assert_eq!(h.call(Method::PUT, &at, Some(yes)).await.0, 409);
    let yes = json!({ "allow": true, "hash": h.get(&at).await["hash"] });
    assert_eq!(h.call(Method::PUT, &at, Some(yes)).await.0, 204);
    assert_eq!(there().await["on"], true);
    assert_eq!(h.call(Method::PUT, &at, Some(json!({ "allow": false }))).await.0, 204);
    assert!(there().await["on"] == false && there().await["changed"] == false);
}
