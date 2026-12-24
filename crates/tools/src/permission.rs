//! Decides whether a planned call may run: at once, after a yes from the user, or not at all.
//! Nothing a model writes can change these rules.

use crate::{Access, Plan};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PermissionMode {
    ReadOnly,
    #[default]
    AskBeforeWrite,
    WorkspaceWrite,
    ApprovedAutomation,
}

impl PermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "READ_ONLY",
            Self::AskBeforeWrite => "ASK_BEFORE_WRITE",
            Self::WorkspaceWrite => "WORKSPACE_WRITE",
            Self::ApprovedAutomation => "APPROVED_AUTOMATION",
        }
    }
}

impl FromStr for PermissionMode {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        [Self::ReadOnly, Self::AskBeforeWrite, Self::WorkspaceWrite, Self::ApprovedAutomation]
            .into_iter()
            .find(|m| m.as_str() == text)
            .ok_or_else(|| format!("unknown permission mode \"{text}\""))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Say {
    Allow,
    Ask,
    Deny,
}

/// Something the user decided before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub tool: String,
    /// What exactly it covers, such as "cargo test". None covers every use of the tool.
    pub subject: Option<String>,
    pub say: Say,
}

impl Rule {
    fn covers(&self, plan: &Plan) -> bool {
        let Some(named) = self.subject.as_deref().map(str::trim) else { return true };
        if plan.subject.as_deref() == Some(named) {
            return true;
        }
        let mut about = plan.about.iter().chain(&plan.subject);
        match self.say {
            // A no reaches further than its words: "npm publish" is also "npm publish --tag x", and a folder is also what
            // lies in it.
            Say::Deny | Say::Ask => {
                let named = named.to_lowercase();
                let whole = named.trim_end_matches('/');
                about.any(|a| {
                    let a = a.to_lowercase();
                    fits(&named, &a)
                        || a.strip_prefix(whole).is_some_and(|rest| rest.starts_with([' ', '/']) || rest.is_empty())
                })
            }
            // A yes covers what it says. It covers more only where the user wrote a star, or the "/" of a folder.
            Say::Allow => {
                let named = if named.ends_with('/') { format!("{named}*") } else { named.to_string() };
                let enough = named.chars().filter(|c| c.is_alphanumeric()).count() > 1;
                named.contains('*') && enough && !plan.about.is_empty() && plan.about.iter().all(|a| fits(&named, a))
            }
        }
    }
}

/// A star stands for anything. "npm run *" is also "npm run".
fn fits(pattern: &str, text: &str) -> bool {
    if pattern.strip_suffix(" *").is_some_and(|p| p == text) {
        return true;
    }
    let mut parts = pattern.split('*');
    let Some(mut rest) = text.strip_prefix(parts.next().unwrap_or("")) else { return false };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    true
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Ask {
        why: String,
        /// False: this question comes every time.
        can_remember: bool,
    },
    Deny {
        why: String,
    },
}

/// `hosts`: the web addresses the user listed in Settings.
pub fn decide(mode: PermissionMode, tool: &str, plan: &Plan, rules: &[Rule], host_is_listed: bool) -> Decision {
    let fits = |r: &&Rule| r.tool == tool && r.covers(plan);
    let said = |say: Say| rules.iter().filter(fits).any(|r| r.say == say);
    if said(Say::Deny) {
        return Decision::Deny { why: "You do not allow this here.".into() };
    }
    let changes = matches!(plan.access, Access::Write | Access::Delete | Access::Run | Access::Commit);
    if mode == PermissionMode::ReadOnly && changes {
        return Decision::Deny { why: "This project is set to read only.".into() };
    }
    // Dangerous things are asked every time, whatever was allowed before.
    if let Some(risk) = &plan.risk {
        return Decision::Ask { why: risk.clone(), can_remember: false };
    }
    if mode == PermissionMode::ReadOnly
        && let Some(why) = plan.details["sends"].as_str()
    {
        return Decision::Ask { why: why.into(), can_remember: false };
    }
    if said(Say::Ask) {
        return Decision::Ask { why: "You want to be asked about this.".into(), can_remember: true };
    }
    let ask = |why: &str| Decision::Ask { why: plan.why.clone().unwrap_or_else(|| why.into()), can_remember: true };
    // A yes for a whole tool is not enough for programs and web sites: it has to name them.
    let allowed = rules
        .iter()
        .filter(fits)
        .any(|r| r.say == Say::Allow && (r.subject.is_some() || !matches!(plan.access, Access::Run | Access::Network)));
    match plan.access {
        Access::Free | Access::Read => Decision::Allow,
        _ if allowed => Decision::Allow,
        Access::Write if matches!(mode, PermissionMode::WorkspaceWrite | PermissionMode::ApprovedAutomation) => {
            Decision::Allow
        }
        Access::Write => ask("Changes a file in the project."),
        Access::Delete => ask("Deletes something in the project."),
        // The project's own tests, checks and builds. Every other program has to be allowed by its name.
        Access::Run
            if mode == PermissionMode::ApprovedAutomation
                && matches!(tool, "run_tests" | "lint_code" | "compile_project") =>
        {
            Decision::Allow
        }
        Access::Run => ask("Runs a program on your computer."),
        Access::Network if host_is_listed => Decision::Allow,
        Access::Network => ask("Sends a request to the internet."),
        Access::Commit => ask("Makes a lasting change."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PermissionMode::*;

    fn plan(access: Access, subject: Option<&str>, risk: Option<&str>) -> Plan {
        Plan { subject: subject.map(Into::into), risk: risk.map(Into::into), ..Plan::new(access, "x") }
    }
    fn rule(tool: &str, subject: Option<&str>, say: Say) -> Rule {
        Rule { tool: tool.into(), subject: subject.map(Into::into), say }
    }
    fn letter(d: Decision) -> char {
        match d {
            Decision::Allow => 'y',
            Decision::Ask { can_remember: true, .. } => 'a',
            Decision::Ask { .. } => 'A',
            Decision::Deny { .. } => 'n',
        }
    }

    #[test]
    fn a_button_on_a_listed_page_asks_only_where_nothing_may_change() {
        let mut press = plan(Access::Network, Some("localhost"), None);
        press.details = serde_json::json!({ "sends": "A button can send something." });
        let modes = [ReadOnly, AskBeforeWrite, WorkspaceWrite, ApprovedAutomation];
        let said = |rules: &[Rule]| modes.map(|m| letter(decide(m, "browser_interact", &press, rules, true)));
        assert_eq!(said(&[]), ['A', 'y', 'y', 'y']);
        assert_eq!(said(&[rule("browser_interact", Some("localhost"), Say::Allow)]), ['A', 'y', 'y', 'y']);
        assert_eq!(said(&[rule("browser_interact", None, Say::Deny)]), ['n'; 4]);
    }

    #[test]
    fn each_mode_does_what_it_says() {
        for (access, expected) in [
            (Access::Free, "yyyy"),
            (Access::Read, "yyyy"),
            (Access::Write, "nayy"),
            (Access::Delete, "naaa"),
            (Access::Run, "naaa"),
            (Access::Commit, "naaa"),
            (Access::Network, "aaaa"),
        ] {
            let got: String = [ReadOnly, AskBeforeWrite, WorkspaceWrite, ApprovedAutomation]
                .map(|m| letter(decide(m, "t", &plan(access, None, None), &[], false)))
                .iter()
                .collect();
            assert_eq!(got, expected, "{access:?}");
        }
    }

    #[test]
    fn only_a_project_that_may_work_alone_tests_itself_without_asking() {
        let own =
            |mode, risk| letter(decide(mode, "run_tests", &plan(Access::Run, Some("cargo test"), risk), &[], false));
        let all: String =
            [ReadOnly, AskBeforeWrite, WorkspaceWrite, ApprovedAutomation].map(|m| own(m, None)).iter().collect();
        assert_eq!(all, "naay");
        assert_eq!(own(ApprovedAutomation, Some("uses something outside the project")), 'A');
        let no = [rule("run_tests", None, Say::Deny)];
        assert_eq!(letter(decide(ApprovedAutomation, "run_tests", &plan(Access::Run, None, None), &no, false)), 'n');
    }

    #[test]
    fn a_yes_covers_only_what_it_names() {
        let rules = [rule("run_command", Some("cargo test"), Say::Allow), rule("commit_changes", None, Say::Allow)];
        let run = |subject| {
            letter(decide(ApprovedAutomation, "run_command", &plan(Access::Run, Some(subject), None), &rules, false))
        };
        assert_eq!((run("cargo test"), run("cargo run")), ('y', 'a'));
        assert_eq!(
            letter(decide(AskBeforeWrite, "commit_changes", &plan(Access::Commit, None, None), &rules, false)),
            'y'
        );
        assert_eq!(
            letter(decide(AskBeforeWrite, "merge_changes", &plan(Access::Commit, None, None), &rules, false)),
            'a'
        );
        // Allowing every program at once is not possible.
        let all = [rule("run_command", None, Say::Allow)];
        assert_eq!(
            letter(decide(ApprovedAutomation, "run_command", &plan(Access::Run, Some("x"), None), &all, false)),
            'a'
        );
    }

    #[test]
    fn a_rule_of_the_user_can_name_files_folders_and_beginnings() {
        let ask = |rule_: Rule, access, subject: Option<&str>, about: &[&str]| {
            let about = about.iter().map(|a| a.to_string()).collect();
            let plan = Plan { about, ..plan(access, subject, None) };
            letter(decide(AskBeforeWrite, &rule_.tool.clone(), &plan, &[rule_], false))
        };
        let run =
            |named, say, subject| ask(rule("run_command", Some(named), say), Access::Run, Some(subject), &[subject]);
        // A yes is for these words and no others.
        assert_eq!(run("cargo test", Say::Allow, "cargo test"), 'y');
        for other in ["cargo test --config x", "cargo", "cargo tests", "web> cargo test", "x/cargo test"] {
            assert_eq!(run("cargo test", Say::Allow, other), 'a', "{other}");
        }
        for (named, subject, expected) in [
            ("npm run *", "npm run build", 'y'),
            ("npm run *", "npm run", 'y'),
            ("npm run *", "npm install", 'a'),
            ("npm run *", "pnpm run build", 'a'),
            ("* --help", "cargo test --help", 'y'),
            ("node * --check", "node a.js --check", 'y'),
            ("node * --check", "node a.js", 'a'),
            // Everything at once cannot be allowed.
            ("*", "cargo test", 'a'),
            (" * ", "cargo test", 'a'),
        ] {
            assert_eq!(run(named, Say::Allow, subject), expected, "{named} and {subject}");
        }
        // A no reaches further than its words.
        for (named, subject, expected) in [
            ("npm publish", "npm publish --tag x", 'n'),
            ("NPM publish", "npm publish", 'n'),
            ("npm publish", "npm publisher", 'a'),
            ("* publish", "pnpm publish", 'n'),
        ] {
            assert_eq!(run(named, Say::Deny, subject), expected, "{named} and {subject}");
        }
        let file = |named, say, paths: &[&str]| ask(rule("write_file", Some(named), say), Access::Write, None, paths);
        for (named, paths, yes, no) in [
            ("src/", &["src/a/b.rs"][..], 'y', 'n'),
            ("src/*", &["src/a.rs"][..], 'y', 'n'),
            ("src", &["src/a.rs"][..], 'a', 'n'),
            ("src/", &["srcs/a.rs"][..], 'a', 'a'),
            ("*.md", &["docs/a.md"][..], 'y', 'n'),
            // Both ends of a move count: a yes needs both, a no needs one.
            ("src/", &["src/a.rs", "b.rs"][..], 'a', 'n'),
        ] {
            assert_eq!(
                (file(named, Say::Allow, paths), file(named, Say::Deny, paths)),
                (yes, no),
                "{named} and {paths:?}"
            );
        }
    }

    #[test]
    fn danger_and_no_win_over_every_yes() {
        let yes = [rule("run_command", Some("git push"), Say::Allow)];
        assert_eq!(
            letter(decide(
                ApprovedAutomation,
                "run_command",
                &plan(Access::Run, Some("git push"), Some("sends code away")),
                &yes,
                false
            )),
            'A'
        );
        let both = [rule("write_file", None, Say::Allow), rule("write_file", None, Say::Deny)];
        assert_eq!(letter(decide(WorkspaceWrite, "write_file", &plan(Access::Write, None, None), &both, false)), 'n');
        let yes = [rule("write_file", None, Say::Allow)];
        assert_eq!(
            letter(decide(ReadOnly, "write_file", &plan(Access::Write, None, None), &yes, false)),
            'n',
            "read only means read only"
        );
        assert_eq!(letter(decide(ReadOnly, "fetch_url", &plan(Access::Network, Some("x.y"), None), &[], true)), 'y');
    }
}
