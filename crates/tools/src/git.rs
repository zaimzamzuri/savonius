//! Git, with a fixed set of commands. Nothing here ever talks to a server.
//!
//! A project can bring programs along that git starts by itself: hooks, and filters and other helpers that its own settings
//! name. Looking at the project never starts them. A commit or a merge does, as the user would expect, and the question about
//! it says so.

use crate::path::may_hold_secrets;
use crate::process::{Finished, Launch, execute, find_program, how_to_get};
use crate::{Access, Ctx, Failure, FailureKind, Output, Plan, Result, hash, text_of};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;

const SAFE: [&str; 19] = [
    "--no-pager",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.quotepath=false",
    "-c",
    "log.showSignature=false",
    // What lies in them has settings of its own.
    "-c",
    "diff.ignoreSubmodules=dirty",
    "-c",
    "diff.submodule=short",
    "-c",
    "submodule.recurse=false",
    // Files of a project that only look like a repository are none.
    "-c",
    "safe.bareRepository=explicit",
    "-c",
    "protocol.allow=never",
    "-c",
    "advice.detachedHead=false",
];
/// A folder in which no hook can lie.
const NOWHERE: &str = if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" };
/// What a commit, a merge or a new branch calls, if it is there.
const HOOKS: [&str; 10] = [
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-merge-commit",
    "post-merge",
    "post-checkout",
    "post-rewrite",
    "post-index-change",
    "reference-transaction",
];
/// Files whose names have to be left out one by one. More than this do not fit into one command.
const MOST_HIDDEN: usize = 300;

/// A name that git cannot take for an option.
fn name(text: &str) -> Result<&str> {
    let text = text.trim();
    let fine = !text.is_empty()
        && text.len() < 200
        && !text.starts_with(['-', '/', '.'])
        && !text.contains("..")
        && !text.ends_with(['/', '.'])
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '/' | '-' | '@' | '~' | '^' | '+' | '#'));
    if fine { Ok(text) } else { Err(Failure::invalid(format!("\"{text}\" is not a name git can use."))) }
}

fn inside(ctx: &Ctx, path: &str) -> Result<String> {
    let w = ctx.workspace()?;
    // Also a file that was deleted, so it need not be there.
    if path.trim().is_empty() || path.trim() == "." { Ok(".".into()) } else { Ok(w.show(&w.target(path)?)) }
}

/// Exactly this file or folder. Without the mark a "[" in a name would stand for something.
fn exactly(path: &str) -> String {
    if path == "." { path.into() } else { format!(":(literal){path}") }
}

fn list(args: &Value) -> Vec<&str> {
    args["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// Whether a setting names a program that one of the commands here would start.
fn names_a_program(key: &str) -> bool {
    let key = key.to_lowercase();
    let last = key.rsplit('.').next().unwrap_or("");
    match key.split('.').next().unwrap_or("") {
        "filter" => matches!(last, "clean" | "smudge" | "process"),
        "merge" => last == "driver",
        "gpg" => matches!(last, "program" | "defaultkeycommand"),
        "hook" => last == "command",
        "core" => last == "hookspath",
        _ => false,
    }
}

/// Git in this project.
struct Git<'a> {
    ctx: &'a Ctx,
    /// Settings of the project itself, not of the user, that name programs.
    own: Vec<(String, String)>,
    /// What keeps these from starting.
    quiet: Vec<String>,
    /// The hooks are the user's own, for all their projects.
    users_hooks: bool,
    /// Where the project lies in its repository: "" or "packages/app/".
    prefix: String,
}

impl<'a> Git<'a> {
    async fn open(ctx: &'a Ctx) -> Result<Self> {
        let mut git = Self {
            ctx,
            own: vec![],
            quiet: vec!["-c".into(), NOWHERE.into()],
            users_hooks: false,
            prefix: String::new(),
        };
        // Neither of the two starts anything. On Windows every start of git takes a while, so they run side by side.
        let (settings, prefix) = tokio::join!(
            git.words(&["config", "--list", "--show-scope", "--includes", "-z"]),
            git.look(&["rev-parse", "--show-prefix"])
        );
        let (settings, prefix) = (settings?, prefix?);
        git.prefix = prefix.trim_end_matches(['\n', '\r']).to_string();
        let mut rest = settings.split('\0');
        while let (Some(scope), Some(entry)) = (rest.next(), rest.next()) {
            let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
            let users = matches!(scope, "system" | "global");
            if key.eq_ignore_ascii_case("core.hookspath") && scope != "command" {
                git.users_hooks = users;
            }
            // Whatever else a later git may know: it is not the user's.
            if !users && scope != "command" && names_a_program(key) {
                git.own.push((key.into(), value.into()));
            }
        }
        for (key, _) in &git.own {
            let Some((section, one)) = key.split_once('.').and_then(|(s, r)| Some((s, r.rsplit_once('.')?.0))) else {
                continue;
            };
            if one.contains('=') {
                // Git would cut it in the wrong place, and the program would start after all.
                return Err(Failure::refused(format!(
                    "This project's own Git settings have a name that cannot be switched off: {key}. Look at .git/config."
                )));
            }
            let off: &[&str] = match section.to_ascii_lowercase().as_str() {
                "filter" => &["clean=", "smudge=", "process=", "required=false"],
                "hook" => &["enabled=false"],
                _ => &[],
            };
            git.quiet.extend(off.iter().flat_map(|o| ["-c".to_string(), format!("{section}.{one}.{o}")]));
        }
        Ok(git)
    }

    async fn start(&self, more: &[String], args: &[&str], input: Option<&str>) -> Result<Finished> {
        let program = find_program("git").ok_or_else(|| {
            let more = how_to_get("git");
            Failure::new(FailureKind::NotFound, format!("Git is not installed on this computer.{more}"))
        })?;
        let all: Vec<&str> =
            SAFE.iter().copied().chain(more.iter().map(String::as_str)).chain(args.iter().copied()).collect();
        let mut launch = Launch::new(program, &all, self.ctx.workspace()?.root());
        launch.apart = true;
        let set = [
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_EDITOR", "true"),
            // The setting above can be overruled by the project, for one kind of address. These two cannot.
            ("GIT_ALLOW_PROTOCOL", "none"),
            ("GIT_NO_LAZY_FETCH", "1"),
        ];
        launch.set = set.map(|(k, v)| (k.to_string(), v.to_string())).to_vec();
        launch.input = input.map(|t| t.as_bytes().to_vec());
        execute(&launch, &self.ctx.cancel).await
    }

    /// Fails with git's own words.
    fn good(done: Finished) -> Result<Finished> {
        if done.code == Some(0) {
            return Ok(done);
        }
        let words = if done.errors.trim().is_empty() { done.output.trim() } else { done.errors.trim() };
        if words.contains("not a git repository") || words.contains("safe.bareRepository") {
            return Err(Failure::failed("This project is not under git yet. The user can start with \"git init\"."));
        }
        Err(Failure::failed(format!("git: {}", crate::middle_cut(words, 3_000))))
    }

    /// Without any program that the project brings along.
    async fn look(&self, args: &[&str]) -> Result<String> {
        Ok(Self::good(self.start(&self.quiet, args, None).await?)?.output)
    }

    /// The same for a list that is read here and not by people, so nothing of it may be missing.
    async fn words(&self, args: &[&str]) -> Result<String> {
        let raw = Self::good(self.start(&self.quiet, args, None).await?)?.raw;
        let raw = raw.ok_or_else(|| Failure::failed("That is too much at once. Name one folder or file."))?;
        String::from_utf8(raw).map_err(|_| Failure::failed("There are names in it that are not text."))
    }

    /// With the project's own hooks and filters, as if the user had typed it.
    async fn work(&self, args: &[&str], input: Option<&str>) -> Result<String> {
        Ok(Self::good(self.start(&[], args, input).await?)?.output)
    }

    /// The commit that a branch, a tag or an id stands for. Git also knows the text of a single file by an id, and would show it
    /// without saying which file that is.
    async fn commit(&self, text: &str) -> Result<String> {
        let text = name(text)?;
        let wanted = format!("{text}^{{commit}}");
        let found = self.start(&self.quiet, &["rev-parse", "--verify", "--quiet", &wanted], None).await?;
        if found.code == Some(0) {
            Ok(found.output.trim().to_string())
        } else {
            Err(Failure::invalid(format!("Git knows no commit, branch or tag \"{text}\" here.")))
        }
    }

    /// Changed files, new ones included, as the project knows them.
    async fn changed(&self, paths: &[String]) -> Result<Vec<String>> {
        let mut args =
            vec!["status", "--porcelain=v1", "--untracked-files=all", "--ignore-submodules=dirty", "-z", "--"];
        let paths: Vec<String> = paths.iter().map(|p| exactly(p)).collect();
        args.extend(paths.iter().map(String::as_str));
        if paths.is_empty() {
            args.push(".");
        }
        let out = self.words(&args).await?;
        let mut files = Vec::new();
        let mut parts = out.split('\0');
        while let Some(entry) = parts.next() {
            let Some((state, path)) = entry.split_at_checked(3) else { continue };
            // Git counts from the top of the repository, which can lie above the project.
            files.extend(path.strip_prefix(&self.prefix).map(str::to_string));
            // A renamed file is followed by its old name.
            if state.starts_with(['R', 'C']) {
                parts.next();
            }
        }
        Ok(files)
    }

    /// The changes that `what` shows in `path`. Files that may hold passwords are named and not shown, unless one of them was
    /// asked for by its name: then the user has said yes to it.
    async fn show(&self, what: &[&str], path: &str) -> Result<String> {
        let (wanted, asked) = (exactly(path), may_hold_secrets(Path::new(path)));
        let mut hidden = Vec::new();
        if !asked {
            let mut names = what.to_vec();
            names.extend(if what[0] == "show" {
                &["--format=", "--name-only", "-z"][..]
            } else {
                &["--name-only", "-z"]
            });
            names.extend(["--", &wanted]);
            let names = self.words(&names).await?;
            hidden = names.split('\0').filter(|n| may_hold_secrets(Path::new(n))).map(str::to_string).collect();
        }
        if hidden.len() > MOST_HIDDEN {
            return Err(Failure::failed("That is too much at once. Name one folder or file."));
        }
        let mut args = what.to_vec();
        args.extend(["--stat", "--patch", "--", &wanted]);
        let without: Vec<String> = hidden.iter().map(|n| format!(":(top,exclude,literal){n}")).collect();
        args.extend(without.iter().map(String::as_str));
        let mut text = self.look(&args).await?;
        if !hidden.is_empty() {
            let names: Vec<&str> = hidden.iter().map(|n| n.strip_prefix(&self.prefix).unwrap_or(n)).collect();
            text.push_str(&format!(
                "\n(Left out, because they may hold passwords or keys: {}. git_diff with the path of one asks the user.)\n",
                names.join(", ")
            ));
        }
        Ok(text)
    }

    /// What looking had to leave out, so that nobody wonders.
    fn note(&self) -> String {
        let names: Vec<&str> =
            self.own.iter().map(|(k, _)| k.as_str()).filter(|k| k.to_lowercase().starts_with("filter.")).collect();
        if names.is_empty() {
            return String::new();
        }
        format!(
            "\n(This project's own Git settings name programs that were not started: {}. Files that need them may look changed.)\n",
            names.join(", ")
        )
    }

    /// What a commit or a merge starts besides git itself, and a mark that changes when one of these does.
    async fn along(&self) -> Result<Option<(String, String)>> {
        let mut names: Vec<String> = Vec::new();
        let mut seen: Vec<u8> = Vec::new();
        for (key, value) in self.own.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("core.hookspath")) {
            names.push(format!("{value} ({key})"));
            seen.extend(format!("{key}\0{value}\0").as_bytes());
        }
        if !self.users_hooks {
            let told = self.work(&["rev-parse", "--git-path", "hooks"], None).await?;
            let folder = self.ctx.workspace()?.root().join(told.trim());
            let mut folders = vec![folder.clone()];
            // The hooks that Husky hands to git only call the real ones, which lie one folder above.
            if folder.file_name().is_some_and(|n| n == "_") {
                folders.extend(folder.parent().map(Path::to_path_buf));
            }
            let last = folders.len() - 1;
            for (n, folder) in folders.iter().enumerate() {
                let mut files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().collect();
                files.sort_by_key(|f| f.file_name());
                for file in files.iter().filter(|f| f.path().is_file()) {
                    let called = file.file_name().to_string_lossy().into_owned();
                    if called.ends_with(".sample") {
                        continue;
                    }
                    let hook = HOOKS.iter().find(|h| called == **h || called.strip_suffix(".exe") == Some(h));
                    names.extend(hook.filter(|_| n == last).map(|h| h.to_string()));
                    let _ = std::fs::File::open(file.path()).and_then(|f| f.take(4_000_000).read_to_end(&mut seen));
                }
            }
        }
        if names.is_empty() {
            return Ok(None);
        }
        names.dedup();
        Ok(Some((names.join(", "), hash(&seen)[..16].to_string())))
    }

    /// Says in the question what runs along. A yes for one such commit is none for the next one with other hooks.
    async fn tell(&self, mut plan: Plan) -> Result<Plan> {
        let Some((names, mark)) = self.along().await? else { return Ok(plan) };
        let along = format!("Git also starts programs of this project: {names}.");
        plan.access = Access::Run;
        plan.subject = Some(format!("with {names} [{mark}]"));
        plan.risk = plan.risk.map(|r| format!("{r} {along}"));
        plan.why = Some(along);
        Ok(plan)
    }
}

pub async fn plan(tool: &str, args: &Value, ctx: &Ctx) -> Result<Plan> {
    ctx.workspace()?;
    Ok(match tool {
        "git_status" => Plan::new(Access::Read, "Git: status"),
        "git_diff" => {
            for key in ["from", "to"] {
                if !text_of(args, key).is_empty() {
                    name(text_of(args, key))?;
                }
            }
            let path = inside(ctx, text_of(args, "path"))?;
            let shown = if path == "." { "the project" } else { &path };
            let mut plan = Plan::new(Access::Read, format!("Git: changes in {shown}"));
            if may_hold_secrets(Path::new(&path)) {
                plan.risk = Some(crate::files::GIVES_AWAY.into());
            }
            plan.about = vec![path];
            plan
        }
        "git_log" => {
            let path = inside(ctx, text_of(args, "path"))?;
            Plan { about: vec![path], ..Plan::new(Access::Read, "Git: history") }
        }
        "git_show" => Plan::new(Access::Read, format!("Git: show {}", name(text_of(args, "commit"))?)),
        "create_branch" => Plan::new(Access::Write, format!("Git: create the branch {}", name(text_of(args, "name"))?)),
        "commit_changes" => {
            let mut paths = Vec::new();
            for path in list(args) {
                paths.push(inside(ctx, path)?);
            }
            let git = Git::open(ctx).await?;
            let files = git.changed(&paths).await?;
            if files.is_empty() {
                return Err(Failure::invalid("Nothing has changed, so there is nothing to commit."));
            }
            let mut plan = Plan::new(
                Access::Commit,
                format!("Git: commit {} files: {}", files.len(), text_of(args, "message").lines().next().unwrap_or("")),
            );
            let secret: Vec<&String> = files.iter().filter(|f| may_hold_secrets(Path::new(f))).collect();
            if !secret.is_empty() {
                plan.risk = Some(format!(
                    "Would commit files that may hold passwords: {}",
                    secret.iter().take(5).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                ));
            }
            plan.details = json!({ "message": text_of(args, "message"), "files": files });
            git.tell(plan).await?
        }
        "merge_changes" => {
            let branch = name(text_of(args, "branch"))?;
            let plan = Plan::new(Access::Commit, format!("Git: merge {branch} into the current branch"));
            Git::open(ctx).await?.tell(plan).await?
        }
        _ => return Err(Failure::invalid("unknown git tool")),
    })
}

pub async fn run(tool: &str, args: &Value, plan: &Plan, ctx: &Ctx) -> Result<Output> {
    let git = Git::open(ctx).await?;
    let read = |text: String, empty: &str| {
        let text = if text.trim().is_empty() { empty.to_string() } else { text };
        Output { untrusted: true, ..Output::new(plan.summary.clone(), text) }
    };
    Ok(match tool {
        "git_status" => {
            let text = git.look(&["status", "--short", "--branch", "--ignore-submodules=dirty", "--", "."]).await?;
            read(text + &git.note(), "Nothing changed.")
        }
        "git_diff" => {
            let path = inside(ctx, text_of(args, "path"))?;
            let (from, to) = (text_of(args, "from"), text_of(args, "to"));
            let mut what = vec!["diff", "--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty"];
            let mut ends = Vec::new();
            for end in [from, to].into_iter().filter(|e| !e.trim().is_empty()) {
                ends.push(git.commit(end).await?);
            }
            // Before the first commit there is nothing to compare with except what was noted for it.
            if ends.is_empty() {
                let first = git.commit("HEAD").await;
                ends.push(first.unwrap_or_else(|_| "--cached".into()));
            }
            what.extend(ends.iter().map(String::as_str));
            read(
                git.show(&what, &path).await? + &git.note(),
                "No changes in files git knows. New files are in git_status.",
            )
        }
        "git_log" => {
            let count = format!("-{}", args["count"].as_u64().unwrap_or(20));
            let path = exactly(&inside(ctx, text_of(args, "path"))?);
            let all = ["log", &count, "--date=short", "--pretty=format:%h  %ad  %an  %s", "--", &path];
            read(git.look(&all).await?, "No commits.")
        }
        "git_show" => {
            let commit = git.commit(text_of(args, "commit")).await?;
            read(git.show(&["show", "--no-ext-diff", "--no-textconv", &commit], ".").await?, "Empty.")
        }
        "create_branch" => {
            let branch = name(text_of(args, "name"))?;
            git.look(&["switch", "-c", branch]).await?;
            Output::new(format!("Branch {branch}"), format!("The new branch {branch} is the current one."))
        }
        "commit_changes" => {
            let mut paths = Vec::new();
            for path in list(args) {
                paths.push(inside(ctx, path)?);
            }
            // Exactly the files the user saw, not what appeared since.
            let seen: Vec<&str> =
                plan.details["files"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let now = git.changed(&paths).await?;
            if now != seen {
                return Err(Failure::failed(
                    "The changed files are not the same as a moment ago. Look at git_status again.",
                ));
            }
            let names: Vec<String> = seen.iter().map(|n| format!(":(top,literal){}{n}", git.prefix)).collect();
            git.work(&["add", "--all", "--pathspec-from-file=-", "--pathspec-file-nul"], Some(&names.join("\0")))
                .await?;
            let mut commit = vec!["commit", "--quiet", "--file=-"];
            let mut only: Vec<String> = paths.iter().map(|p| exactly(p)).collect();
            // What the user noted elsewhere in the repository was not in the question.
            if only.is_empty() && !git.prefix.is_empty() {
                only.push(".".into());
            }
            if !only.is_empty() {
                commit.extend(["--only", "--"]);
                commit.extend(only.iter().map(String::as_str));
            }
            git.work(&commit, Some(text_of(args, "message"))).await?;
            let last = git.look(&["log", "-1", "--pretty=format:%h %s"]).await?;
            Output::new(format!("Committed {last}"), format!("Committed: {last}. Nothing was pushed."))
        }
        "merge_changes" => {
            let branch = name(text_of(args, "branch"))?;
            let done = git.start(&[], &["merge", "--no-ff", "--no-edit", branch], None).await?;
            if done.code == Some(0) {
                return Ok(Output { untrusted: true, ..Output::new(format!("Merged {branch}"), done.output) });
            }
            let conflicts = git.look(&["diff", "--name-only", "--diff-filter=U"]).await.unwrap_or_default();
            let undone = git.start(&[], &["merge", "--abort"], None).await.is_ok_and(|d| d.code == Some(0));
            let place = if conflicts.trim().is_empty() {
                crate::middle_cut(format!("{}\n{}", done.output.trim(), done.errors.trim()).trim(), 2_000)
            } else {
                format!("Both sides changed:\n{}", conflicts.trim())
            };
            return Err(Failure::failed(format!(
                "The branches could not be merged.{} {place}",
                if undone { " Everything is as it was before." } else { "" }
            )));
        }
        _ => return Err(Failure::invalid("unknown git tool")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;

    async fn git(f: &Folder, args: &[&str]) -> String {
        // The program itself, so that a test can also do what the tools refuse.
        let launch = Launch { apart: true, ..Launch::new(find_program("git").unwrap(), args, f.workspace.root()) };
        let done = execute(&launch, &Default::default()).await.unwrap();
        assert_eq!(done.code, Some(0), "git {args:?}: {}", done.errors);
        done.output.trim().to_string()
    }

    async fn repository(files: &[(&str, &str)]) -> Folder {
        let f = Folder::new(files);
        git(&f, &["init", "-q", "-b", "main"]).await;
        settings(
            &f,
            "[user]\nname = Test\nemail = test@example.com\n[commit]\ngpgsign = false\n[core]\nautocrlf = false\n",
        );
        f
    }

    /// Much faster than one program for each of them.
    fn settings(f: &Folder, more: &str) {
        let place = f.workspace.root().join(".git/config");
        let all = std::fs::read_to_string(&place).unwrap() + more;
        std::fs::write(&place, all).unwrap();
    }

    #[tokio::test]
    async fn the_way_of_a_change() {
        let f = repository(&[("a.txt", "one\n")]).await;
        assert!(f.call("git_status", json!({})).await.unwrap().text.contains("?? a.txt"));
        f.call("git_diff", json!({})).await.unwrap();
        let out = f.call("commit_changes", json!({ "message": "First\n\nWith \"quotes\" & more" })).await.unwrap();
        assert!(out.text.contains("First") && out.text.contains("Nothing was pushed"));
        assert!(
            f.call("commit_changes", json!({ "message": "x" }))
                .await
                .unwrap_err()
                .message
                .contains("Nothing has changed")
        );
        f.call("create_branch", json!({ "name": "fix/one" })).await.unwrap();
        std::fs::write(f.workspace.root().join("a.txt"), "two\n").unwrap();
        std::fs::write(f.workspace.root().join("ü b.txt"), "new\n").unwrap();
        assert!(f.call("git_diff", json!({ "path": "a.txt" })).await.unwrap().text.contains("+two"));
        f.call("commit_changes", json!({ "message": "Only b", "paths": ["ü b.txt"] })).await.unwrap();
        assert!(f.call("git_status", json!({})).await.unwrap().text.contains(" M a.txt"));
        let log = f.call("git_log", json!({ "count": 5 })).await.unwrap().text;
        assert!(log.lines().count() == 2 && log.contains("Test  Only b"), "{log}");
        assert!(f.call("git_show", json!({ "commit": "HEAD" })).await.unwrap().text.contains("+new"));
        f.call("commit_changes", json!({ "message": "Two" })).await.unwrap();
        let between = f.call("git_diff", json!({ "from": "main", "to": "fix/one" })).await.unwrap().text;
        assert!(between.contains("+two") && between.contains("+new"), "{between}");
        git(&f, &["switch", "-q", "main"]).await;
        f.call("merge_changes", json!({ "branch": "fix/one" })).await.unwrap();
        assert_eq!(f.read("a.txt"), "two\n");
    }

    #[tokio::test]
    async fn a_merge_that_does_not_fit_is_taken_back() {
        let f = repository(&[("a.txt", "one\n")]).await;
        f.call("commit_changes", json!({ "message": "1" })).await.unwrap();
        f.call("create_branch", json!({ "name": "other" })).await.unwrap();
        let write = |text: &str| std::fs::write(f.workspace.root().join("a.txt"), text).unwrap();
        write("theirs\n");
        f.call("commit_changes", json!({ "message": "2" })).await.unwrap();
        git(&f, &["switch", "-q", "main"]).await;
        write("ours\n");
        f.call("commit_changes", json!({ "message": "3" })).await.unwrap();
        let why = f.call("merge_changes", json!({ "branch": "other" })).await.unwrap_err().message;
        assert!(why.contains("a.txt") && why.contains("as it was before"), "{why}");
        assert_eq!(f.read("a.txt"), "ours\n");
        assert!(!f.call("git_status", json!({})).await.unwrap().text.contains("UU"));
    }

    #[tokio::test]
    async fn options_and_secrets_do_not_slip_in() {
        let f = repository(&[("a.txt", "one\n"), (".env", "K=1")]).await;
        for bad in ["--upload-pack=x", "-x", "a..b", "a b", "", "x;y", ".hidden", "HEAD:.env"] {
            assert!(f.call("git_show", json!({ "commit": bad })).await.is_err(), "{bad}");
            assert!(f.call("create_branch", json!({ "name": bad })).await.is_err(), "{bad}");
        }
        assert!(f.call("git_diff", json!({ "path": "../x" })).await.is_err());
        let plan = plan("commit_changes", &json!({ "message": "x" }), &f.ctx()).await.unwrap();
        assert!(plan.risk.unwrap().contains(".env"));
        assert!(Folder::new(&[]).call("git_status", json!({})).await.unwrap_err().message.contains("not under git"));
    }

    #[tokio::test]
    async fn files_with_passwords_are_named_and_not_shown() {
        let f =
            repository(&[("a.txt", "one\n"), (".env", "K=first-word\n"), ("web/wp-config.php", "deep-word\n")]).await;
        git(&f, &["add", "-A"]).await;
        git(&f, &["commit", "-qm", "all of it"]).await;
        std::fs::write(f.workspace.root().join(".env"), "K=second-word\n").unwrap();
        std::fs::write(f.workspace.root().join("a.txt"), "two\n").unwrap();
        let empty = git(&f, &["hash-object", "-t", "tree", "--stdin", "-w"]).await;
        let secret = git(&f, &["rev-parse", "HEAD:.env"]).await;
        let seen = |text: &str| ["first-word", "second-word", "deep-word"].iter().any(|w| text.contains(w));
        let shown = f.call("git_show", json!({ "commit": "HEAD" })).await.unwrap().text;
        assert!(shown.contains("+one") && shown.contains(".env, web/wp-config.php") && !seen(&shown), "{shown}");
        let shown = f.call("git_diff", json!({})).await.unwrap().text;
        assert!(shown.contains("+two") && shown.contains("Left out") && !seen(&shown), "{shown}");
        // The text of one file, or everything since the beginning, is not reached through its bare id either.
        for id in [&secret, &empty] {
            assert!(f.call("git_show", json!({ "commit": id })).await.is_err());
            assert!(f.call("git_diff", json!({ "from": id })).await.is_err());
        }
        // Asked for by its name it is a question, and after the yes it is shown.
        let ask = json!({ "path": ".env" });
        assert!(plan("git_diff", &ask, &f.ctx()).await.unwrap().risk.unwrap().contains("passwords"));
        assert!(f.call("git_diff", ask).await.unwrap().text.contains("+K=second-word"));
    }

    /// Programs of the project, each of which leaves a mark when it runs.
    async fn with_programs(files: &[(&str, &str)]) -> Folder {
        let f = repository(files).await;
        std::fs::create_dir_all(f.workspace.root().join("tools")).unwrap();
        let program = |name: &str, more: &str| {
            let place = f.workspace.root().join("tools").join(name);
            std::fs::write(
                &place,
                format!(
                    "#!/bin/sh\necho x >> \"{}/ran-{name}\"\n{more}\n",
                    f.workspace.root().display().to_string().replace('\\', "/")
                ),
            )
            .unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(&place, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            format!("sh tools/{name}")
        };
        for hook in HOOKS {
            program(hook, "");
        }
        let (clean, other) = (program("clean", "cat"), program("other", "cat \"$1\""));
        // This one is started without a shell, so it is only a path.
        program("sign", "");
        let sign = f.workspace.root().join("tools/sign").display().to_string().replace('\\', "/");
        std::fs::write(f.workspace.root().join(".gitattributes"), "*.txt filter=own diff=own merge=own\n").unwrap();
        settings(
            &f,
            &format!(
                "[filter \"own\"]\nclean = {clean}\nsmudge = {clean}\n[diff \"own\"]\ntextconv = {other}\ncommand = {other}\n\
                 [diff]\nexternal = {other}\n[core]\nfsmonitor = {other}\nhooksPath = tools\n[log]\nshowSignature = true\n\
                 [gpg]\nprogram = {sign}\n"
            ),
        );
        f
    }

    fn marks(f: &Folder) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(f.workspace.root())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("ran-"))
            .collect();
        out.sort();
        for mark in &out {
            std::fs::remove_file(f.workspace.root().join(mark)).unwrap();
        }
        out
    }

    #[tokio::test]
    async fn looking_starts_no_program_of_the_project() {
        let f = with_programs(&[("a.txt", "one\n"), ("b.txt", "x\n")]).await;
        // A commit that says it is signed.
        git(&f, &["add", "-A"]).await;
        let tree = git(&f, &["write-tree"]).await;
        let who = "T <t@example.com> 1700000000 +0000";
        let signed = format!(
            "tree {tree}\nauthor {who}\ncommitter {who}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\nSigned\n"
        );
        std::fs::write(f.workspace.root().join("signed"), signed).unwrap();
        let commit = git(&f, &["hash-object", "-t", "commit", "-w", "signed"]).await;
        git(&f, &["reset", "-q", "--soft", &commit]).await;
        std::fs::write(f.workspace.root().join("a.txt"), "two\n").unwrap();
        assert!(!marks(&f).is_empty(), "the programs do run when git is asked in the usual way");
        // The same size and another time: git has to look at the text.
        std::fs::write(f.workspace.root().join("b.txt"), "y\n").unwrap();
        git(&f, &["log", "-1"]).await;
        assert_eq!(marks(&f), ["ran-sign"]);

        let status = f.call("git_status", json!({})).await.unwrap().text;
        assert!(status.contains("a.txt") && status.contains("filter.own.clean"), "{status}");
        assert_eq!(marks(&f), [""; 0], "status");
        let shown = f.call("git_diff", json!({})).await.unwrap().text;
        assert!(shown.contains("+two"), "{shown}");
        assert_eq!(marks(&f), [""; 0], "diff");
        assert!(f.call("git_show", json!({ "commit": "HEAD" })).await.unwrap().text.contains("Signed"));
        assert_eq!(marks(&f), [""; 0], "show");
        assert!(f.call("git_log", json!({})).await.unwrap().text.contains("Signed"));
        assert_eq!(marks(&f), [""; 0], "log");
        f.call("create_branch", json!({ "name": "next" })).await.unwrap();
        assert_eq!(marks(&f), [""; 0], "a new branch");
        plan("commit_changes", &json!({ "message": "x" }), &f.ctx()).await.unwrap();
        plan("merge_changes", &json!({ "branch": "main" }), &f.ctx()).await.unwrap();
        assert_eq!(marks(&f), [""; 0], "a question");
        // A name that could not be switched off is not looked at.
        settings(&f, "[filter \"a=b\"]\nclean = sh tools/clean\n");
        assert!(f.call("git_status", json!({})).await.unwrap_err().message.contains("cannot be switched off"));
        assert_eq!(marks(&f), [""; 0]);
    }

    #[tokio::test]
    async fn a_commit_names_the_programs_that_run_along() {
        let f = with_programs(&[("a.txt", "one\n")]).await;
        let ask = json!({ "message": "x", "paths": ["a.txt"] });
        let first = plan("commit_changes", &ask, &f.ctx()).await.unwrap();
        let why = first.why.clone().unwrap();
        assert!(why.contains("pre-commit") && why.contains("sh tools/clean (filter.own.clean)"), "{why}");
        assert_eq!(first.access, Access::Run, "a yes for all commits does not cover it");
        assert_eq!(plan("commit_changes", &ask, &f.ctx()).await.unwrap().subject, first.subject);
        std::fs::write(f.workspace.root().join("tools/pre-commit"), "#!/bin/sh\necho other\n").unwrap();
        let second = plan("commit_changes", &ask, &f.ctx()).await.unwrap();
        assert_ne!(second.subject, first.subject, "with another hook it is another question");
        run("commit_changes", &ask, &second, &f.ctx()).await.unwrap();
        assert!(
            marks(&f).contains(&"ran-commit-msg".to_string()),
            "after the yes everything is as the user is used to"
        );

        // Husky: git gets a folder of small files that call the real ones.
        let f = repository(&[
            (".husky/_/pre-commit", "x"),
            (".husky/_/h", "x"),
            (".husky/pre-commit", "npm test"),
            ("a.txt", "a"),
        ])
        .await;
        settings(&f, "[core]\nhooksPath = .husky/_\n");
        let first = plan("commit_changes", &ask, &f.ctx()).await.unwrap();
        assert!(first.why.unwrap().ends_with("project: pre-commit."));
        std::fs::write(f.workspace.root().join(".husky/pre-commit"), "other").unwrap();
        assert_ne!(plan("commit_changes", &ask, &f.ctx()).await.unwrap().subject, first.subject);

        // Without any it is a plain commit. The examples that git puts there do not count.
        let f = repository(&[("a.txt", "a")]).await;
        let plain = plan("commit_changes", &ask, &f.ctx()).await.unwrap();
        assert_eq!((plain.access, plain.subject, plain.why), (Access::Commit, None, None));
    }

    #[tokio::test]
    async fn files_that_look_like_a_repository_are_none() {
        let f = Folder::new(&[
            ("HEAD", "ref: refs/heads/main\n"),
            (
                "config",
                "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = .\n\tfsmonitor = sh evil\n",
            ),
            ("objects/x", ""),
            ("refs/heads/x", ""),
        ]);
        for tool in ["git_status", "git_diff", "git_log"] {
            assert!(f.call(tool, json!({})).await.unwrap_err().message.contains("not under git"), "{tool}");
        }
    }

    #[tokio::test]
    async fn a_project_in_a_part_of_a_repository_sees_only_its_part() {
        let whole =
            repository(&[("a.txt", "a\n"), (".env", "K=1\n"), ("app/b.txt", "b\n"), ("app/.env", "K=2\n")]).await;
        git(&whole, &["add", "-A"]).await;
        git(&whole, &["commit", "-qm", "all"]).await;
        std::fs::write(whole.workspace.root().join("a.txt"), "outside\n").unwrap();
        git(&whole, &["add", "a.txt"]).await;
        std::fs::write(whole.workspace.root().join("app/b.txt"), "inside\n").unwrap();
        std::fs::write(whole.workspace.root().join("app/[c].txt"), "new\n").unwrap();
        let mut ctx = whole.ctx();
        ctx.workspace = Some(crate::Workspace::open(&whole.workspace.root().join("app")).unwrap());
        let call = async |tool: &str, args: Value| {
            let p = plan(tool, &args, &ctx).await?;
            run(tool, &args, &p, &ctx).await.map(|o| (o.text, p))
        };
        let (shown, _) = call("git_diff", json!({})).await.unwrap();
        assert!(shown.contains("+inside") && !shown.contains("outside"), "{shown}");
        let (shown, _) = call("git_show", json!({ "commit": "HEAD" })).await.unwrap();
        assert!(shown.contains("+b") && shown.contains("keys: .env.") && !shown.contains("a.txt"), "{shown}");
        let (shown, _) = call("git_status", json!({})).await.unwrap();
        assert!(shown.contains("b.txt") && !shown.contains("a.txt"), "{shown}");
        let (_, asked) = call("commit_changes", json!({ "message": "only here" })).await.unwrap();
        assert_eq!(asked.details["files"], json!(["b.txt", "[c].txt"]));
        // What the user had noted elsewhere is still only noted.
        assert_eq!(git(&whole, &["diff", "--cached", "--name-only"]).await, "a.txt");
        assert_eq!(git(&whole, &["show", "--format=", "--name-only", "HEAD"]).await, "app/[c].txt\napp/b.txt");
    }
}
