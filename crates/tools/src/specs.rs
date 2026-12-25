//! The description of every tool: what the model reads, what the user sees, and what the permission rules go by.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Files,
    Terminal,
    Git,
    Web,
    Browser,
    Database,
    Documents,
    Agents,
    Utilities,
    Mcp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEffect {
    None,
    ReadOnly,
    ChangesFiles,
    RunsPrograms,
    UsesNetwork,
    /// May do something that is not on this computer, such as sending a form.
    ChangesOutside,
    Destructive,
}

/// What a call needs permission for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Harmless anywhere.
    Free,
    Read,
    Write,
    Delete,
    Run,
    Network,
    /// Something with a lasting effect that is not a file, such as a commit or a row in a database.
    Commit,
}

impl Access {
    pub fn changes(self) -> bool {
        matches!(self, Self::Write | Self::Delete | Self::Run | Self::Commit)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Spec {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub side_effect: SideEffect,
    pub access: Access,
    pub timeout_ms: u64,
    /// Doing it twice has the same result as doing it once.
    pub idempotent: bool,
    pub needs_project: bool,
    /// What comes back, in words.
    pub returns: &'static str,
    pub input: Value,
}

fn object(required: &[&str], properties: Value) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn number(description: &str, min: i64, max: i64) -> Value {
    json!({ "type": "integer", "minimum": min, "maximum": max, "description": description })
}

fn flag(description: &str) -> Value {
    json!({ "type": "boolean", "description": description })
}

static SPECS: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    use Access as A;
    use Category as C;
    use SideEffect as S;
    let path = || text("Path inside the project, such as \"src/main.rs\".");
    let make =
        |name, title, category, side_effect, access, seconds: u64, idempotent, description, returns, input| Spec {
            name,
            title,
            description,
            category,
            side_effect,
            access,
            timeout_ms: seconds * 1000,
            idempotent,
            needs_project: !matches!(category, C::Utilities | C::Web | C::Browser),
            returns,
            input,
        };
    vec![
        make(
            "list_directory",
            "List a folder",
            C::Files,
            S::ReadOnly,
            A::Read,
            15,
            true,
            "Lists the files and folders in a folder of the project. Folders end with a slash. Leaves out what .gitignore leaves out.",
            "One path per line, with sizes.",
            object(
                &[],
                json!({ "path": text("Folder inside the project. Leave out for the whole project."), "depth": number("How many levels down. Default 1.", 1, 6) }),
            ),
        ),
        make(
            "read_file",
            "Read a file",
            C::Files,
            S::ReadOnly,
            A::Read,
            15,
            true,
            "Reads a text file of the project. Read a file before you change it. For a long file ask for the lines you need.",
            "The text, with a first line that says which lines these are.",
            object(
                &["path"],
                json!({ "path": path(), "start_line": number("First line, counted from 1.", 1, 100_000_000), "max_lines": number("At most this many lines. Default 1000.", 1, 2_000) }),
            ),
        ),
        make(
            "search_files",
            "Find files by name",
            C::Files,
            S::ReadOnly,
            A::Read,
            30,
            true,
            "Finds files by a pattern such as \"**/*.test.ts\" or by a part of their name.",
            "One path per line.",
            object(
                &["pattern"],
                json!({ "pattern": text("A pattern with * and **, or a part of the file name."), "path": text("Look only in this folder.") }),
            ),
        ),
        make(
            "search_in_files",
            "Search in files",
            C::Files,
            S::ReadOnly,
            A::Read,
            30,
            true,
            "Searches the text of the project's files. Use it to find where something is defined or used.",
            "Lines as path:number: text.",
            object(
                &["query"],
                json!({
                "query": text("The text to look for."),
                "regex": flag("Read the query as a regular expression."),
                "ignore_case": flag("Capital and small letters are the same."),
                "path": text("Look only in this folder or file."),
                "files": text("Look only in files that fit this pattern, such as \"*.rs\"."),
                "context": number("Lines to show before and after each hit. Default 0.", 0, 5),
                "max_results": number("Default 100.", 1, 500) }),
            ),
        ),
        make(
            "write_file",
            "Write a file",
            C::Files,
            S::ChangesFiles,
            A::Write,
            15,
            true,
            "Creates a file or replaces the whole text of one. To change a part of a file use apply_patch instead.",
            "What was written.",
            object(
                &["path", "content"],
                json!({ "path": path(), "content": text("The complete new text of the file.") }),
            ),
        ),
        make(
            "apply_patch",
            "Change a file",
            C::Files,
            S::ChangesFiles,
            A::Write,
            15,
            false,
            "Changes parts of a file. Each edit replaces old_text by new_text. old_text must be copied exactly from the file and must appear there only once, so include a few lines around the change.",
            "The change as a diff.",
            object(
                &["path", "edits"],
                json!({ "path": path(), "edits": {
                "type": "array", "minItems": 1, "maxItems": 100, "description": "The edits, applied in this order.",
                "items": { "type": "object", "additionalProperties": false, "required": ["old_text", "new_text"], "properties": {
                    "old_text": { "type": "string", "description": "The exact text to replace." },
                    "new_text": { "type": "string", "description": "The text to put there. Empty to delete." },
                    "replace_all": { "type": "boolean", "description": "Replace every place where old_text appears." } } } } }),
            ),
        ),
        make(
            "create_directory",
            "Create a folder",
            C::Files,
            S::ChangesFiles,
            A::Write,
            10,
            true,
            "Creates a folder, and the folders above it when they are missing. write_file does this by itself.",
            "The folder's path.",
            object(&["path"], json!({ "path": path() })),
        ),
        make(
            "move_file",
            "Move or rename",
            C::Files,
            S::ChangesFiles,
            A::Write,
            30,
            false,
            "Moves or renames a file or folder inside the project. Never replaces something that is already there.",
            "The old and the new path.",
            object(&["from", "to"], json!({ "from": path(), "to": text("The new path inside the project.") })),
        ),
        make(
            "delete_file",
            "Delete",
            C::Files,
            S::Destructive,
            A::Delete,
            60,
            false,
            "Deletes a file, or a folder with everything in it. The app keeps a copy, so the user can bring it back.",
            "What was deleted.",
            object(
                &["path"],
                json!({ "path": path(), "recursive": flag("Needed to delete a folder that is not empty.") }),
            ),
        ),
        make(
            "run_command",
            "Run a program",
            C::Terminal,
            S::RunsPrograms,
            A::Run,
            120,
            false,
            "Runs a program in the project folder. Give the program and its arguments separately; there is no shell, so && | > and * do not work. For something that keeps running, such as a development server, set background to true.",
            "Exit code and output.",
            object(
                &["program"],
                json!({
                "program": text("The program, such as \"npm\" or \"php\"."),
                "args": { "type": "array", "items": { "type": "string" }, "maxItems": 100, "description": "One entry for each argument, such as [\"run\", \"build\"]." },
                "folder": text("Folder inside the project to run it in. Leave out for the project folder."),
                "background": flag("Start it and go on at once. Look at it later with inspect_process."),
                "timeout_seconds": number("Stop it after this time.", 1, 3_600) }),
            ),
        ),
        make(
            crate::admin::NAME,
            "Run a program as administrator",
            C::Terminal,
            S::RunsPrograms,
            A::Run,
            600,
            false,
            "Runs a program with administrator rights, for what Windows refuses otherwise: services, the firewall, protected folders, installing something for all users. For everything else use run_command. The user sees each call and decides. There is no shell: for PowerShell give the program \"powershell\" and the arguments \"-NoProfile\", \"-Command\" and the command itself.",
            "Exit code and output.",
            object(
                &["program"],
                json!({
                "program": text("The program, such as \"netsh\" or \"powershell\"."),
                "args": { "type": "array", "items": { "type": "string" }, "maxItems": 100, "description": "One entry for each argument." },
                "folder": text("Folder inside the project to run it in. Leave out for the project folder."),
                "timeout_seconds": number("Stop it after this time. Default 600.", 1, 3_600) }),
            ),
        ),
        make(
            "inspect_process",
            "Look at a running program",
            C::Terminal,
            S::ReadOnly,
            A::Free,
            10,
            true,
            "Shows whether a program in the background is still running, and the end of its output. Without an id it lists all of them.",
            "State and output.",
            object(&[], json!({ "id": text("The id that run_command gave.") })),
        ),
        make(
            "cancel_process",
            "Stop a running program",
            C::Terminal,
            S::RunsPrograms,
            A::Free,
            10,
            true,
            "Stops a program that was started in the background, with everything it started.",
            "Its last output.",
            object(&["id"], json!({ "id": text("The id that run_command gave.") })),
        ),
        make(
            "run_tests",
            "Run the tests",
            C::Terminal,
            S::RunsPrograms,
            A::Run,
            600,
            true,
            "Runs the project's tests with the command that fits the project (cargo, npm, composer, pytest, go, dotnet …).",
            "Exit code and output.",
            object(&[], json!({ "filter": text("Only tests whose name has this in it.") })),
        ),
        make(
            "lint_code",
            "Check the code",
            C::Terminal,
            S::RunsPrograms,
            A::Run,
            300,
            true,
            "Runs the project's own code checks, such as cargo clippy or npm run lint.",
            "Exit code and output.",
            object(&[], json!({})),
        ),
        make(
            "compile_project",
            "Build the project",
            C::Terminal,
            S::RunsPrograms,
            A::Run,
            900,
            true,
            "Builds the project with the command that fits it.",
            "Exit code and output.",
            object(&[], json!({})),
        ),
        make(
            "git_status",
            "Git: status",
            C::Git,
            S::ReadOnly,
            A::Read,
            20,
            true,
            "Shows the current branch and which files changed.",
            "The branch, then one changed file per line.",
            object(&[], json!({})),
        ),
        make(
            "git_diff",
            "Git: changes",
            C::Git,
            S::ReadOnly,
            A::Read,
            30,
            true,
            "Shows what changed since the last commit, or between two versions.",
            "A diff.",
            object(
                &[],
                json!({ "path": text("Only this file or folder."), "from": text("A branch, tag or commit to compare with."), "to": text("A second one. Leave out for the files as they are now.") }),
            ),
        ),
        make(
            "git_log",
            "Git: history",
            C::Git,
            S::ReadOnly,
            A::Read,
            20,
            true,
            "Lists the latest commits.",
            "One commit per line: id, date, author, title.",
            object(
                &[],
                json!({ "path": text("Only commits that touched this file."), "count": number("Default 20.", 1, 200) }),
            ),
        ),
        make(
            "git_show",
            "Git: one commit",
            C::Git,
            S::ReadOnly,
            A::Read,
            20,
            true,
            "Shows one commit with its changes.",
            "Message and diff.",
            object(&["commit"], json!({ "commit": text("The id of the commit, or a branch or tag.") })),
        ),
        make(
            "create_branch",
            "Git: new branch",
            C::Git,
            S::ChangesFiles,
            A::Write,
            20,
            false,
            "Creates a branch and switches to it.",
            "The branch.",
            object(&["name"], json!({ "name": text("Such as \"fix/login\".") })),
        ),
        make(
            "commit_changes",
            "Git: commit",
            C::Git,
            S::ChangesFiles,
            A::Commit,
            60,
            false,
            "Commits changes in the project. Never pushes anything to a server.",
            "The new commit.",
            object(
                &["message"],
                json!({ "message": text("What changed and why."), "paths": { "type": "array", "items": { "type": "string" }, "maxItems": 500, "description": "Only these files. Leave out for everything that changed." } }),
            ),
        ),
        make(
            "merge_changes",
            "Git: merge",
            C::Git,
            S::ChangesFiles,
            A::Commit,
            60,
            false,
            "Merges another branch into the current one. If the two do not fit together, everything is put back as it was.",
            "The result.",
            object(&["branch"], json!({ "branch": text("The branch to merge in.") })),
        ),
        make(
            "fetch_url",
            "Read a web page",
            C::Web,
            S::UsesNetwork,
            A::Network,
            40,
            true,
            "Reads a page or file from the web as text. Cannot sign in anywhere and cannot reach this computer or its network.",
            "The text of the page.",
            object(
                &["url"],
                json!({ "url": text("The full address, starting with https://."), "start": number("Skip this many characters, to go on reading a long page.", 0, 100_000_000) }),
            ),
        ),
        make(
            "web_search",
            "Search the web",
            C::Web,
            S::UsesNetwork,
            A::Network,
            30,
            true,
            "Searches the web with the search service the user set up.",
            "Titles, addresses and short texts.",
            object(
                &["query"],
                json!({ "query": text("What to look for."), "max_results": number("Default 8.", 1, 20) }),
            ),
        ),
        make(
            "browser_open",
            "Open a page in a browser",
            C::Browser,
            S::UsesNetwork,
            A::Network,
            75,
            true,
            "Opens a page in a real browser, with its scripts, and shows it as text. Everything that can be used has a number, such as [3 button \"Save\"]. The browser is empty: nobody is signed in. Only to read a page, fetch_url is quicker.",
            "The page as text.",
            object(
                &["url"],
                json!({ "url": text("The full address."), "width": number("Width of the window. 390 is a phone. Default 1280.", 320, 2_560) }),
            ),
        ),
        make(
            "browser_inspect",
            "Look at the open page",
            C::Browser,
            S::ReadOnly,
            A::Free,
            45,
            true,
            "Looks at the page that is open in the browser.",
            "The page as text, a picture for the user, or what the scripts reported.",
            object(
                &[],
                json!({
                    "what": { "type": "string", "enum": ["page", "picture", "messages"], "description": "page: its text with the numbers. picture: a picture that only the user sees. messages: errors and other words of its scripts. Default page." },
                    "find": text("Only lines with these words."),
                    "start": number("Skip this many characters, to go on reading a long page.", 0, 100_000_000),
                    "whole": flag("A picture of the whole page and not only of what fits in the window.")
                }),
            ),
        ),
        make(
            "browser_interact",
            "Use the open page",
            C::Browser,
            S::ChangesOutside,
            A::Network,
            120,
            false,
            "Uses the page that is open in the browser as a person would. Give all steps you already know in one call: they are done in order and stop at the first that does not work.",
            "What was done and what is new on the page.",
            object(
                &["steps"],
                json!({
                    "steps": {
                        "type": "array", "minItems": 1, "maxItems": 20,
                        "description": "What to do, in this order.",
                        "items": object(&["do"], json!({
                            "do": { "type": "string", "enum": ["click", "type", "choose", "press", "scroll", "back", "reload", "wait"] },
                            "on": number("Number of the thing on the page. A key without it goes to the field used last.", 1, 1_000_000),
                            "text": text("type: what to write, instead of what is there. choose: the entry. press: the key, such as Enter. scroll: down, up, top or bottom. wait: words that will appear.")
                        }))
                    },
                    "agree": flag("Answer OK, not Cancel, when the page asks something in a box.")
                }),
            ),
        ),
        make(
            "inspect_schema",
            "Database: tables",
            C::Database,
            S::ReadOnly,
            A::Read,
            15,
            true,
            "Shows the tables and columns of an SQLite database file in the project.",
            "The statements that made the tables.",
            object(&["path"], json!({ "path": path() })),
        ),
        make(
            "execute_read_query",
            "Database: read",
            C::Database,
            S::ReadOnly,
            A::Read,
            30,
            true,
            "Runs one SELECT on an SQLite database file in the project. The file is opened for reading only.",
            "Rows as a table.",
            object(
                &["path", "sql"],
                json!({ "path": path(), "sql": text("One SELECT statement."), "max_rows": number("Default 100.", 1, 1_000) }),
            ),
        ),
        make(
            "execute_write_query",
            "Database: change",
            C::Database,
            S::Destructive,
            A::Commit,
            30,
            false,
            "Runs one statement that changes an SQLite database file in the project. The app keeps a copy of the file first.",
            "How many rows changed.",
            object(&["path", "sql"], json!({ "path": path(), "sql": text("One statement.") })),
        ),
        make(
            "extract_text",
            "Read a document",
            C::Documents,
            S::ReadOnly,
            A::Read,
            60,
            true,
            "Gets the text out of a PDF, Word, Excel, PowerPoint, OpenDocument or web page file in the project.",
            "The text.",
            object(
                &["path"],
                json!({ "path": path(), "start": number("Skip this many characters, to go on reading a long document.", 0, 100_000_000) }),
            ),
        ),
        make(
            "search_document",
            "Search a document",
            C::Documents,
            S::ReadOnly,
            A::Read,
            60,
            true,
            "Finds words in a document such as a PDF and shows the text around them.",
            "The places, with their surroundings.",
            object(&["path", "query"], json!({ "path": path(), "query": text("The words to look for.") })),
        ),
        make(
            "calculator",
            "Calculate",
            C::Utilities,
            S::None,
            A::Free,
            5,
            true,
            "Works out a calculation exactly. Use it for every sum instead of working it out yourself.",
            "The result.",
            object(
                &["expression"],
                json!({ "expression": text("Such as \"12 * (3 + 4) / 2\". Knows + - * / % ^, brackets, sqrt, abs, round, floor, ceil, min, max, log, ln, exp, sin, cos, tan, pi and e.") }),
            ),
        ),
        make(
            "date_time",
            "Date and time",
            C::Utilities,
            S::None,
            A::Free,
            5,
            true,
            "Tells the date and time now, or works out a date so many days away.",
            "Date, time, weekday and time zone.",
            object(
                &[],
                json!({ "time_zone": text("Such as \"Asia/Tokyo\". Leave out for this computer's."), "date": text("Start from this date (2026-12-23) instead of today."), "add_days": number("Days to add, or to take away when below zero.", -400_000, 400_000) }),
            ),
        ),
        make(
            "token_counter",
            "Count tokens",
            C::Utilities,
            S::None,
            A::Free,
            5,
            true,
            "Estimates how many tokens a text has. Also counts letters, words and lines.",
            "The counts.",
            object(&["text"], json!({ "text": text("The text to count.") })),
        ),
        make(
            "validate_json",
            "Check JSON",
            C::Utilities,
            S::None,
            A::Free,
            5,
            true,
            "Checks that a text is valid JSON, and fits a JSON Schema if one is given.",
            "\"Valid\" or the mistakes.",
            object(
                &["json"],
                json!({ "json": text("The JSON text."), "schema": { "type": "object", "description": "A JSON Schema." } }),
            ),
        ),
        make(
            "transform_text",
            "Change a text",
            C::Utilities,
            S::None,
            A::Free,
            5,
            true,
            "Does one exact operation on a text.",
            "The new text.",
            object(
                &["text", "operation"],
                json!({ "text": text("The text."), "operation": { "type": "string", "description": "What to do with it.",
                "enum": ["upper", "lower", "title", "trim_lines", "sort_lines", "unique_lines", "reverse_lines", "number_lines", "slug", "base64_encode", "base64_decode", "url_encode", "url_decode", "sha256", "format_json"] } }),
            ),
        ),
    ]
});

pub fn specs() -> &'static [Spec] {
    &SPECS
}

/// Only the exact name counts.
pub fn spec(name: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.name == name)
}
