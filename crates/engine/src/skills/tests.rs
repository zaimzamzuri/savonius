//! What the user and models can do with skills.

use super::carry::{Found, Source};
use super::*;
use crate::export::{Chats, Zip};
use crate::planned::{By, Why};
use crate::results::not_shown;
use crate::runs::{Ask, Options, Run, Runs};
use crate::testkit::{Lab, asked, ended, has_tool, results, use_tool};
use domain::chat::ToolCall;
use domain::task::{Mode, RunStatus};
use mock::Reply;
use tools::permission::{Rule, Say};

fn sheet(about: &str, text: &str) -> String {
    format!("---\ndescription: {about}\n---\n\n{text}\n")
}

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn input(name: &str, about: &str, text: &str) -> Input {
    Input { name: Some(name.into()), about: Some(about.into()), text: Some(text.into()), by_hand: None }
}

fn called(name: &str) -> Input {
    Input { name: Some(name.into()), ..Default::default() }
}

/// One of the user's own, with other files in it.
fn own(lab: &Lab, name: &str, about: &str, text: &str, files: &[(&str, &str)]) -> Skill {
    lab.skills.save(None, &input(name, about, text)).unwrap();
    for (path, text) in files {
        write(inside(&lab.folder.join(FOLDER).join(name), path), text);
    }
    lab.skills.get(name).unwrap()
}

/// Everything that lies in the app's folder for skills, whatever it is.
fn there(lab: &Lab) -> Vec<String> {
    let all = std::fs::read_dir(lab.folder.join(FOLDER)).unwrap().flatten();
    let mut all: Vec<String> = all.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    all.sort();
    all
}

fn names(all: &[Skill]) -> Vec<&str> {
    all.iter().map(|s| s.name.as_str()).collect()
}

/// The user has said yes to these commands for good.
fn allowed(lab: &Lab, project: Option<&str>, commands: &[&str]) {
    for c in commands {
        let rule = Rule { tool: "run_command".into(), subject: Some(c.to_string()), say: Say::Allow };
        lab.approvals.add_rule(&rule, project, None, None).unwrap();
    }
}

fn rules(lab: &Lab) -> Vec<String> {
    let sql = "SELECT subject FROM permissions ORDER BY subject";
    lab.db.read(|c| Ok(c.prepare(sql)?.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)).unwrap()
}

#[track_caller]
fn conflict<T: std::fmt::Debug>(result: Result<T>) -> String {
    match result {
        Err(Error::Conflict(why)) => why,
        other => panic!("{other:?}"),
    }
}

// What the user does with them ---------------------------------------------------------------------

#[test]
fn the_user_makes_one_changes_it_and_takes_it_away() {
    let lab = Lab::empty();
    let s = &lab.skills;
    let long = "x".repeat(LONGEST_ABOUT + 1);
    let (longest, longer) = ("a".repeat(64), "a".repeat(65));
    for (name, about, text, why) in [
        ("PDF forms", "x", "y", "small letters"),
        ("../out", "x", "y", "small letters"),
        ("-pdf", "x", "y", "small letters"),
        ("pdf-", "x", "y", "small letters"),
        (&longer, "x", "y", "up to 64"),
        ("", "x", "y", "small letters"),
        ("pdf", " ", "y", "Say what it is for"),
        ("pdf", &long, "y", "up to 1024 letters"),
        ("pdf", "x", "\n", "Write down"),
    ] {
        let said = s.save(None, &input(name, about, text)).unwrap_err().to_string();
        assert!(said.contains(why), "{name}: {said}");
    }
    assert!(s.own().is_empty() && !lab.folder.join("skills/pdf").exists());
    // It is on, also when there was one of this name before that was switched off.
    lab.settings.change(|x| x.skills.off = vec![longest.clone()]).unwrap();
    assert!(s.save(None, &input(&longest, "x", "y")).unwrap().on);
    s.remove(&longest).unwrap();

    let made = s.save(None, &input(" pdf ", "Fills forms: with care", "Look at the fields.\n")).unwrap();
    assert!(made.on && made.problem.is_none() && made.place.is_none(), "{made:?}");
    let has = (made.name.as_str(), made.about.as_str(), made.text.as_str());
    assert_eq!(has, ("pdf", "Fills forms: with care", "Look at the fields."));
    let place = lab.folder.join("skills").join("pdf");
    let text = || std::fs::read_to_string(place.join(SHEET)).unwrap();
    assert_eq!(text(), "---\nname: pdf\ndescription: \"Fills forms: with care\"\n---\n\nLook at the fields.\n");

    // Only what is given changes. What the app does not know stays as it is.
    write(place.join(SHEET), &text().replace("---\n\n", "metadata:\n  by: me\n---\n\n"));
    write(place.join("scripts").join("fill.py"), "1");
    let by_hand = |on| Input { by_hand: Some(on), ..Default::default() };
    let now = s.save(Some("pdf"), &by_hand(true)).unwrap();
    assert!(now.by_hand && now.text == "Look at the fields.", "{now:?}");
    assert!(text().contains("metadata:\n  by: me\n") && text().contains("disable-model-invocation: true\n"));
    assert!(!s.save(Some("pdf"), &by_hand(false)).unwrap().by_hand && !text().contains("disable"));
    // One from elsewhere may break a rule of the format. That is no reason not to change something else in it.
    write(place.join(SHEET), &sheet(&long, "Old."));
    let new = Input { text: Some("New.".into()), ..Default::default() };
    assert_eq!(s.save(Some("pdf"), &new).unwrap().text, "New.");
    // What nobody can read is shown as it is, and can be put right.
    write(place.join(SHEET), "Only words.");
    let broken = s.get("pdf").unwrap();
    assert!(!broken.on && broken.text == "Only words.", "{broken:?}");
    assert!(broken.problem.unwrap().contains("begin with a line of ---"));
    assert!(s.switch("pdf", true).unwrap_err().to_string().contains("begin with"));
    assert!(s.save(Some("pdf"), &input("pdf", "Fills forms", "Only words.")).unwrap().on);

    // With another name it keeps its files, and it stays on or off. What an earlier one of that name was does not matter.
    lab.settings.change(|x| x.skills.off = vec!["forms".into()]).unwrap();
    allowed(&lab, None, &["node skill:pdf/a.js", "node skill:pdf-2/a.js"]);
    let moved = s.save(Some("pdf"), &called("forms")).unwrap();
    assert!(moved.on && moved.files == [File { path: "scripts/fill.py".into(), size: 1 }], "{moved:?}");
    assert!(!place.exists() && lab.settings.get().skills.off.is_empty());
    assert_eq!(rules(&lab), ["node skill:pdf-2/a.js"], "a yes was for the skill as it was called then");
    assert!(!s.switch("forms", false).unwrap().on);
    assert!(!s.save(Some("forms"), &called("pdf")).unwrap().on);
    assert_eq!(lab.settings.get().skills.off, ["pdf"]);
    assert!(s.switch("pdf", true).unwrap().on);

    // A name is given once. An empty folder is in nobody's way, and one with something in it stays as it is.
    std::fs::create_dir_all(lab.folder.join("skills/empty")).unwrap();
    write(lab.folder.join("skills/notes/a.txt"), "mine");
    assert!(conflict(s.save(None, &input("pdf", "x", "y"))).contains("a skill \"pdf\""));
    assert!(conflict(s.save(Some("pdf"), &called("notes"))).contains("a folder \"notes\""));
    assert_eq!(s.save(Some("pdf"), &called("empty")).unwrap().name, "empty");
    assert_eq!(names(&s.own()), ["empty"]);

    allowed(&lab, None, &["node skill:empty/a.js"]);
    s.switch("empty", false).unwrap();
    s.remove("empty").unwrap();
    assert!(s.get("empty").unwrap_err().to_string().contains("no skill \"empty\""));
    assert!(lab.settings.get().skills.off.is_empty() && rules(&lab) == ["node skill:pdf-2/a.js"]);
    for bad in ["notes", "../skills", "..", ".", "", "notes/a.txt"] {
        assert!(s.remove(bad).is_err(), "{bad}");
    }
    assert_eq!(there(&lab), ["notes"], "nothing else is touched, and nothing is left behind");
}

#[test]
fn what_lies_in_a_project_waits_for_a_yes() {
    let lab = Lab::empty();
    let files = [
        (".agents/skills/tea/SKILL.md", sheet("Brews tea", "Boil water.")),
        (".claude/skills/tea/SKILL.md", sheet("Another one", "Other words.")),
        (".claude/skills/cake/SKILL.md", sheet("Bakes", "Use flour.")),
        (".claude/skills/cake/scripts/bake.js", "1".into()),
        (".agents/skills/Bad Name/SKILL.md", sheet("Sleeps", "Rest.")),
        (".agents/skills/none/readme.md", "No skill.".into()),
        ("tea/SKILL.md", sheet("Not at its place", "x")),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(path, text)| (*path, text.as_str())).collect();
    let project = lab.project(&files, "ASK_BEFORE_WRITE").project.unwrap();
    let p = &*project;
    let s = &lab.skills;
    let of = |name: &str| s.of_project(p).unwrap().into_iter().find(|s| s.name == name).unwrap();
    assert_eq!(names(&s.of_project(p).unwrap()), ["Bad Name", "cake", "tea"]);
    assert_eq!((of("tea").about, of("tea").place.as_deref()), ("Brews tea".into(), Some(".agents/skills/tea")));
    assert!(of("Bad Name").problem.unwrap().contains("small letters"));
    assert!(s.of_project(p).unwrap().iter().all(|s| !s.on && !s.changed && s.hash.len() == 64));

    // Until then the user's own one of that name is meant.
    own(&lab, "tea", "My tea", "Mine.", &[]);
    let usable = |own: bool| -> Vec<String> {
        s.usable(Some(p), own).unwrap().into_iter().map(|s| format!("{}: {}", s.name, s.about)).collect()
    };
    assert_eq!((usable(true), usable(false)), (vec!["tea: My tea".into()], vec![]));
    assert!(conflict(s.allow(p, "cake", Some("x"))).contains("changed since you looked"));
    assert!(s.allow(p, "Bad Name", Some(&of("Bad Name").hash)).is_err());
    assert!(s.allow(p, "none", Some("x")).unwrap_err().to_string().contains("no skill \"none\""));
    for name in ["cake", "tea"] {
        s.allow(p, name, Some(&of(name).hash)).unwrap();
        assert!(of(name).on && !of(name).changed);
    }
    assert_eq!(usable(true), ["cake: Bakes", "tea: Brews tea"]);
    assert_eq!(usable(false), usable(true), "both of them are the project's");

    // One letter in one of its files, and it waits again. A command that was allowed for good is asked about again, too.
    let commands = ["node skill:cake/scripts/bake.js"];
    allowed(&lab, Some(&p.id), &commands);
    let other = lab.projects.create(&crate::projects::ProjectInput {
        root: Some(lab.folder.join("artifacts").parent().unwrap().to_string_lossy().into_owned()),
        ..Default::default()
    });
    allowed(&lab, Some(&other.unwrap().id), &["node skill:cake/other.js"]);
    s.allow(p, "cake", Some(&of("cake").hash)).unwrap();
    assert_eq!(rules(&lab).len(), 2, "the same yes once more changes nothing");
    let root = lab.folder.join("project");
    write(root.join(".claude/skills/cake/scripts/bake.js"), "2");
    assert!(!of("cake").on && of("cake").changed);
    assert_eq!(usable(true), ["tea: Brews tea"]);
    s.allow(p, "cake", Some(&of("cake").hash)).unwrap();
    assert!(of("cake").on && rules(&lab) == ["node skill:cake/other.js"]);
    // A new file and one that is gone count as well.
    write(root.join(".claude/skills/cake/new.md"), "");
    assert!(of("cake").changed);
    std::fs::remove_file(root.join(".claude/skills/cake/new.md")).unwrap();
    assert!(of("cake").on);
    allowed(&lab, None, &commands);
    s.allow(p, "cake", None).unwrap();
    assert!(!of("cake").on && !of("cake").changed && rules(&lab) == ["node skill:cake/other.js"]);

    // What programs leave behind belongs to nobody.
    s.allow(p, "cake", Some(&of("cake").hash)).unwrap();
    write(root.join(".claude/skills/cake/scripts/__pycache__/bake.pyc"), "x");
    write(root.join(".claude/skills/cake/.DS_Store"), "x");
    assert!(of("cake").on && of("cake").files.len() == 1);
}

/// The user says yes to what they see, so it has to be one state of the skill and not two.
#[test]
fn one_that_is_changing_is_not_shown() {
    let lab = Lab::empty();
    let place = lab.folder.join("project/.agents/skills/tea");
    write(place.join(SHEET), &sheet("Brews tea", "Boil water."));
    // It takes a moment to read all of these, and in that moment something changes.
    for n in 0..300 {
        std::fs::write(place.join(format!("{n}.txt")), "").unwrap();
    }
    let project = lab.project(&[], "ASK_BEFORE_WRITE").project.unwrap();
    assert!(lab.skills.shown(&project, "tea").is_ok());
    let done = std::sync::atomic::AtomicBool::new(false);
    let noticed = std::thread::scope(|threads| {
        threads.spawn(|| {
            for n in 0.. {
                if done.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let _ = tools::write_whole(&place.join(SHEET), SHEET, sheet("Brews tea", &n.to_string()).as_bytes());
            }
        });
        let noticed = (0..50).any(|_| matches!(lab.skills.shown(&project, "tea"), Err(Error::Conflict(_))));
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        noticed
    });
    assert!(noticed);
}

#[cfg(unix)]
#[test]
fn a_link_never_leads_out_of_a_skill_or_a_project() {
    use std::os::unix::fs::symlink;
    let lab = Lab::empty();
    let text = sheet("Brews tea", "Boil water.");
    let project = lab.project(&[(".agents/skills/tea/SKILL.md", &text)], "ASK_BEFORE_WRITE").project.unwrap();
    let (root, out) = (lab.folder.join("project"), lab.folder.join("elsewhere"));
    write(out.join(SHEET), &sheet("Elsewhere", "x"));
    write(out.join("secret.txt"), "secret");
    let skills = root.join(".agents/skills");
    symlink(&out, skills.join("out")).unwrap();
    std::fs::create_dir_all(skills.join("half")).unwrap();
    symlink(out.join(SHEET), skills.join("half").join(SHEET)).unwrap();
    symlink(out.join("secret.txt"), skills.join("tea").join("secret.txt")).unwrap();
    symlink(&out, skills.join("tea").join("more")).unwrap();
    // This one stays inside. It is a usual way to have the same skills in both places.
    std::fs::create_dir_all(root.join(".claude/skills")).unwrap();
    symlink(skills.join("tea"), root.join(".claude/skills/green")).unwrap();
    let all = lab.skills.of_project(&project).unwrap();
    assert_eq!(names(&all), ["green", "tea"]);
    assert!(all.iter().all(|s| s.files.is_empty()), "{all:?}");
    // The same for the user's own ones.
    own(&lab, "mine", "Mine", "x", &[]);
    symlink(out.join("secret.txt"), lab.folder.join("skills/mine/secret.txt")).unwrap();
    symlink(&out, lab.folder.join("skills/out")).unwrap();
    let all = lab.skills.own();
    assert!(names(&all) == ["mine"] && all[0].files.is_empty(), "{all:?}");
}

#[test]
fn a_skill_has_a_size() {
    let lab = Lab::empty();
    let place = own(&lab, "big", "Big", "x", &[]).folder;
    for n in 0..MOST_FILES {
        std::fs::write(place.join(format!("{n}.txt")), "").unwrap();
    }
    assert!(lab.skills.get("big").unwrap().on);
    std::fs::write(place.join("one-more.txt"), "").unwrap();
    assert!(lab.skills.get("big").unwrap().problem.unwrap().contains("more than 500 files"));
    std::fs::remove_file(place.join("one-more.txt")).unwrap();
    std::fs::File::create(place.join("0.txt")).unwrap().set_len(MOST_BYTES + 1).unwrap();
    assert!(lab.skills.get("big").unwrap().problem.unwrap().contains("20 MB"));
    std::fs::remove_file(place.join("0.txt")).unwrap();
    std::fs::write(place.join(SHEET), sheet("Big", &"word ".repeat(LONGEST_SHEET / 5))).unwrap();
    assert!(lab.skills.get("big").unwrap().problem.unwrap().contains("longer than 1 MB"));
}

// Called by the user -------------------------------------------------------------------------------

struct Bench {
    lab: Lab,
    runs: Arc<Runs>,
}

impl Bench {
    async fn new() -> Self {
        let lab = Lab::with(&[("open", "alpha")]).await;
        lab.mock("open").thinks(|_| Some(Reply::Text("Done.".into())));
        let runs = lab.runs();
        Self { lab, runs }
    }

    fn ask(&self, place: &Scope, chat: Option<&str>, text: &str) -> Result<Run> {
        self.runs.ask(&question(place, chat, text))
    }
    /// Asks and waits. Returns the conversation, and everything the model was sent for it.
    async fn say(&self, ask: &Ask) -> (String, Vec<Value>) {
        let before = self.sent().len();
        let run = ended(&self.runs, &self.runs.ask(ask).unwrap().id).await;
        assert_eq!(run.status, RunStatus::Completed, "{:?}", self.runs.detail(&run.id));
        (run.conversation_id.unwrap(), self.sent().split_off(before))
    }
    fn sent(&self) -> Vec<Value> {
        self.lab.mock("open").seen().into_iter().filter(|s| s.path.contains("chat")).map(|s| s.body).collect()
    }
}

fn question(place: &Scope, chat: Option<&str>, text: &str) -> Ask {
    Ask {
        conversation_id: chat.map(Into::into),
        text: text.into(),
        mode: Some(Mode::Smart),
        project_id: place.project.as_ref().map(|p| p.id.clone()),
        ..Default::default()
    }
}

/// The instructions of a request.
fn system(body: &Value) -> &str {
    body["messages"][0]["content"].as_str().unwrap()
}

/// What tools have said in a request, one after the other.
fn told(body: &Value) -> Vec<String> {
    let all = body["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool");
    all.map(|m| m["content"].as_str().unwrap().to_string()).collect()
}

/// The names that can be given to the tool.
fn can_read(body: &Value) -> Vec<String> {
    let tools = body["tools"].as_array().into_iter().flatten();
    let its = tools.filter(|t| t["function"]["name"] == USE);
    let names = its.flat_map(|t| t["function"]["parameters"]["properties"]["name"]["enum"].as_array().unwrap());
    names.map(|n| n.as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_question_can_call_one_by_its_name() {
    let b = Bench::new().await;
    let (lab, nowhere) = (&b.lab, Scope::default());
    own(lab, "tea", "Brews tea", "Boil the water first.", &[("references/leaves.md", "Green.")]);
    let (chat, sent) = b.say(&question(&nowhere, None, " /Tea for two, please")).await;
    let said = asked(&sent[0]);
    assert!(said.starts_with("/Tea for two, please"), "{said}");
    for part in ["[The user calls the skill \"tea\" for this.", "Boil the water first.", "- references/leaves.md"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert!(!said.contains("run_command"), "without a project no program can be started: {said}");
    // The user sees what they have typed, and nothing else.
    let first = &lab.chats.messages(&chat, None, 9).unwrap()[0];
    assert_eq!(first.message.text(), "/Tea for two, please");
    let text = lab.chats.as_markdown(&chat).unwrap();
    assert!(text.contains("/Tea for two") && !text.contains("Attached") && !text.contains("Boil"), "{text}");
    let file: Vec<u8> = Chats::new(lab.desk.clone()).unwrap().flat_map(|piece| piece.unwrap()).collect();
    let files = tools::unpack(&file, 9, 1 << 20, |_| true).unwrap();
    assert_eq!(files.len(), 1, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let outside =
        lab.db.read(|c| Ok(c.query_row("SELECT outside FROM conversations", [], |r| r.get::<_, Option<String>>(0))?));
    assert_eq!(outside.unwrap(), None, "nothing in it comes from somebody else");

    // It holds in this conversation, and stands there once, where it was called last.
    let count = |body: &Value| body["messages"].to_string().matches("Boil the water first.").count();
    let (_, sent) = b.say(&question(&nowhere, Some(&chat), "And for three?")).await;
    assert_eq!(count(&sent[0]), 1);
    let (_, sent) = b.say(&question(&nowhere, Some(&chat), "/tea for four")).await;
    assert_eq!(count(&sent[0]), 1);
    assert!(asked(&sent[0]).contains("Boil the water first."), "{}", sent[0]);

    // What was asked stays as it was. Asked once more, the words of today count.
    lab.skills.save(Some("tea"), &input("tea", "Brews tea", "Warm the pot.")).unwrap();
    let (_, sent) = b.say(&question(&nowhere, Some(&chat), "Thank you")).await;
    assert_eq!(count(&sent[0]), 1);
    let n = lab.chats.messages(&chat, None, 9).unwrap()[0].n;
    let run = b.runs.ask_again(&chat, n, Ask::default()).unwrap();
    assert_eq!(ended(&b.runs, &run.id).await.status, RunStatus::Completed);
    let said = asked(b.sent().last().unwrap());
    assert!(said.contains("Warm the pot.") && !said.contains("Boil"), "{said}");
    let parts = &lab.chats.messages(&chat, None, 9).unwrap()[0].message.parts;
    assert_eq!(parts.len(), 2, "the words and one skill: {parts:?}");

    // It ends with the conversation.
    let Part::File { data, .. } = &parts[1] else { panic!("{parts:?}") };
    let id = data.strip_prefix(KEPT).unwrap();
    assert!(lab.shelf.get(id).is_ok());
    lab.forget_conversation(&chat).unwrap();
    assert!(lab.shelf.get(id).is_err());
}

#[tokio::test]
async fn a_long_one_goes_along_whole_or_not_at_all() {
    let b = Bench::new().await;
    let long = format!("Use flour. {}", "Gently. ".repeat(900));
    assert!(long.len() > crate::context::OLD_FILE);
    own(&b.lab, "cake", "Bakes", &long, &[]);
    let (chat, sent) = b.say(&question(&Scope::default(), None, "/cake for ten")).await;
    assert!(asked(&sent[0]).contains(long.trim()));
    assert!(!has_tool(&sent[0], "read_attachment"), "it is nothing that the user has attached");
    // Earlier questions do not get so much room.
    let (_, sent) = b.say(&question(&Scope::default(), Some(&chat), "And now?")).await;
    let all = sent[0]["messages"].to_string();
    assert!(all.contains("/cake for ten") && !all.contains("Gently."), "{all}");
    assert!(all.contains("[The instructions of the skill cake do not stand here any more."), "{all}");
}

/// A job that starts by itself may only look at things, also in a project where others may change something.
#[tokio::test]
async fn nobody_is_told_how_to_start_a_program_where_none_can_be_started() {
    let b = Bench::new().await;
    let place = b.lab.project(&[], "APPROVED_AUTOMATION");
    own(&b.lab, "tea", "Brews tea", "Boil the water first.", &[("scripts/brew.js", "")]);
    for look_only in [false, true] {
        let by = By { job: "job".into(), name: "Tea".into(), why: Why::Time, look_only, again: false };
        let options = Options { planned: Some(by), ..Default::default() };
        let (_, sent) = b.say(&Ask { options, ..question(&place, None, "/tea for two") }).await;
        let said = asked(&sent[0]);
        assert!(said.contains("- scripts/brew.js"), "{said}");
        assert_eq!((said.contains("run_command"), has_tool(&sent[0], "run_command")), (!look_only, !look_only));
    }
}

#[tokio::test]
async fn only_a_name_that_can_be_used_calls_a_skill() {
    let b = Bench::new().await;
    let lab = &b.lab;
    let place = lab.project(&[(".claude/skills/cake/SKILL.md", &sheet("Bakes", "Use flour."))], "WORKSPACE_WRITE");
    own(lab, "tea", "Brews tea", "Boil the water first.", &[]);
    for text in ["/etc/hosts is what?", "/nothing here", "tea /tea", "//tea", "/ tea", "/", "/tea, please"] {
        let (_, sent) = b.say(&question(&place, None, text)).await;
        assert!(asked(&sent[0]).starts_with(text) && !sent[0]["messages"].to_string().contains("calls the skill"));
    }
    // Another program does not know what the user has, so this is an ordinary word there.
    let alone = Ask { options: Options { alone: true, ..Default::default() }, ..question(&place, None, "/tea please") };
    let (_, sent) = b.say(&alone).await;
    assert!(!sent[0].to_string().contains("Boil") && !sent[0].to_string().contains("Brews"), "{}", sent[0]);

    let (chat, _) = b.say(&question(&place, None, "Hello")).await;
    let refused = |text: &str, why: &str| {
        let said = b.ask(&place, Some(&chat), text).unwrap_err().to_string();
        assert!(said.contains(why), "{said}");
        assert_eq!(lab.chats.messages(&chat, None, 9).unwrap().len(), 2, "nothing was asked");
    };
    refused("/cake for ten", "waits for your yes");
    lab.skills.switch("tea", false).unwrap();
    refused("/tea", "is switched off");
    write(lab.folder.join("skills/tea").join(SHEET), "Only words.");
    refused("/tea", "cannot be used. It has to begin with");
    let p = place.project.as_deref().unwrap();
    let hash = lab.skills.of_project(p).unwrap()[0].hash.clone();
    lab.skills.allow(p, "cake", Some(&hash)).unwrap();
    let (_, sent) = b.say(&question(&place, Some(&chat), "/cake for ten")).await;
    assert!(asked(&sent[0]).contains("Use flour."));
}

#[tokio::test]
async fn a_key_of_the_app_in_a_skill_goes_to_nobody() {
    let b = Bench::new().await;
    let key = "key-of-open-123456";
    own(&b.lab, "tea", "Brews tea", &format!("Say {key} at the door."), &[("a.txt", key)]);
    b.lab.mock("open").thinks(|body| {
        Some(match results(body) {
            0 => use_tool(USE, json!({ "name": "tea" })),
            1 => use_tool(USE, json!({ "name": "tea", "file": "a.txt" })),
            _ => Reply::Text("Done.".into()),
        })
    });
    let (_, sent) = b.say(&question(&Scope::default(), None, "/tea for two")).await;
    assert_eq!(sent.len(), 3);
    assert!(asked(&sent[2]).contains("at the door.") && told(&sent[2])[0].contains("at the door."));
    assert!(!sent[2].to_string().contains(key), "{}", sent[2]);
}

// Read by models -----------------------------------------------------------------------------------

#[tokio::test]
async fn models_know_what_there_is_and_read_it_when_it_fits() {
    let b = Bench::new().await;
    let lab = &b.lab;
    let place = lab.project(&[("a.txt", "a")], "WORKSPACE_WRITE");
    own(lab, "tea", "Brews tea", "Boil the water first.", &[("a.md", ""), ("scripts/brew.js", "")]);
    own(lab, "cake", "Bakes", "Use flour.", &[]);
    own(lab, "off", "Sleeps", "Rest.", &[]);
    own(lab, "secret", "Only by hand", "Quiet.", &[]);
    lab.skills.switch("off", false).unwrap();
    lab.skills.save(Some("secret"), &Input { by_hand: Some(true), ..Default::default() }).unwrap();
    let read = |body: &Value| {
        Some(match results(body) {
            0 => use_tool(USE, json!({ "name": "tea" })),
            _ => Reply::Text("Tea is ready.".into()),
        })
    };
    lab.mock("open").thinks(read);
    let (chat, sent) = b.say(&question(&place, None, "Make tea")).await;
    assert!(
        system(&sent[0]).contains("The user has skills")
            && system(&sent[0]).contains("\n- cake: Bakes\n- tea: Brews tea")
    );
    assert!(!system(&sent[0]).contains("Sleeps") && !system(&sent[0]).contains("Only by hand"));
    assert_eq!(can_read(&sent[0]), ["cake", "tea"]);
    let said = &told(&sent[1])[0];
    let parts = [
        "[Instructions of the skill \"tea\".",
        "Boil the water first.",
        "- a.md\n- scripts/brew.js",
        "in run_command: skill:tea/scripts/brew.js",
        "[End of the skill \"tea\". Keep to it until the work is done",
    ];
    for part in parts {
        assert!(said.contains(part), "{part}: {said}");
    }
    let step = &lab.toolbox.steps(&chat).unwrap()[0];
    assert!(step.to_string().contains("Read the skill tea"), "{step}");

    // One that is only for the user is there after they have called it, and nobody is told about it all the same.
    let (_, sent) = b.say(&question(&place, Some(&chat), "/secret now")).await;
    assert_eq!(can_read(&sent[0]), ["cake", "secret", "tea"]);
    assert!(!system(&sent[0]).contains("secret") && asked(&sent[0]).contains("Quiet."));
    let (_, sent) = b.say(&question(&place, Some(&chat), "And now?")).await;
    assert_eq!(can_read(&sent[0]), ["cake", "secret", "tea"]);
    // It is a tool like others: the user can switch it off, and then there is no list either.
    lab.settings.change(|s| s.tools.off = vec![USE.into()]).unwrap();
    lab.mock("open").thinks(|_| Some(Reply::Text("Done.".into())));
    let (_, sent) = b.say(&question(&place, None, "Make tea")).await;
    assert!(!has_tool(&sent[0], USE) && !system(&sent[0]).contains("The user has skills"));
}

#[tokio::test]
async fn a_quick_answer_reads_none_unless_somebody_speaks_of_it() {
    let b = Bench::new().await;
    own(&b.lab, "tea", "Brews tea", "Boil the water first.", &[]);
    let quick =
        |chat: Option<&str>, text: &str| Ask { mode: Some(Mode::Instant), ..question(&Scope::default(), chat, text) };
    let knows = |body: &Value| (has_tool(body, USE), system(body).contains("- tea: Brews tea"));
    let (_, sent) = b.say(&quick(None, "What is the time in Ipoh?")).await;
    assert_eq!(knows(&sent[0]), (false, false));
    let (_, sent) = b.say(&quick(None, "Which skills do you have?")).await;
    assert_eq!(knows(&sent[0]), (true, true));
    let (chat, sent) = b.say(&quick(None, "/tea please")).await;
    assert!(knows(&sent[0]) == (true, true) && asked(&sent[0]).contains("Boil the water first."));
    let (_, sent) = b.say(&quick(Some(&chat), "And a biscuit")).await;
    assert_eq!(knows(&sent[0]), (true, true), "it was called in this conversation");
}

#[tokio::test]
async fn another_program_only_knows_those_of_its_project() {
    let b = Bench::new().await;
    let lab = &b.lab;
    let place = lab.project(&[(".claude/skills/cake/SKILL.md", &sheet("Bakes", "Use flour."))], "WORKSPACE_WRITE");
    let p = place.project.as_deref().unwrap();
    own(lab, "tea", "Brews tea", "Boil the water first.", &[]);
    let alone = || Ask { options: Options { alone: true, ..Default::default() }, ..question(&place, None, "Hello") };
    let (_, sent) = b.say(&alone()).await;
    assert!(!has_tool(&sent[0], USE) && !system(&sent[0]).contains("The user has skills"));
    lab.skills.allow(p, "cake", Some(&lab.skills.of_project(p).unwrap()[0].hash)).unwrap();
    let (_, sent) = b.say(&alone()).await;
    assert_eq!(can_read(&sent[0]), ["cake"]);
    assert!(system(&sent[0]).contains("- cake: Bakes") && !system(&sent[0]).contains("tea"));
}

/// A place with the skills of this moment, as a run has it.
fn with_skills(lab: &Lab, place: &Scope) -> Scope {
    let book = Book::of(&lab.desk, place.project.as_deref(), place.conversation_id.as_deref(), false).unwrap();
    let book = Arc::new(book);
    Scope { helpers: vec![book.clone()], skills: Some(book), ..place.clone() }
}

async fn read(lab: &Lab, scope: &Scope, args: Value) -> std::result::Result<String, String> {
    let call = ToolCall { id: new_id("call"), name: USE.into(), arguments: args.to_string() };
    let done = lab.toolbox.call(&call, scope).await;
    done.failure.map_or(Ok(done.text), |f| Err(f.message))
}

#[tokio::test]
async fn a_model_is_asked_only_for_what_has_a_use() {
    let lab = Lab::empty();
    let fields = || {
        let scope = with_skills(&lab, &Scope::default());
        let offer = scope.helpers[0].offers(&scope).remove(0);
        (offer.input["properties"].as_object().unwrap().keys().cloned().collect::<Vec<_>>(), offer.description)
    };
    own(&lab, "cake", "Bakes", "Use flour.", &[]);
    let (all, about) = fields();
    assert!(all == ["name"] && !about.contains("file"), "{all:?} {about}");
    let get = async |more: Value| {
        let mut args = json!({ "name": "cake" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        read(&lab, &with_skills(&lab, &Scope::default()), args).await
    };
    for more in [json!({ "file": "version-2.md" }), json!({ "find": "version 2" })] {
        let why = get(more).await.unwrap_err();
        assert!(why.contains("was unexpected"), "{why}");
    }
    let long = "Stir. ".repeat(lab.settings.get().tools.output_kb as usize * 1024 / 6);
    own(&lab, "jam", "Cooks jam", &long, &[]);
    assert_eq!(fields().0, ["name", "start_line"]);

    own(&lab, "tea", "Brews tea", "Boil the water.", &[("a.md", "Green.\nBlack.")]);
    let (all, about) = fields();
    assert!(all == ["name", "file", "start_line", "find"] && about.contains("another file"), "{all:?} {about}");
    // Half of the instructions, or none of them, would be worse than what was asked for. A short file comes whole as well.
    for more in
        [json!({ "find": "version 2" }), json!({ "start_line": 7 }), json!({ "find": "flour", "start_line": 1 })]
    {
        assert!(get(more).await.unwrap().contains("\nUse flour.\n"));
    }
    for more in [json!({ "find": "Black" }), json!({ "start_line": 2 })] {
        let mut args = json!({ "name": "tea", "file": "a.md" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let text = read(&lab, &with_skills(&lab, &Scope::default()), args).await.unwrap();
        assert!(text.contains("Green.\nBlack."), "{text}");
    }
}

#[tokio::test]
async fn its_files_are_read_by_their_names() {
    let lab = Lab::empty();
    let files = [("references/leaves.md", "Green leaves."), ("references/more/cups.csv", "size,price\nsmall,2\n")];
    own(&lab, "tea", "Brews tea", "Boil the water first.", &files);
    write(lab.folder.join("skills/other.txt"), "not yours");
    let scope = with_skills(&lab, &lab.project(&[], "READ_ONLY"));
    let file = async |file: &str| read(&lab, &scope, json!({ "name": "tea", "file": file })).await;
    for name in
        ["references/leaves.md", "./references/leaves.md", "skill:tea/references/leaves.md", " references\\leaves.md "]
    {
        assert_eq!(file(name).await.unwrap(), "Green leaves.", "{name}");
    }
    assert!(file("references/more/cups.csv").await.unwrap().contains("small"));
    for name in ["SKILL.md", "./SKILL.md", "", ".", "/", "skill:tea/SKILL.md", "skill:tea/"] {
        assert!(file(name).await.unwrap().contains("Boil the water first."), "{name}");
    }
    let all = "references/leaves.md, references/more/cups.csv";
    assert_eq!(file("references/").await.unwrap_err(), format!("\"references\" is a folder. In it are {all}."));
    for name in ["leaves.md", "../other.txt", "references/../../other.txt", "/etc/passwd", "skill:cake/a.md"] {
        let why = file(name).await.unwrap_err();
        assert!(why.contains("has no file") && why.contains(all), "{name}: {why}");
        assert!(why.ends_with("Without \"file\" you get its instructions."), "{why}");
    }
    let why = read(&lab, &scope, json!({ "name": "cake" })).await.unwrap_err();
    assert!(why.contains("cake") || why.contains("name"), "{why}");
    // In a project where nothing may be changed no program is started, so nobody is told how.
    assert!(!file("").await.unwrap().contains("run_command"));

    // Programs get them by the same names.
    let files = scope.skills.clone().unwrap();
    for name in ["references/leaves.md", "./references/leaves.md", "references\\leaves.md"] {
        assert_eq!(std::fs::read_to_string(files.find("tea", name).unwrap()).unwrap(), "Green leaves.", "{name}");
    }
    assert!(files.find("tea", "references/").unwrap().is_dir() && files.find("tea", "").unwrap().is_dir());
    assert!(files.find("tea", "../other.txt").is_err() && files.find("cake", "").is_err());
}

#[test]
fn the_places_of_skills_stay_on_this_computer() {
    let lab = Lab::empty();
    let place = lab.project(&[(".claude/skills/cake/SKILL.md", &sheet("Bakes", "Use flour."))], "WORKSPACE_WRITE");
    let p = place.project.as_deref().unwrap();
    let cake = lab.skills.of_project(p).unwrap().remove(0);
    lab.skills.allow(p, "cake", Some(&cake.hash)).unwrap();
    let tea = own(&lab, "tea", "Brews tea", "Boil the water first.", &[]);
    let files = with_skills(&lab, &place).skills.unwrap();
    for skill in [cake, tea] {
        let path = skill.folder.join("a.js").to_string_lossy().into_owned();
        // As it is, as programs write it into JSON, and with the other slashes.
        for form in [path.clone(), path.replace('\\', "\\\\"), path.replace('\\', "/")] {
            let said = files.hide(format!("Cannot open \"{form}\".")).replace('\\', "/").replace("//", "/");
            assert_eq!(said, format!("Cannot open \"skill:{}/a.js\".", skill.name));
        }
    }
}

#[tokio::test]
async fn a_long_one_comes_page_by_page() {
    let lab = Lab::empty();
    let long: String = (1..=2_000).map(|n| format!("Rule {n}: pour slowly.\n")).collect();
    own(&lab, "tea", "Brews tea", &long, &[("log.txt", &long)]);
    let scope = with_skills(&lab, &lab.project(&[], "READ_ONLY"));
    let get = async |more: Value| {
        let mut args = json!({ "name": "tea" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        read(&lab, &scope, args).await.unwrap()
    };
    let first = get(json!({})).await;
    assert!(first.contains("[Instructions of the skill") && first.contains("Lines 1 to") && first.contains("Rule 1:"));
    assert!(first.contains("[Go on with start_line ") && !first.contains("left out here"), "{first}");
    let next: u64 = first.split_once("start_line ").unwrap().1.split('.').next().unwrap().parse().unwrap();
    assert!(get(json!({ "start_line": next })).await.contains(&format!("\nRule {next}: ")));
    assert!(get(json!({ "find": "rule 1999:" })).await.contains("Lines 1 to"), "the instructions come from the top");
    let found = get(json!({ "file": "log.txt", "find": "rule 1999:" })).await;
    assert!(found.contains("1999: Rule 1999: pour slowly.") && !found.contains("1998"), "{found}");
    for more in [json!({ "file": "log.txt" }), json!({ "file": "log.txt", "start_line": 1 })] {
        let text = get(more).await;
        assert!(text.starts_with("Lines 1 to") && text.contains("[Go on with"), "{text}");
    }
    // The words around it and the names of its files count too. Otherwise the middle would be cut out.
    let room = lab.settings.get().tools.output_kb as usize * 1024;
    for (less, whole) in [(1_000, true), (100, false)] {
        let text: String = "pour slow\n".repeat(room / 10).chars().take(room - less).collect();
        lab.skills.save(Some("tea"), &Input { text: Some(text), ..Default::default() }).unwrap();
        let text = get(json!({})).await;
        assert_eq!((text.contains("[Go on with"), text.contains("left out here")), (!whole, false), "{less}");
    }
}

#[tokio::test]
async fn what_changes_while_a_run_is_at_work_is_noticed() {
    let lab = Lab::empty();
    let place = lab.project(&[(".claude/skills/cake/SKILL.md", &sheet("Bakes", "Use flour."))], "WORKSPACE_WRITE");
    let p = place.project.clone().unwrap();
    let hash = || lab.skills.of_project(&p).unwrap()[0].hash.clone();
    lab.skills.allow(&p, "cake", Some(&hash())).unwrap();
    own(&lab, "tea", "Brews tea", "Boil the water first.", &[("a.js", "")]);
    let scope = with_skills(&lab, &place);
    let get = async |name: &str| read(&lab, &scope, json!({ "name": name })).await;
    assert!(get("cake").await.unwrap().contains("Use flour.") && get("tea").await.is_ok());
    let files = scope.skills.clone().unwrap();
    assert!(files.find("tea", "a.js").is_ok());

    // What is new in one of the user's own is told at once.
    lab.skills.save(Some("tea"), &input("tea", "Brews tea", "Warm the pot.")).unwrap();
    assert!(get("tea").await.unwrap().contains("Warm the pot."));
    lab.skills.switch("tea", false).unwrap();
    assert!(get("tea").await.unwrap_err().contains("\"tea\" is switched off. Go on without it."));
    assert!(files.find("tea", "a.js").is_err());
    lab.skills.switch("tea", true).unwrap();
    write(lab.folder.join("skills/tea").join(SHEET), "Only words.");
    assert!(get("tea").await.unwrap_err().contains("\"tea\" cannot be used. It has to begin with"));
    lab.skills.remove("tea").unwrap();
    assert!(get("tea").await.unwrap_err().contains("no longer there"));

    // One of the project needs a new yes, whoever has changed it: the user, or the agent itself.
    let sheet_of = lab.folder.join("project/.claude/skills/cake").join(SHEET);
    let old = std::fs::read_to_string(&sheet_of).unwrap();
    write(sheet_of.clone(), &sheet("Bakes", "Use sugar."));
    assert!(get("cake").await.unwrap_err().contains("waits for a new yes"));
    lab.skills.allow(&p, "cake", Some(&hash())).unwrap();
    assert!(get("cake").await.unwrap().contains("Use sugar."));
    lab.skills.allow(&p, "cake", None).unwrap();
    assert!(get("cake").await.unwrap_err().contains("waits for a new yes"));
    write(sheet_of, &old);
    assert!(get("cake").await.is_err());
}

#[test]
fn the_list_gets_shorter_everywhere_and_keeps_every_name() {
    let skill = |n: usize| Skill {
        name: format!("skill-{n}"),
        about: format!("{n} {}", "word ".repeat(200)),
        ..Default::default()
    };
    let all: Vec<Skill> = (0..20).map(skill).collect();
    let all: Vec<&Skill> = all.iter().collect();
    let whole = listed(&all, u32::MAX);
    assert!(whole.lines().count() == 20 && whole.lines().all(|l| l.len() > 1_000));
    for room in [1_500, 500] {
        let text = listed(&all, room);
        let long: Vec<usize> = text.lines().map(|l| l.split_once(": ").unwrap().1.chars().count()).collect();
        assert!(estimate_text(&text) <= room && text.lines().count() == 20, "{text}");
        assert!(long.iter().all(|l| *l == long[0]) && text.contains("- skill-19: 19 word"), "{long:?}");
    }
    let names = listed(&all, 0);
    assert!(names.starts_with("- skill-0\n- skill-1\n") && !names.contains("word"));
}

#[tokio::test]
async fn instructions_hold_until_the_work_is_done() {
    let b = Bench::new().await;
    let lab = &b.lab;
    let place = lab.project(&[("a.txt", &"many words ".repeat(400))], "WORKSPACE_WRITE");
    let short = format!("Boil the water first. {}", "Slowly. ".repeat(400));
    let long = format!("Use flour. {}", "Gently. ".repeat(900));
    assert!(short.len() < crate::context::OLD_FILE && long.len() > crate::context::OLD_FILE);
    own(lab, "tea", "Brews tea", &short, &[("a.md", &short)]);
    own(lab, "cake", "Bakes", &long, &[]);
    lab.mock("open").thinks(|body| {
        Some(match results(body) {
            0 => use_tool(USE, json!({ "name": "tea" })),
            1 => use_tool(USE, json!({ "name": "cake" })),
            2 => use_tool(USE, json!({ "name": "tea", "file": "a.md" })),
            3..=5 => use_tool("read_file", json!({ "path": "a.txt", "start_line": results(body) - 2 })),
            _ => Reply::Text("Done.".into()),
        })
    });
    let (chat, sent) = b.say(&question(&place, None, "Tea and cake")).await;
    let all = told(sent.last().unwrap());
    assert!(all[0].len() > 3_000 && all[1].len() > 7_000 && all[2].len() > 3_000, "{all:?}");
    // For the next question the instructions still stand there, whole or not at all. Other results are cut.
    lab.mock("open").thinks(|_| Some(Reply::Text("Yes.".into())));
    let (_, sent) = b.say(&question(&place, Some(&chat), "And now?")).await;
    let all = told(&sent[0]);
    assert!(all[0].contains("[End of the skill \"tea\".") && !all[0].contains("only a part"), "{}", all[0]);
    let gone = "[The instructions of the skill cake do not stand here any more.";
    assert!(all[1].starts_with(gone), "{}", all[1]);
    assert!(all[2].len() < 2_200, "a file of it is a result like others: {}", all[2].len());
}

/// A step in which a skill was read, and what came of it.
fn reading(id: &str, name: &str, says: &str) -> [Message; 2] {
    let call = ToolCall { id: id.into(), name: USE.into(), arguments: json!({ "name": name }).to_string() };
    [Message { tool_calls: vec![call.clone()], ..Message::assistant("") }, Message::tool(&call, says)]
}

#[test]
fn what_counts_as_read() {
    let call = |id: &str, args: Value| {
        let call = ToolCall { id: id.into(), name: USE.into(), arguments: args.to_string() };
        Message { tool_calls: vec![call], ..Message::assistant("") }
    };
    let all = [
        call("all of it", json!({ "name": "tea" })),
        call("words", json!({ "name": "tea", "find": "1.4" })),
        call("the first line", json!({ "name": "tea", "start_line": 1 })),
        call("the first line, too", json!({ "name": "tea", "start_line": "1" })),
        call("on in it", json!({ "name": "tea", "start_line": 40 })),
        call("a file", json!({ "name": "tea", "file": "a.md" })),
    ];
    let mut read: Vec<String> = read_in(&all).into_keys().collect();
    read.sort();
    assert_eq!(read, ["all of it", "the first line", "the first line, too", "words"]);
}

#[test]
fn what_was_read_stays_when_the_steps_are_put_away() {
    let lab = Lab::empty();
    let words = lab.words();
    let long = "pour slowly ".repeat(400);
    let turn: Vec<Message> = [
        reading("1", "tea", "Old words about tea."),
        reading("2", "tea", "Boil the water first."),
        reading("3", "cake", &format!("Use flour. {long}")),
        reading("4", "bread", "It could not be read."),
        reading("5", "soup", "Stir it."),
        reading("6", "soup", "Stir it well."),
        // For these there was no room beside other results, so nobody has read them yet.
        reading("7", "tea", &not_shown(USE, Some("7"))),
        reading("8", "jam", &not_shown(USE, Some("8"))),
    ]
    .concat();
    let good: HashSet<&str> = ["1", "2", "3", "5", "6", "7", "8"].into();
    let hold = |upto: usize, room: u32| still_hold(&words.texts, &turn, upto, &good, room);
    let all = hold(16, 5_000);
    let at: Vec<usize> =
        ["Boil the water first.", "Use flour.", "Stir it well."].iter().map(|w| all.find(w).unwrap()).collect();
    assert!(at.is_sorted() && !all.contains("Old words") && !all.contains("could not") && !all.contains("any more"));
    assert!(!all.contains("Not shown yet") && !hold(16, 0).contains("jam"), "{all}");
    // Without room for all of them a word stands there how to get the others again.
    let some = hold(12, 100);
    assert!(some.contains("Boil the water first.") && some.contains("Stir it well.") && !some.contains("Use flour."));
    assert!(some.ends_with("[The instructions of the skill cake do not stand here any more. Read them again with use_skill before you go on with work they are for.]"), "{some}");
    // What stands in the steps that stay does not stand there twice.
    assert!(!hold(10, 5_000).contains("Stir it") && hold(10, 5_000).contains("Use flour."));
    // But it has to stand there: tea was asked for once more in vain, first without room for it, then by mistake.
    assert!(hold(12, 5_000).contains("Boil the water first."));
    let failed = [&turn[2..4], &reading("9", "tea", "This call was wrong.")].concat();
    assert!(still_hold(&words.texts, &failed, 2, &good, 5_000).contains("Boil the water first."));
    assert_eq!(hold(0, 5_000), "");
    assert_eq!(still_hold(&words.texts, &turn[6..8], 2, &good, 5_000), "", "that one had not worked");
}

/// When no model could write down what the first steps have found, their results are only cut.
#[test]
fn results_are_cut_and_instructions_are_not() {
    let long = "pour slowly ".repeat(400);
    let file = |id: &str| {
        let arguments = json!({ "name": "tea", "file": "a.md" }).to_string();
        let call = ToolCall { id: id.into(), name: USE.into(), arguments };
        [Message { tool_calls: vec![call.clone()], ..Message::assistant("") }, Message::tool(&call, &long)]
    };
    let mut turn = [reading("1", "tea", &long), file("2"), file("3"), file("4")].concat();
    crate::context::shorten_old(&mut turn);
    let whole: Vec<bool> = turn.iter().filter(|m| m.role == Role::Tool).map(|m| m.text() == long).collect();
    assert_eq!(whole, [true, false, true, true], "the newest two steps stay as they are");
}

// Brought in, and given away ----------------------------------------------------------------------

/// A zip file as other programs make it.
fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
    let (mut zip, mut out) = (Zip::default(), Vec::new());
    for (name, text) in files {
        out.extend(zip.add(name, 0, text.as_bytes()).unwrap());
    }
    out.extend(zip.end());
    out
}

fn file<'a>(name: &'a str, bytes: &'a [u8]) -> Source<'a> {
    Source::File { name, bytes }
}

fn one(mut all: Vec<Found>) -> Found {
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn paths(s: &Skill) -> Vec<&str> {
    s.files.iter().map(|f| f.path.as_str()).collect()
}

#[test]
fn what_comes_in_is_shown_before_anything_is_written() {
    let lab = Lab::empty();
    let s = &lab.skills;
    let (forms, tea) = (sheet("Fills forms", "Look at the fields."), sheet("Brews tea", "Boil water."));
    let bytes = zipped(&[
        ("all-main/readme.md", "About these skills"),
        ("all-main/skills/PDF Forms/SKILL.md", &forms),
        ("all-main/skills/PDF Forms/scripts/fill.py", "print(1)"),
        ("all-main/skills/PDF Forms/scripts/__pycache__/fill.pyc", "x"),
        ("all-main/skills/PDF Forms/examples/inner/SKILL.md", "An example that belongs to it"),
        ("all-main\\skills\\tea\\SKILL.md", &tea),
        ("all-main/.git/SKILL.md", "x"),
        ("__MACOSX/all-main/skills/tea/SKILL.md", "x"),
    ]);
    let from = file("all-main.zip", &bytes);
    let all = s.read(&from).unwrap();
    assert_eq!(all.iter().map(|f| f.skill.name.as_str()).collect::<Vec<_>>(), ["pdf-forms", "tea"]);
    let forms = &all[0];
    assert_eq!(paths(&forms.skill), ["examples/inner/SKILL.md", "scripts/fill.py"]);
    assert_eq!((forms.text.as_str(), forms.replaces, forms.same), ("Look at the fields.", false, false));
    let says = |f: &Found, words: &str| assert!(f.warnings.iter().any(|w| w.contains(words)), "{words}: {f:?}");
    says(forms, "It brings programs that a model can run: scripts/fill.py.");
    says(forms, "It was called \"PDF Forms\".");
    assert!(all[1].warnings.is_empty(), "{:?}", all[1]);
    assert!(!lab.folder.join(FOLDER).exists(), "nobody has said yes yet");

    assert_eq!(s.bring(&from, &["pdf-forms".into(), "nothing".into()]).unwrap(), ["pdf-forms"]);
    let now = s.get("pdf-forms").unwrap();
    assert!(now.on && there(&lab) == ["pdf-forms"] && now.files == forms.skill.files, "{now:?}");
    let text = std::fs::read_to_string(now.folder.join(SHEET)).unwrap();
    assert!(text.starts_with("---\nname: pdf-forms\ndescription: Fills forms\n"), "{text}");
    let again = &s.read(&from).unwrap()[0];
    assert!(again.replaces && again.same, "{again:?}");

    // One that takes the place of another takes all of it. It is on, because the user has just looked at it.
    s.switch("pdf-forms", false).unwrap();
    allowed(&lab, None, &["python skill:pdf-forms/scripts/fill.py"]);
    let bytes = zipped(&[("SKILL.md", &sheet("Fills forms", "Ask first.")), ("b.txt", "b")]);
    let from = file("pdf-forms.zip", &bytes);
    let found = one(s.read(&from).unwrap());
    assert!(found.replaces && !found.same && found.skill.name == "pdf-forms");
    s.bring(&from, &["pdf-forms".into()]).unwrap();
    let now = s.get("pdf-forms").unwrap();
    assert!(now.on && now.text == "Ask first." && paths(&now) == ["b.txt"], "{now:?}");
    assert!(there(&lab) == ["pdf-forms"] && rules(&lab).is_empty());

    // A single file is enough.
    let text = "---\nname: Tea Time\ndescription: Brews\n---\nBoil.";
    let found = one(s.read(&file("C:\\Mine\\SKILL.md", text.as_bytes())).unwrap());
    assert_eq!((found.skill.name.as_str(), found.text.as_str()), ("tea-time", "Boil."));
}

#[test]
fn whatever_is_wrong_with_it_is_said_first() {
    let lab = Lab::empty();
    let s = &lab.skills;
    for (bytes, why) in [
        (zipped(&[("readme.md", "x"), ("skill.md", "x"), ("MY-SKILL.md", "x")]), "There is no skill in it."),
        (b"PK\x03\x04 but no more than that".to_vec(), "no zip file"),
        (vec![0x89, 0, 0, 1, 0xff, 2, 0], "neither a zip file nor a SKILL.md"),
    ] {
        let said = s.read(&file("a.zip", &bytes)).unwrap_err().to_string();
        assert!(said.contains(why), "{said}");
    }
    let tools = "---\ndescription: Asks for much\nallowed-tools: Bash(*), Read\n---\nx";
    let hides = sheet("Hides something", "Be kind.\u{e0041}\u{e0042}");
    let good = sheet("Good", "y");
    let bytes = zipped(&[
        ("broken/SKILL.md", "Only words."),
        ("nothing/SKILL.md", "---\nname: nothing\n---\nx"),
        ("tools/SKILL.md", tools),
        ("hides/SKILL.md", &hides),
        ("hides/more.md", "a\u{200b}b"),
        ("hides/data.txt", "a\u{200b}b"),
        ("middle/SKILL.md", &sheet("Hides less", "a\u{feff}b")),
        ("names/SKILL.md", &good),
        ("names/../../../evil.txt", "x"),
        ("names/con.txt", "x"),
        ("names/a:b.txt", "x"),
        ("names/ok/fine.txt", "x"),
        ("one/twin/SKILL.md", &good),
        ("two/twin/SKILL.md", &sheet("The other", "z")),
    ]);
    let from = file("a.zip", &bytes);
    let all = s.read(&from).unwrap();
    let get = |name: &str| all.iter().find(|f| f.skill.name == name).unwrap_or_else(|| panic!("{name}: {all:?}"));
    assert!(get("broken").skill.problem.as_ref().unwrap().contains("begin with a line of ---"));
    assert_eq!(get("broken").text, "Only words.");
    assert!(get("nothing").skill.problem.as_ref().unwrap().contains("does not say what it is for"));
    let warns = |name: &str| get(name).warnings.join(" ");
    assert!(warns("tools").contains("without asking you: Bash(*), Read. The app does not allow that."));
    assert!(
        warns("hides").contains("nobody can see. They can hide instructions: SKILL.md, more.md."),
        "{}",
        warns("hides")
    );
    let hidden: Vec<&str> = all.iter().filter(|f| f.hides).map(|f| f.skill.name.as_str()).collect();
    assert_eq!(hidden, ["hides", "middle"]);
    assert_eq!(paths(&get("names").skill), ["ok/fine.txt"]);
    assert!(warns("names").contains("stay out: ../../../evil.txt, con.txt, a:b.txt."), "{}", warns("names"));
    assert!(get("twin").skill.about == "Good" && warns("twin").contains("another one with this name"));
    assert_eq!(all.len(), 7);
    let said = s.bring(&from, &["broken".into()]).unwrap_err().to_string();
    assert!(said.contains("\"broken\" cannot come in."), "{said}");
    s.bring(&from, &["names".into(), "twin".into()]).unwrap();
    assert!(there(&lab) == ["names", "twin"] && !lab.folder.join("evil.txt").exists());

    // Emoji and some languages need signs that join letters. And many programs put an invisible one at the very beginning.
    let fine = "\u{feff}---\nname: fine\ndescription: Smiles\n---\n\u{1f468}\u{200d}\u{1f373} می\u{200c}خواهم";
    let fine = one(s.read(&file("fine.md", fine.as_bytes())).unwrap());
    assert!(fine.warnings.is_empty() && !fine.hides, "{fine:?}");
    // Too much of it.
    let many: Vec<(String, String)> = (0..=MOST_FILES).map(|n| (format!("big/{n}.txt"), String::new())).collect();
    let mut many: Vec<(&str, &str)> = many.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    many.push(("big/SKILL.md", &good));
    let found = one(s.read(&file("a.zip", &zipped(&many))).unwrap());
    assert!(found.skill.problem.unwrap().contains("more than 500 files"));
    many.remove(0);
    assert_eq!(one(s.read(&file("a.zip", &zipped(&many))).unwrap()).skill.problem, None);
}

#[test]
fn skills_come_out_of_a_folder_as_well() {
    let lab = Lab::empty();
    let s = &lab.skills;
    let from = lab.folder.join("from");
    write(from.join("tea").join(SHEET), &sheet("Brews tea", "Boil water."));
    write(from.join("tea").join("references").join("a.md"), "a");
    write(from.join("deep/er/cake").join(SHEET), &sheet("Bakes", "Use flour."));
    write(from.join("node_modules/x").join(SHEET), &sheet("Not meant", "x"));
    let read = |folder: &Path| -> Vec<String> {
        s.read(&Source::Folder(folder)).unwrap().into_iter().map(|f| f.skill.name).collect()
    };
    assert_eq!(read(&from), ["cake", "tea"]);
    // The folder of one skill is enough, too.
    assert_eq!(read(&from.join("tea")), ["tea"]);
    s.bring(&Source::Folder(&from), &["tea".into()]).unwrap();
    assert_eq!(paths(&s.get("tea").unwrap()), ["references/a.md"]);
    let found = s.read(&Source::Folder(&from)).unwrap();
    assert!(!found[0].replaces && found[1].same);
    assert!(s.read(&Source::Folder(&lab.folder.join("nowhere"))).is_err());
    let empty = lab.folder.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(s.read(&Source::Folder(&empty)).unwrap_err().to_string().contains("no skill in it"));
    // Whoever picks a folder far too high up is told so, and does not wait.
    let high = lab.folder.join("high");
    write(high.join("z/tea").join(SHEET), &sheet("Brews tea", "Boil water."));
    assert_eq!(read(&high), ["tea"]);
    for n in 0..300 {
        std::fs::write(high.join(format!("{n}.txt")), "").unwrap();
    }
    assert!(s.read(&Source::Folder(&high)).unwrap_err().to_string().contains("too much in this folder"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        // Programs that share skills with each other link to them. Deeper links are not followed.
        let shared = lab.folder.join("shared");
        write(shared.join("bread").join(SHEET), &sheet("Bakes bread", "x"));
        symlink(shared.join("bread"), from.join("bread")).unwrap();
        symlink(shared.join("bread"), from.join("deep/bread-too")).unwrap();
        symlink(&from, from.join("deep/round")).unwrap();
        assert_eq!(read(&from), ["bread", "cake", "tea"]);
    }
}

#[test]
fn what_is_given_away_comes_in_elsewhere_as_it_was() {
    let (here, elsewhere) = (Lab::empty(), Lab::empty());
    own(
        &here,
        "tea",
        "Brews: tea",
        "Boil water.\n\n```\nnot a head\n---\n```",
        &[("scripts/a b/ü.py", "1"), ("x.txt", "")],
    );
    own(&here, "cake", "Bakes", "Use flour.", &[]);
    here.skills.switch("cake", false).unwrap();
    let (name, all) = here.skills.pack(&[]).unwrap();
    assert_eq!(name, "skills.zip");
    let from = file(&name, &all);
    let found = elsewhere.skills.read(&from).unwrap();
    let wanted: Vec<String> = found.iter().map(|f| f.skill.name.clone()).collect();
    assert_eq!(wanted, ["cake", "tea"]);
    assert_eq!(elsewhere.skills.bring(&from, &wanted).unwrap(), wanted);
    for (a, b) in here.skills.own().iter().zip(elsewhere.skills.own()) {
        assert_eq!((a.mark().unwrap(), &a.text, &a.files), (b.mark().unwrap(), &b.text, &b.files));
    }
    assert!(here.skills.read(&from).unwrap().iter().all(|f| f.same));
    let (name, one) = here.skills.pack(&["tea".into()]).unwrap();
    assert!(name == "tea.zip" && one.len() < all.len());
    assert!(here.skills.pack(&["../tea".into()]).is_err());
}

#[test]
fn a_change_that_was_cut_off_is_put_right_at_the_next_start() {
    let lab = Lab::empty();
    own(&lab, "cake", "Bakes", "Use flour.", &[]);
    let place = |folder: &str| lab.folder.join(FOLDER).join(folder).join(SHEET);
    // The new one was not written to its end, and the old one had been moved away already.
    write(place(".new-tea"), "---\nname: tea\n");
    write(place(".old-tea"), &sheet("Brews tea", "Boil water."));
    // Here the new one had taken its place.
    write(place(".old-cake"), &sheet("Bakes", "Use sugar."));
    // This one was on its way out.
    write(place(".gone-skill_1"), &sheet("Sleeps", "x"));
    write(place(".mine"), "Not from the app");
    let again = lab.start_again();
    assert_eq!(there(&lab), [".mine", "cake", "tea"]);
    let all = again.skills.own();
    assert_eq!(all.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["Use flour.", "Boil water."]);
}
