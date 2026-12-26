//! Tools that reach into the engine itself: other agents, the free allowances, long documents, the user.

use crate::card::{PLAN, State, Step, finished, plan_in};
use crate::crew::{Crew, Exact, Form, key};
use crate::gateway::Order;
use crate::kits::Kits;
use crate::quota::amount;
use crate::results::{self, READ_ON};
use crate::tasks::{NewTask, Task, TaskSpec};
use crate::toolbox::{Helper, Offer, Scope, Work};
use domain::chat::{ChatRequest, Message, ToolCall};
use domain::task::{Complexity, TaskKind, TaskStatus};
use domain::tokens::estimate_text;
use serde_json::{Value, json};
use std::sync::Arc;
use tools::{Access, Category, Failure, Output, Plan, SideEffect, document_text, middle_cut};

fn object(required: &[&str], properties: Value) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

fn offer(name: &str, title: &str, about: &str, category: Category, input: Value) -> Offer {
    Offer {
        name: name.into(),
        title: title.into(),
        description: about.into(),
        category,
        access: Access::Free,
        side_effect: SideEffect::None,
        timeout_ms: 600_000,
        idempotent: true,
        needs_project: false,
        returns: "Text.".into(),
        source: "built in".into(),
        input,
    }
}

fn own(e: store::Error) -> Failure {
    Failure::failed(e.to_string())
}

fn words(args: &Value, name: &str) -> Vec<String> {
    args[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

// The team ------------------------------------------------------------------------------------------

/// Lets an agent give parts of its work to others.
pub struct Team(pub Arc<Crew>);

fn task_form(kits: &Kits) -> Value {
    let roles: Vec<&str> = kits.roles.iter().map(|r| r.id.as_str()).collect();
    let about: Vec<String> = kits.roles.iter().map(|r| format!("{}: {}", r.id, r.title)).collect();
    object(
        &["role", "title", "objective"],
        json!({
            "role": { "type": "string", "enum": roles, "description": format!("Who does it. {}", about.join(", ")) },
            "title": { "type": "string", "description": "What it is, in a few words." },
            "objective": { "type": "string", "minLength": 12, "description": "The whole task. The agent knows nothing else, so name files, interfaces and the result you need." },
            "files": { "type": "array", "items": { "type": "string" }, "description": "Files it will create or change." },
            "done_when": { "type": "array", "items": { "type": "string" }, "description": "How to check that it is finished." }
        }),
    )
}

impl Team {
    fn new_task(&self, args: &Value, scope: &Scope) -> NewTask {
        let kits = &self.0.desk.words().kits;
        let role = args["role"].as_str().unwrap_or("thinker");
        NewTask {
            key: key("task"),
            role: role.into(),
            title: args["title"].as_str().unwrap_or("Task").chars().take(120).collect(),
            objective: args["objective"].as_str().unwrap_or("").into(),
            depth: scope.depth + 1,
            parent: scope.task_id.clone(),
            spec: TaskSpec {
                done_when: words(args, "done_when"),
                files: self.0.names(&words(args, "files")),
                writes: kits.role(role).is_some_and(|r| r.writes),
            },
            ..Default::default()
        }
    }

    async fn give(&self, list: Vec<NewTask>, wait: bool) -> tools::Result<Output> {
        let crew = &self.0;
        let most = crew.desk.settings.get().agents.children as usize;
        let there = crew.tasks.of_run(&crew.run_id).map_err(own)?.iter().filter(|t| !t.key.starts_with('~')).count();
        if there + list.len() > most {
            return Err(Failure::refused(format!(
                "A run may have {most} tasks, and there are {there} already. Do the rest yourself."
            )));
        }
        let tasks = crew.tasks.add(&crew.run_id, &list).map_err(own)?;
        let mut set = tokio::task::JoinSet::new();
        for t in &tasks {
            let (crew, id) = (crew.clone(), t.id.clone());
            let work = async move { crew.perform(&id).await.map(|_| ()) };
            if wait {
                set.spawn(work);
            } else {
                tokio::spawn(work);
            }
        }
        if !wait {
            let list: Vec<String> = tasks.iter().map(|t| format!("{}  {}", t.id, t.title)).collect();
            return Ok(Output::new(
                "Started",
                format!("Started. Use check_progress to see how it goes.\n{}", list.join("\n")),
            ));
        }
        while set.join_next().await.is_some() {}
        let all = crew.tasks.of_run(&crew.run_id).map_err(own)?;
        let done: Vec<&Task> = all.iter().filter(|t| tasks.iter().any(|n| n.id == t.id)).collect();
        let good = done.iter().filter(|t| t.status == TaskStatus::Completed).count();
        let text = done.iter().map(|t| report(t)).collect::<Vec<_>>().join("\n\n");
        Ok(Output::new(format!("{good} of {} tasks finished", done.len()), text))
    }
}

/// A task as another agent gets to see it.
pub fn report(t: &Task) -> String {
    let mut out = format!("## {} ({}, {})\n", t.title, t.id, t.status.as_str().to_lowercase().replace('_', " "));
    match &t.output {
        Some(o) => {
            out.push_str(&middle_cut(o.report.trim(), 8_000));
            if !o.files.is_empty() {
                out.push_str(&format!("\nFiles it changed: {}", o.files.join(", ")));
            }
            if let Some(why) = &o.limited {
                out.push_str(&format!("\nNot finished: {why}"));
            }
        }
        None => out.push_str(t.error.as_deref().unwrap_or("No report yet.")),
    }
    out
}

pub fn review_form() -> Form {
    Form {
        tool: "submit_review",
        title: "Hand over the check",
        about: "Hands over what you found. This ends your work.",
        schema: object(
            &["ok", "problems"],
            json!({
                "ok": { "type": "boolean", "description": "True only if there is no real fault." },
                "problems": { "type": "array", "description": "The faults. Empty if there are none.", "items": object(
                    &["what", "how"],
                    json!({ "what": { "type": "string", "description": "What is wrong, and where." },
                            "how": { "type": "string", "description": "How to put it right." } })) }
            }),
        ),
        check: Arc::new(|v| {
            let none = v["problems"].as_array().is_none_or(Vec::is_empty);
            if v["ok"] == false && none { Err("It says that something is wrong, but not what.".into()) } else { Ok(()) }
        }),
    }
}

/// Every tool of the engine itself, for the list the user sees.
pub fn known(kits: &Kits) -> Vec<Offer> {
    let mut all = team(kits);
    all.extend(house());
    all.push(results::offer());
    all.extend(crate::library::offers());
    all.extend(crate::brain::notebook::offers());
    all.push(crate::context::attachment_offer(&[]));
    all.push(crate::skills::offer(&[], true, true));
    all
}

fn team(kits: &Kits) -> Vec<Offer> {
    let one = task_form(kits);
    let mut background = one.clone();
    background["properties"]["background"] =
        json!({ "type": "boolean", "description": "True: do not wait for it. Ask later with check_progress." });
    let agents = Category::Agents;
    let ids = json!({ "task_ids": { "type": "array", "minItems": 1, "items": { "type": "string" }, "description": "The ids of the tasks." } });
    vec![
        offer(
            "delegate_task",
            "Give a task to another agent",
            "Gives a part of the work to another agent with its own memory and returns its report. Worth it for parts that need a lot of reading or are clearly separate, not for small things.",
            agents,
            background,
        ),
        offer(
            "delegate_parallel",
            "Give tasks to several agents",
            "Gives separate parts of the work to several agents that work at the same time, and returns all their reports. No two of them may change the same file.",
            agents,
            object(&["tasks"], json!({ "tasks": { "type": "array", "minItems": 2, "maxItems": 8, "items": one } })),
        ),
        offer(
            "check_progress",
            "See how far the tasks are",
            "Lists the tasks of this run and their state.",
            agents,
            object(&[], json!({})),
        ),
        offer(
            "cancel_task",
            "Stop a task",
            "Stops a task that is not needed any more.",
            agents,
            object(&["task_id"], json!({ "task_id": { "type": "string", "description": "The id of the task." } })),
        ),
        offer(
            "merge_results",
            "Get the reports",
            "Returns the full reports of finished tasks together, so that you can put them into one result.",
            agents,
            object(&["task_ids"], ids),
        ),
        offer(
            "review_result",
            "Have a result checked",
            "Has another agent check a result against what was asked for. Returns the faults it found.",
            agents,
            object(
                &["asked", "result"],
                json!({ "asked": { "type": "string", "description": "What was asked for." },
                            "result": { "type": "string", "description": "The result, or the names of the files it is in." } }),
            ),
        ),
    ]
}

impl Helper for Team {
    fn offers(&self, _: &Scope) -> Vec<Offer> {
        team(&self.0.desk.words().kits)
    }

    fn plan(&self, name: &str, args: &Value, _: &Scope) -> tools::Result<Plan> {
        let title = |v: &Value| v["title"].as_str().unwrap_or("").to_string();
        let what = match name {
            "delegate_task" => format!("Give a task to another agent: {}", title(args)),
            "delegate_parallel" => {
                let list: Vec<String> = args["tasks"].as_array().into_iter().flatten().map(title).collect();
                format!("Give tasks to {} agents: {}", list.len(), list.join(", "))
            }
            "check_progress" => "See how far the tasks are".into(),
            "cancel_task" => "Stop a task".into(),
            "merge_results" => "Collect the reports".into(),
            _ => "Have a result checked".into(),
        };
        Ok(Plan::new(Access::Free, what))
    }

    fn run<'a>(&'a self, name: &'a str, args: &'a Value, _: &'a Plan, scope: &'a Scope) -> Work<'a> {
        let crew = &self.0;
        Box::pin(async move {
            match name {
                "delegate_task" => self.give(vec![self.new_task(args, scope)], args["background"] != true).await,
                "delegate_parallel" => {
                    let list: Vec<NewTask> =
                        args["tasks"].as_array().into_iter().flatten().map(|t| self.new_task(t, scope)).collect();
                    let mut files: Vec<String> = list.iter().flat_map(|t| t.spec.files.clone()).collect();
                    let before = files.len();
                    files.sort();
                    files.dedup();
                    if files.len() < before {
                        return Err(Failure::invalid(
                            "Two of these tasks name the same file. Put them into one task, or give them one after the other.",
                        ));
                    }
                    self.give(list, true).await
                }
                "check_progress" => {
                    let all = crew.tasks.of_run(&crew.run_id).map_err(own)?;
                    let list: Vec<String> = all
                        .iter()
                        .filter(|t| Some(&t.id) != scope.task_id.as_ref())
                        .map(|t| format!("{}  {}  {}", t.id, t.status, t.title))
                        .collect();
                    let text = if list.is_empty() { "There are no tasks.".into() } else { list.join("\n") };
                    Ok(Output::new(format!("{} tasks", list.len()), text))
                }
                "cancel_task" => {
                    let id = args["task_id"].as_str().unwrap_or("");
                    let t = crew.tasks.get(id).map_err(own)?;
                    if t.run_id != crew.run_id {
                        return Err(Failure::refused("This task belongs to another run."));
                    }
                    if !crew.stop_task(id) {
                        crew.tasks.set(id, TaskStatus::Cancelled, None).map_err(own)?;
                    }
                    Ok(Output::new(format!("Stopped {}", t.title), "It is stopped."))
                }
                "merge_results" => {
                    let ids = words(args, "task_ids");
                    let all = crew.tasks.of_run(&crew.run_id).map_err(own)?;
                    let text: Vec<String> = all.iter().filter(|t| ids.contains(&t.id)).map(report).collect();
                    Ok(Output::new(format!("{} reports", text.len()), text.join("\n\n")))
                }
                _ => {
                    let (asked, result) = (args["asked"].as_str().unwrap_or(""), args["result"].as_str().unwrap_or(""));
                    let text = crew.desk.words().texts.fill(
                        "review",
                        &[("goal", &crew.goal), ("asked", asked), ("reports", result), ("evidence", "")],
                    );
                    let new = NewTask {
                        key: key("~check"),
                        role: "reviewer".into(),
                        title: "Check a result".into(),
                        objective: asked.into(),
                        depth: scope.depth + 1,
                        parent: scope.task_id.clone(),
                        ..Default::default()
                    };
                    let task = crew.tasks.add(&crew.run_id, &[new]).map_err(own)?.remove(0);
                    crew.tasks.set(&task.id, TaskStatus::Running, None).map_err(own)?;
                    let duty = crew.desk.words().kits.role("reviewer").map(|r| r.duty.clone()).unwrap_or_default();
                    let done = crew
                        .exact(Exact {
                            task_id: task.id.clone(),
                            purpose: "review",
                            role: duty,
                            notes: vec![],
                            before: vec![],
                            question: text,
                            kits: vec!["look".into(), "check".into()],
                            kind: TaskKind::Review,
                            other_than: vec![],
                            form: review_form(),
                        })
                        .await;
                    let status = if done.is_ok() { TaskStatus::Completed } else { TaskStatus::Failed };
                    crew.end_task(&task.id, status, None).map_err(|e| Failure::failed(e.message))?;
                    let (value, _) = done.map_err(|e| Failure::failed(e.message))?;
                    let problems = problems(&value);
                    let text = if problems.is_empty() { "No faults found.".to_string() } else { problems.join("\n") };
                    Ok(Output::new(format!("{} faults found", problems.len()), text))
                }
            }
        })
    }
}

pub fn problems(review: &Value) -> Vec<String> {
    let text = |p: &Value, k: &str| p[k].as_str().unwrap_or("").trim().to_string();
    let list = review["problems"].as_array().into_iter().flatten();
    if review["ok"] == true {
        vec![]
    } else {
        list.map(|p| format!("- {} → {}", text(p, "what"), text(p, "how"))).collect()
    }
}

// The house -----------------------------------------------------------------------------------------

/// What every agent can ask the app itself.
pub struct House(pub Arc<Crew>);

fn house() -> Vec<Offer> {
    let mut document = offer(
        "summarize_document",
        "Sum up a document",
        "Sums up a long file of the project (text, PDF, Word, Excel, PowerPoint) without you having to read all of it.",
        Category::Documents,
        object(
            &["path"],
            json!({ "path": { "type": "string", "description": "The file." },
                        "focus": { "type": "string", "description": "What matters to you in it." } }),
        ),
    );
    document.access = Access::Read;
    document.needs_project = true;
    let step = object(
        &["text", "state"],
        json!({ "text": { "type": "string", "description": "The step, in a few words." },
                    "state": { "type": "string", "enum": ["todo", "doing", "done"], "description": "A step is done when you have checked that it is." } }),
    );
    vec![
        document,
        offer(
            PLAN,
            "Keep the plan",
            "Keeps your plan for a longer job. The user sees it, and it is there for whoever carries the work on. Use it at the start of a job of more than three steps, and again whenever a step is done, the last one too, or the plan changes. Send the whole plan every time. Small jobs need none.",
            Category::Utilities,
            object(
                &["steps"],
                json!({ "steps": { "type": "array", "minItems": 1, "maxItems": 40, "items": step, "description": "All steps, also those that are done." },
                            "decisions": { "type": "array", "items": { "type": "string" }, "description": "What was decided since the last time, and why. Leave it out if there is nothing new." } }),
            ),
        ),
        offer(
            "check_quota",
            "See what is left",
            "Shows what is left of the free allowances and when they come back.",
            Category::Utilities,
            object(&[], json!({})),
        ),
        offer(
            "request_approval",
            "Ask the user",
            "Asks the user a question that can be answered with yes or no, and waits for the answer. For decisions that are theirs, such as a change of plan. Tools that need a yes ask by themselves.",
            Category::Utilities,
            object(
                &["question"],
                json!({ "question": { "type": "string", "description": "A question that yes or no answers." },
                            "reason": { "type": "string", "description": "What the user has to know to decide." } }),
            ),
        ),
    ]
}

impl Helper for House {
    fn offers(&self, scope: &Scope) -> Vec<Offer> {
        // Whoever does one task of a plan needs none of its own.
        let own = house().into_iter().filter(|o| o.name != PLAN || scope.task_id.is_none());
        own.chain([results::offer()]).collect()
    }

    fn plan(&self, name: &str, args: &Value, scope: &Scope) -> tools::Result<Plan> {
        Ok(match name {
            "summarize_document" => {
                let w = scope.workspace.as_ref().ok_or_else(|| Failure::refused("There is no project folder."))?;
                let path = w.existing(args["path"].as_str().unwrap_or(""))?;
                let mut plan = Plan::new(Access::Read, format!("Sum up {}", w.show(&path)));
                if tools::path::may_hold_secrets(&path) {
                    plan.risk = Some(
                        "This file may hold passwords or keys. Its text would be sent to the provider of a model."
                            .into(),
                    );
                }
                plan
            }
            "request_approval" => {
                let mut plan = Plan::new(Access::Free, args["question"].as_str().unwrap_or("").to_string());
                plan.risk = Some(
                    args["reason"]
                        .as_str()
                        .filter(|r| !r.is_empty())
                        .unwrap_or("The agent needs your decision.")
                        .into(),
                );
                plan
            }
            PLAN => {
                let plan = plan_of(args);
                if plan.is_empty() {
                    return Err(Failure::invalid(
                        "The plan has no steps. Send every step with its text and its state.",
                    ));
                }
                Plan::new(Access::Free, format!("The plan: {} of {} steps done", finished(&plan), plan.len()))
            }
            READ_ON => Plan::new(Access::Free, format!("Read on: {}", self.said(args, scope)?.what)),
            _ => Plan::new(Access::Free, "See what is left of the free allowances"),
        })
    }

    fn run<'a>(&'a self, name: &'a str, args: &'a Value, _: &'a Plan, scope: &'a Scope) -> Work<'a> {
        Box::pin(async move {
            match name {
                "request_approval" => Ok(Output::new("The user said yes", "The user said yes.")),
                "check_quota" => self.quota(),
                PLAN => {
                    let plan = plan_of(args);
                    let next = plan.iter().find(|s| s.state != State::Done);
                    let text = next.map_or("The plan is kept. All its steps are done.".to_string(), |s| {
                        format!("The plan is kept. Next: {}", s.text)
                    });
                    Ok(Output::new("", text))
                }
                READ_ON => {
                    let said = self.said(args, scope)?;
                    let (what, text) = results::part(&said.text, args)?;
                    Ok(Output { untrusted: said.untrusted, ..Output::new(what, text) })
                }
                _ => self.summarize(args, scope).await,
            }
        })
    }
}

fn plan_of(args: &Value) -> Vec<Step> {
    let call = ToolCall { id: String::new(), name: PLAN.into(), arguments: args.to_string() };
    plan_in(&[Message { tool_calls: vec![call], ..Message::assistant("") }])
}

impl House {
    fn said(&self, args: &Value, scope: &Scope) -> tools::Result<results::Said> {
        let id = args["id"].as_str().unwrap_or("").trim();
        let said = self.0.said(id, scope).map_err(own)?;
        said.ok_or_else(|| {
            Failure::invalid(format!("Nothing here has the id \"{id}\". The id stands below the result."))
        })
    }

    fn quota(&self) -> tools::Result<Output> {
        let desk = &self.0.desk;
        let mut lines = Vec::new();
        for a in desk.registry.accounts().map_err(own)? {
            let name = desk.registry.profile(&a.provider_id).map_or_else(|_| a.provider_id.clone(), |p| p.name.clone());
            let levels = desk.quotas.account_levels(&a.id).map_err(own)?;
            let list: Vec<String> = levels
                .iter()
                .filter_map(|l| Some(format!("{} of {} {}", amount(l.remaining?), amount(l.limit?), l.label)))
                .collect();
            let text = if list.is_empty() { "no limits known".into() } else { list.join("; ") };
            lines.push(format!("{name}: {text}"));
        }
        let text = if lines.is_empty() { "No provider is connected.".into() } else { lines.join("\n") };
        Ok(Output::new("Free allowances", text))
    }

    /// Short documents in one go, long ones in parts whose summaries are then summed up.
    async fn summarize(&self, args: &Value, scope: &Scope) -> tools::Result<Output> {
        const PART: usize = 60_000;
        const MOST_PARTS: usize = 8;
        let w = scope.workspace.clone().ok_or_else(|| Failure::refused("There is no project folder."))?;
        let path = w.existing(args["path"].as_str().unwrap_or(""))?;
        let shown = w.show(&path);
        let name = shown.clone();
        let text = tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(&path).map_err(|e| Failure::failed(e.to_string()))?;
            document_text(&name, bytes)
        })
        .await
        .map_err(|e| Failure::failed(e.to_string()))??;
        let focus = args["focus"].as_str().filter(|f| !f.is_empty());
        let focus = focus.map_or(String::new(), |f| format!("What matters most: {f}"));
        let mut parts = Vec::new();
        let mut rest = text.as_str();
        while !rest.is_empty() && parts.len() < MOST_PARTS {
            let mut at = rest.len().min(PART);
            while !rest.is_char_boundary(at) {
                at -= 1;
            }
            let at =
                if at < rest.len() { rest[..at].rfind("\n\n").filter(|n| *n > PART / 2).unwrap_or(at) } else { at };
            parts.push(&rest[..at]);
            rest = &rest[at..];
        }
        let (count, whole) = (parts.len(), rest.is_empty());
        let mut notes = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let title = if count > 1 { format!("Part {} of {count} of {shown}", i + 1) } else { shown.clone() };
            notes.push(self.short(&format!("{title}:\n\n{part}"), &focus, scope).await?);
        }
        let mut out = match notes.len() {
            0 => "The document is empty.".to_string(),
            1 => notes.remove(0),
            _ => {
                self.short(&format!("Summaries of the parts of {shown}:\n\n{}", notes.join("\n\n")), &focus, scope)
                    .await?
            }
        };
        if !whole {
            out.push_str(&format!(
                "\n[Only the first {} characters were read. The document is longer.]",
                PART * MOST_PARTS
            ));
        }
        Ok(Output { untrusted: true, ..Output::new(format!("Summed up {shown}"), out) })
    }

    async fn short(&self, text: &str, focus: &str, scope: &Scope) -> tools::Result<String> {
        let crew = &self.0;
        let system = crew.desk.words().texts.fill("summarize_document", &[("focus", focus)]);
        let request = ChatRequest {
            messages: vec![Message::system(system), Message::user(text)],
            max_output_tokens: Some((estimate_text(text) / 4).clamp(300, 1_500)),
            ..Default::default()
        };
        let mut job = crew.job(TaskKind::Extraction, Complexity::Low);
        job.background = job.only.is_empty();
        let mut order = Order::new(request, job, "summary");
        order.run_id.clone_from(&scope.run_id);
        order.task_id.clone_from(&scope.task_id);
        order.conversation_id.clone_from(&scope.conversation_id);
        order.quiet = true;
        order.wait = crew.wait;
        order.cancel = scope.cancel.clone();
        let answer = crew.desk.gateway.ask(order, &|_| {}).await.map_err(|e| Failure::failed(e.message))?;
        let usage = answer.response.usage;
        crew.control.used(answer.attempts, usage.input_tokens.unwrap_or(0) + usage.output_tokens.unwrap_or(0));
        Ok(answer.response.message.text().trim().to_string())
    }
}
