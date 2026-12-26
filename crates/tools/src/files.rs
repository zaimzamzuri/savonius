//! Reading and changing files. Every change keeps the old version, so that the user can take it back.

use crate::patch::{Edit, apply, counts, diff};
use crate::path::{A_MOMENT, explain, is_for_secrets, may_hold_secrets, move_to};
use crate::search::{Query, find, list, search, size};
use crate::{Access, Change, Ctx, Failure, FailureKind, Output, Plan, Result, hash, text_of};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

const MAX_READ: u64 = 20 * 1024 * 1024;
/// A deleted folder is kept too, up to this size.
const MAX_KEEP: u64 = 100 * 1024 * 1024;
const MAX_KEEP_FILES: usize = 2_000;
pub const GIVES_AWAY: &str =
    "This file may hold passwords or keys. Its text would be sent to the provider of the model.";

fn read_bytes(path: &Path, shown: &str) -> Result<Vec<u8>> {
    let meta = fs::metadata(path).map_err(|e| Failure::failed(format!("\"{shown}\" could not be read: {e}")))?;
    if meta.is_dir() {
        return Err(Failure::invalid(format!("\"{shown}\" is a folder. Use list_directory.")));
    }
    if meta.len() > MAX_READ {
        return Err(Failure::invalid(format!(
            "\"{shown}\" is {}, which is too large to read. Use search_in_files.",
            size(meta.len())
        )));
    }
    fs::read(path).map_err(|e| Failure::failed(format!("\"{shown}\" could not be read: {e}")))
}

/// Text in the encodings that editors write. None for anything else.
pub fn decode(bytes: &[u8]) -> Option<String> {
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => Some(String::from_utf8_lossy(rest).into_owned()),
        [0xFF, 0xFE, rest @ ..] => Some(utf16(rest, u16::from_le_bytes)),
        [0xFE, 0xFF, rest @ ..] => Some(utf16(rest, u16::from_be_bytes)),
        _ if bytes.iter().take(8_000).any(|b| *b == 0) => None,
        _ => Some(match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            // Old Western files: every byte is a letter.
            Err(_) => bytes.iter().map(|b| *b as char).collect(),
        }),
    }
}

fn utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.as_chunks().0.iter().map(|p| read(*p)).collect();
    String::from_utf16_lossy(&units)
}

fn read_text(path: &Path, shown: &str) -> Result<String> {
    let bytes = read_bytes(path, shown)?;
    decode(&bytes).ok_or_else(|| {
        Failure::invalid(format!(
            "\"{shown}\" is not a text file ({}). For a PDF or an Office file use extract_text.",
            size(bytes.len() as u64)
        ))
    })
}

/// The text before a change, only if it can be written back the same way.
fn editable(path: &Path, shown: &str) -> Result<String> {
    let bytes = read_bytes(path, shown)?;
    String::from_utf8(bytes)
        .map_err(|_| Failure::invalid(format!("\"{shown}\" is not plain UTF-8 text, so changing it could damage it.")))
}

/// First a complete copy next to the file, then one swap: a crash leaves the old file or the new one, never half of it.
pub fn write_whole(path: &Path, shown: &str, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().ok_or_else(|| Failure::invalid("This path has no folder."))?;
    fs::create_dir_all(folder).map_err(|e| Failure::failed(explain(&e, folder, shown)))?;
    let temporary = folder.join(format!(".{}.tmp", domain::ids::new_id("write")));
    let result = fs::write(&temporary, bytes).and_then(|()| {
        if let Ok(old) = fs::metadata(path) {
            // Keeps, for example, the mark that a script may be run.
            let _ = fs::set_permissions(&temporary, old.permissions());
        }
        move_to(&temporary, path, A_MOMENT)
    });
    result.map_err(|e| {
        let _ = fs::remove_file(&temporary);
        Failure::failed(explain(&e, path, shown))
    })
}

fn stamp(path: &Path) -> String {
    fs::read(path).map(|b| hash(&b)).unwrap_or_else(|_| "none".into())
}

fn edits(args: &Value) -> Result<Vec<Edit>> {
    serde_json::from_value(args["edits"].clone())
        .map_err(|e| Failure::invalid(format!("The edits cannot be read: {e}")))
}

fn lines(text: &str) -> String {
    let n = text.lines().count();
    if n == 1 { "1 line".into() } else { format!("{n} lines") }
}

pub fn plan(name: &str, args: &Value, ctx: &Ctx) -> Result<Plan> {
    let w = ctx.workspace()?;
    let given = text_of(args, "path");
    Ok(match name {
        "list_directory" | "search_files" | "search_in_files" => {
            let shown = w.show(&w.existing(given)?);
            let place = if shown == "." { "the project".to_string() } else { shown };
            let what = match name {
                "list_directory" => format!("List {place}"),
                "search_files" => format!("Find \"{}\" in {place}", text_of(args, "pattern")),
                _ => format!("Search \"{}\" in {place}", text_of(args, "query")),
            };
            Plan::new(Access::Read, what)
        }
        "read_file" => {
            let path = w.existing(given)?;
            let shown = w.show(&path);
            let mut plan = Plan::new(Access::Read, format!("Read {shown}"));
            if may_hold_secrets(&path) {
                plan.risk = Some(GIVES_AWAY.into());
            }
            plan.about = vec![shown];
            plan
        }
        "write_file" => {
            let path = w.target(given)?;
            let shown = w.show(&path);
            let content = text_of(args, "content");
            if path.is_dir() {
                return Err(Failure::invalid(format!("\"{shown}\" is a folder.")));
            }
            let mut plan = Plan::new(Access::Write, format!("Create {shown} ({})", lines(content)));
            let before = if path.exists() {
                Some(fs::read(&path).map_err(|e| Failure::failed(format!("\"{shown}\" could not be read: {e}")))?)
            } else {
                None
            };
            let old = before.as_deref().and_then(decode).unwrap_or_default();
            if before.is_some() {
                let (plus, minus) = counts(&old, content);
                plan.summary = format!("Write {shown} (+{plus} −{minus} lines)");
            }
            plan.details = json!({ "path": shown, "diff": diff(&old, content, &shown), "new": before.is_none() });
            plan.stamp = Some(stamp(&path));
            plan.about = vec![shown];
            plan
        }
        "apply_patch" => {
            let path = w.existing(given)?;
            let path = w.target(&w.show(&path))?;
            let shown = w.show(&path);
            let old = editable(&path, &shown)?;
            let new = patched(&path, &old, args)?;
            let (plus, minus) = counts(&old, &new);
            let mut plan = Plan::new(Access::Write, format!("Change {shown} (+{plus} −{minus} lines)"));
            if may_hold_secrets(&path) {
                plan.risk = Some(
                    "This file may hold passwords or keys, and whether the change fits already says something about them."
                        .into(),
                );
            }
            plan.details = json!({ "path": shown, "diff": diff(&old, &new, &shown), "new": false });
            plan.stamp = Some(hash(old.as_bytes()));
            plan.about = vec![shown];
            plan
        }
        "create_directory" => {
            let shown = w.show(&w.target(given)?);
            Plan { about: vec![shown.clone()], ..Plan::new(Access::Write, format!("Create the folder {shown}")) }
        }
        "move_file" => {
            let from = w.existing(text_of(args, "from"))?;
            w.target(&w.show(&from))?;
            let to = w.target(text_of(args, "to"))?;
            if to.exists() {
                return Err(Failure::invalid(format!("There is already something at \"{}\".", w.show(&to))));
            }
            if to.starts_with(&from) {
                return Err(Failure::invalid("A folder cannot be moved into itself."));
            }
            let (a, b) = (w.show(&from), w.show(&to));
            let mut plan = Plan::new(Access::Write, format!("Move {a} to {b}"));
            let loses_its_mark = if from.is_dir() {
                is_for_secrets(&from) && !is_for_secrets(&to)
            } else {
                may_hold_secrets(&from) && !may_hold_secrets(&to)
            };
            if loses_its_mark {
                plan.risk = Some(format!(
                    "{a} may hold passwords or keys. As {b} it looks like any other file, and a model could read it without a question."
                ));
            }
            plan.about = vec![a, b];
            plan
        }
        "delete_file" => {
            // The link itself, not what it points to, so the path is checked as a place to write.
            let path = w.target(given)?;
            let shown = w.show(&path);
            let meta = path
                .symlink_metadata()
                .map_err(|_| Failure::new(FailureKind::NotFound, format!("\"{shown}\" does not exist.")))?;
            let mut plan = Plan::new(Access::Delete, format!("Delete {shown}"));
            plan.about = vec![shown.clone()];
            if meta.is_dir() {
                let (files, bytes) = weigh(&path);
                if files > 0 && args["recursive"] != true {
                    return Err(Failure::invalid(format!(
                        "\"{shown}\" is not empty ({files} files). Set recursive to delete it with everything in it."
                    )));
                }
                if files > MAX_KEEP_FILES || bytes > MAX_KEEP {
                    return Err(Failure::refused(format!(
                        "\"{shown}\" holds {files} files ({}), too much to keep a copy of. Ask the user to delete it.",
                        size(bytes)
                    )));
                }
                plan.summary = format!("Delete the folder {shown} with {files} files ({})", size(bytes));
                if files > 0 {
                    plan.risk = Some(format!("Deletes a folder with {files} files."));
                }
            } else if meta.len() > MAX_KEEP {
                return Err(Failure::refused(format!(
                    "\"{shown}\" is {}, too much to keep a copy of. Ask the user to delete it.",
                    size(meta.len())
                )));
            }
            plan
        }
        _ => return Err(Failure::invalid("unknown file tool")),
    })
}

/// The text after the edits. What a file with passwords has instead of the words that were looked for stays a secret.
fn patched(path: &Path, old: &str, args: &Value) -> Result<String> {
    apply(old, &edits(args)?).map_err(|why| {
        Failure::invalid(if may_hold_secrets(path) {
            "The edits do not fit this file. Nothing more is said about it, because it may hold passwords or keys. Ask the user, or read it first."
                .to_string()
        } else {
            why
        })
    })
}

/// Everything below a folder, also what a search leaves out.
fn weigh(path: &Path) -> (usize, u64) {
    let mut total = (0, 0);
    for entry in fs::read_dir(path).into_iter().flatten().flatten() {
        let Ok(meta) = entry.path().symlink_metadata() else { continue };
        if meta.is_dir() {
            let (n, b) = weigh(&entry.path());
            total = (total.0 + n, total.1 + b);
        } else {
            total = (total.0 + 1, total.1 + meta.len());
        }
        if total.0 > MAX_KEEP_FILES * 2 {
            break;
        }
    }
    total
}

fn keep(ctx: &Ctx, shown: &str, bytes: &[u8]) -> Result<String> {
    ctx.keep
        .keep(shown, "application/octet-stream", bytes)
        .map_err(|e| Failure::failed(format!("The old version could not be kept, so nothing was changed: {e}")))
}

/// The plan was made for one state of the file. Somebody may have saved it in the editor since.
fn unchanged(plan: &Plan, path: &Path, shown: &str) -> Result<()> {
    if plan.stamp.as_deref().is_some_and(|s| s != stamp(path)) {
        return Err(Failure::failed(format!("\"{shown}\" changed in the meantime. Read it again.")));
    }
    Ok(())
}

pub fn run(name: &str, args: &Value, plan: &Plan, ctx: &Ctx) -> Result<Output> {
    let w = ctx.workspace()?;
    let given = text_of(args, "path");
    match name {
        "list_directory" => {
            let path = w.existing(given)?;
            if !path.is_dir() {
                return Err(Failure::invalid(format!("\"{}\" is a file. Use read_file.", w.show(&path))));
            }
            let (text, n) = list(w, &path, args["depth"].as_u64().unwrap_or(1) as usize, &ctx.cancel);
            Ok(Output::new(format!("{n} entries"), text))
        }
        "search_files" => {
            let (text, n) = find(w, &w.existing(given)?, text_of(args, "pattern"), &ctx.cancel)?;
            Ok(Output::new(format!("{n} found"), text))
        }
        "search_in_files" => {
            let q = Query {
                text: text_of(args, "query"),
                regex: args["regex"] == true,
                ignore_case: args["ignore_case"] == true,
                files: args["files"].as_str(),
                context: args["context"].as_u64().unwrap_or(0) as usize,
                most: args["max_results"].as_u64().unwrap_or(100) as usize,
            };
            let (text, n) = search(w, &w.existing(given)?, &q, &ctx.cancel)?;
            Ok(Output {
                untrusted: true,
                ..Output::new(if n == 1 { "1 hit".into() } else { format!("{n} hits") }, text)
            })
        }
        "read_file" => {
            let path = w.existing(given)?;
            let shown = w.show(&path);
            let text = read_text(&path, &shown)?;
            let total = text.lines().count();
            let first = args["start_line"].as_u64().unwrap_or(1) as usize;
            let most = args["max_lines"].as_u64().unwrap_or(1_000) as usize;
            if first > total.max(1) {
                return Err(Failure::invalid(format!("\"{shown}\" has only {total} lines.")));
            }
            let part: String = text.split_inclusive('\n').skip(first - 1).take(most).collect();
            let last = (first - 1 + most).min(total);
            let head = if first == 1 && last >= total {
                format!("{shown}, {}:\n", lines(&text))
            } else {
                format!("{shown}, lines {first} to {last} of {total}:\n")
            };
            Ok(Output {
                untrusted: true,
                data: json!({ "path": shown }),
                ..Output::new(format!("{} lines", last + 1 - first.min(last + 1)), head + &part)
            })
        }
        "write_file" | "apply_patch" => {
            let path = w.target(given)?;
            let shown = w.show(&path);
            unchanged(plan, &path, &shown)?;
            let old = fs::read(&path).ok();
            let new = if name == "write_file" {
                text_of(args, "content").to_string()
            } else {
                patched(&path, &editable(&path, &shown)?, args)?
            };
            let before = old.as_deref().map(|b| keep(ctx, &shown, b)).transpose()?;
            write_whole(&path, &shown, new.as_bytes())?;
            let mut out = Output::new(plan.summary.clone(), format!("{shown} was written ({}).", lines(&new)));
            // A diff also has the lines around a change, and these may be other passwords.
            if name == "apply_patch" && !may_hold_secrets(&path) {
                out.text = format!("{shown} was changed:\n{}", plan.details["diff"].as_str().unwrap_or(""));
            }
            out.data = plan.details.clone();
            out.changes = vec![Change { path: shown, before, after_hash: Some(hash(new.as_bytes())) }];
            Ok(out)
        }
        "create_directory" => {
            let path = w.target(given)?;
            let shown = w.show(&path);
            fs::create_dir_all(&path).map_err(|e| Failure::failed(explain(&e, &path, &shown)))?;
            Ok(Output::new(format!("Folder {shown}"), format!("The folder {shown} is there.")))
        }
        "move_file" => {
            let from = w.existing(text_of(args, "from"))?;
            let to = w.target(text_of(args, "to"))?;
            let (a, b) = (w.show(&from), w.show(&to));
            if to.exists() {
                return Err(Failure::invalid(format!("There is already something at \"{b}\".")));
            }
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder).map_err(|e| Failure::failed(explain(&e, folder, &b)))?;
            }
            let mut gone = Vec::new();
            if from.is_dir() {
                collect(ctx, &from, &mut gone)?;
            } else {
                gone.push(Change {
                    before: Some(keep(ctx, &a, &read_bytes_any(&from, &a)?)?),
                    path: a.clone(),
                    after_hash: None,
                });
            }
            move_to(&from, &to, A_MOMENT).map_err(|e| Failure::failed(explain(&e, &to, &b)))?;
            // To take it back, each file goes from its new place and comes back to the old one.
            let arrived = |old: &Change| {
                let path = format!("{b}{}", &old.path[a.len()..]);
                let after_hash = fs::read(w.root().join(&path)).ok().map(|bytes| hash(&bytes));
                Change { path, before: None, after_hash }
            };
            let mut changes: Vec<Change> = gone.iter().map(arrived).collect();
            changes.append(&mut gone);
            Ok(Output {
                data: json!({ "from": a, "to": b }),
                changes,
                ..Output::new(format!("{a} is now {b}"), format!("Moved {a} to {b}."))
            })
        }
        "delete_file" => {
            let path = w.target(given)?;
            let shown = w.show(&path);
            let meta = path
                .symlink_metadata()
                .map_err(|_| Failure::new(FailureKind::NotFound, format!("\"{shown}\" does not exist.")))?;
            let mut changes = Vec::new();
            let gone = if meta.is_symlink() {
                // Only the link goes. What it points to stays.
                fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))
            } else if meta.is_dir() {
                collect(ctx, &path, &mut changes)?;
                fs::remove_dir_all(&path)
            } else {
                let bytes = read_bytes_any(&path, &shown)?;
                changes.push(Change {
                    path: shown.clone(),
                    before: Some(keep(ctx, &shown, &bytes)?),
                    after_hash: None,
                });
                fs::remove_file(&path)
            };
            gone.map_err(|e| Failure::failed(explain(&e, &path, &shown)))?;
            Ok(Output {
                changes,
                ..Output::new(plan.summary.clone(), format!("{shown} was deleted. The user can bring it back."))
            })
        }
        _ => Err(Failure::invalid("unknown file tool")),
    }
}

fn read_bytes_any(path: &Path, shown: &str) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| Failure::failed(format!("\"{shown}\" could not be read: {e}")))
}

fn collect(ctx: &Ctx, folder: &Path, out: &mut Vec<Change>) -> Result<()> {
    let w = ctx.workspace()?;
    for entry in fs::read_dir(folder).map_err(|e| Failure::failed(e.to_string()))?.flatten() {
        let path = entry.path();
        let shown = w.show(&path);
        let meta = path.symlink_metadata().map_err(|e| Failure::failed(e.to_string()))?;
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect(ctx, &path, out)?;
        } else {
            out.push(Change {
                before: Some(keep(ctx, &shown, &read_bytes_any(&path, &shown)?)?),
                path: shown,
                after_hash: None,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;
    use crate::{plan as plan_call, read_arguments, run as run_call};

    #[tokio::test]
    async fn reads_lists_and_finds() {
        let f = Folder::new(&[
            ("src/main.rs", "fn main() {\n    hello();\n}\n"),
            ("src/lib.rs", "pub fn hello() {}\n"),
            ("node_modules/x/index.js", "hello"),
            (".gitignore", "secret/\n"),
            ("secret/a.txt", "hello"),
            (".env", "KEY=hello"),
            ("logo.png", "\u{0}\u{1}hello"),
        ]);
        let list = f.call("list_directory", json!({ "depth": 3 })).await.unwrap().text;
        assert!(
            list.contains("src/main.rs  27 B")
                && list.contains("src/\n")
                && !list.contains("node_modules")
                && !list.contains("secret"),
            "{list}"
        );
        let found = f.call("search_files", json!({ "pattern": "*.rs" })).await.unwrap().text;
        assert_eq!(found, "src/lib.rs\nsrc/main.rs\n");
        assert_eq!(f.call("search_files", json!({ "pattern": "src/*.md" })).await.unwrap().summary, "0 found");
        assert_eq!(f.call("search_files", json!({ "pattern": "MAIN" })).await.unwrap().text, "src/main.rs\n");
        let hits = f.call("search_in_files", json!({ "query": "hello()" })).await.unwrap();
        assert_eq!(
            hits.text,
            "src/lib.rs:1: pub fn hello() {}\nsrc/main.rs:2:     hello();\n(1 files that may hold passwords were left out.)\n"
        );
        assert!(hits.untrusted);
        let hits = f
            .call(
                "search_in_files",
                json!({ "query": "HELLO|MAIN", "regex": true, "ignore_case": true, "files": "*main*", "context": 1 }),
            )
            .await
            .unwrap()
            .text;
        assert_eq!(hits.lines().count(), 3, "{hits}");
        assert!(f.call("search_in_files", json!({ "query": "(", "regex": true })).await.is_err());
        let part =
            f.call("read_file", json!({ "path": "src/main.rs", "start_line": 2, "max_lines": 1 })).await.unwrap().text;
        assert_eq!(part, "src/main.rs, lines 2 to 2 of 3:\n    hello();\n");
        assert!(
            f.call("read_file", json!({ "path": "logo.png" })).await.unwrap_err().message.contains("not a text file")
        );
        assert_eq!(f.call("read_file", json!({ "path": "no.txt" })).await.unwrap_err().kind, FailureKind::NotFound);
        assert_eq!(f.call("read_file", json!({ "path": "../../x" })).await.unwrap_err().kind, FailureKind::Refused);
        assert!(f.call("read_file", json!({ "path": "src" })).await.unwrap_err().message.contains("list_directory"));
    }

    #[tokio::test]
    async fn a_file_with_secrets_always_needs_a_yes() {
        let f = Folder::new(&[(".env", "KEY=1\nOTHER=hunter2\n"), (".ssh/x", "k"), ("a.txt", "a")]);
        let ctx = f.ctx();
        let risk = async |tool: &str, args: Value| plan_call(tool, &args, &ctx).await.unwrap().risk.unwrap_or_default();
        assert!(risk("read_file", json!({ "path": ".env" })).await.contains("passwords"));
        // Under another name it would no longer be known as one.
        assert!(risk("move_file", json!({ "from": ".env", "to": "notes.txt" })).await.contains("passwords"));
        assert!(risk("move_file", json!({ "from": ".ssh", "to": "ssh" })).await.contains("passwords"));
        for (from, to) in [(".env", ".env.old"), ("a.txt", "b.txt"), (".ssh", "keep/.ssh")] {
            assert_eq!(risk("move_file", json!({ "from": from, "to": to })).await, "", "{from} to {to}");
        }
        // Neither a change that fits nor one that does not says what stands around it.
        let edit = |old: &str| json!({ "path": ".env", "edits": [{ "old_text": old, "new_text": "KEY=2" }] });
        assert!(risk("apply_patch", edit("KEY=1")).await.contains("passwords"));
        for old in ["KEY=\nOTHER=x", "=", "nothing like it"] {
            let why = plan_call("apply_patch", &edit(old), &ctx).await.unwrap_err().message;
            assert!(why.contains("do not fit") && !why.contains("hunter2") && !why.contains("line"), "{why}");
        }
        let out = f.call("apply_patch", edit("KEY=1")).await.unwrap();
        assert!(f.read(".env").starts_with("KEY=2") && !out.text.contains("hunter2"), "{}", out.text);
    }

    #[tokio::test]
    async fn writes_whole_files_and_keeps_the_old_ones() {
        let f = Folder::new(&[("a.txt", "one\ntwo\n")]);
        let ctx = f.ctx();
        let args = json!({ "path": "a.txt", "content": "one\nthree\n" });
        let plan = plan_call("write_file", &args, &ctx).await.unwrap();
        assert_eq!(plan.summary, "Write a.txt (+1 −1 lines)");
        assert_eq!(f.read("a.txt"), "one\ntwo\n", "a plan changes nothing");
        let out = run_call("write_file", &args, &plan, &ctx).await.unwrap();
        assert_eq!(f.read("a.txt"), "one\nthree\n");
        assert_eq!(f.kept(out.changes[0].before.as_deref().unwrap()), b"one\ntwo\n");
        assert_eq!(out.changes[0].after_hash.as_deref(), Some(hash(b"one\nthree\n").as_str()));
        let new = f.call("write_file", json!({ "path": "deep/er/b.txt", "content": "x" })).await.unwrap();
        assert!(new.changes[0].before.is_none() && f.read("deep/er/b.txt") == "x");
        assert!(
            !std::fs::read_dir(f.workspace.root())
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().contains("tmp"))
        );
        assert!(f.call("write_file", json!({ "path": "deep", "content": "x" })).await.is_err());
        assert!(f.call("write_file", json!({ "path": ".git/hooks/post-commit", "content": "x" })).await.is_err());
    }

    #[tokio::test]
    async fn a_file_that_changed_after_the_yes_is_left_alone() {
        let f = Folder::new(&[("a.txt", "one\n")]);
        let ctx = f.ctx();
        let args = json!({ "path": "a.txt", "edits": [{ "old_text": "one", "new_text": "two" }] });
        let plan = plan_call("apply_patch", &args, &ctx).await.unwrap();
        std::fs::write(f.workspace.root().join("a.txt"), "one more\n").unwrap();
        assert!(
            run_call("apply_patch", &args, &plan, &ctx).await.unwrap_err().message.contains("changed in the meantime")
        );
        assert_eq!(f.read("a.txt"), "one more\n");
        let out = f.call("apply_patch", args).await.unwrap();
        assert!(out.text.contains("+two more"), "{}", out.text);
    }

    #[tokio::test]
    async fn moving_and_deleting_are_careful() {
        let f = Folder::new(&[("a.txt", "a"), ("b.txt", "b"), ("dir/c.txt", "c"), ("dir/sub/d.txt", "d")]);
        assert!(
            f.call("move_file", json!({ "from": "a.txt", "to": "b.txt" }))
                .await
                .unwrap_err()
                .message
                .contains("already")
        );
        f.call("move_file", json!({ "from": "a.txt", "to": "new/a2.txt" })).await.unwrap();
        assert!(!f.has("a.txt") && f.read("new/a2.txt") == "a");
        assert!(f.call("move_file", json!({ "from": "dir", "to": "dir/x/dir" })).await.is_err());
        assert!(f.call("move_file", json!({ "from": "b.txt", "to": "../b.txt" })).await.is_err());
        assert!(f.call("delete_file", json!({ "path": "dir" })).await.unwrap_err().message.contains("recursive"));
        let ctx = f.ctx();
        let args = read_arguments("delete_file", "{\"path\":\"dir\",\"recursive\":true}").unwrap();
        let plan = plan_call("delete_file", &args, &ctx).await.unwrap();
        assert!(plan.risk.is_some() && plan.summary.contains("2 files"));
        let out = run_call("delete_file", &args, &plan, &ctx).await.unwrap();
        assert!(!f.has("dir") && out.changes.len() == 2);
        assert!(f.call("delete_file", json!({ "path": "." })).await.is_err(), "the project itself cannot be deleted");
        assert_eq!(f.call("delete_file", json!({ "path": "dir" })).await.unwrap_err().kind, FailureKind::NotFound);
    }

    #[test]
    fn old_encodings_are_read() {
        assert_eq!(decode(b"\xEF\xBB\xBFhi").unwrap(), "hi");
        assert_eq!(decode(b"\xFF\xFEh\0i\0").unwrap(), "hi");
        assert_eq!(decode(b"caf\xE9").unwrap(), "café");
        assert!(decode(b"\x89PNG\0\0").is_none());
    }
}
