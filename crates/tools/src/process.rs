//! Runs programs: the program and its arguments one by one, never a line for a shell; inside the project folder; without the
//! secrets of this computer in their environment; with a time limit; and with everything they start under control.
//! This is not a sandbox: a program can do what the user can do. That is why running one needs a yes.

#[cfg(target_os = "macos")]
mod mac;

use crate::job::Job;
use crate::path::{Workspace, plain};
use crate::{Access, Ctx, Failure, FailureKind, Output, Plan, Result, admin, text_of};
use domain::clock::{Clock, SystemClock};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

const HEAD: usize = 512 * 1024;
const TAIL: usize = 512 * 1024;
const MOST_IN_BACKGROUND: usize = 8;
/// What Windows answers when a program only starts with administrator rights.
const NEEDS_RIGHTS: i32 = 740;
/// A file that would run with administrator rights is shown up to this length.
const SHOWN_OF_A_FILE: usize = 60_000;

pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub folder: PathBuf,
    pub timeout: Duration,
    /// Names of variables that are passed on besides the harmless ones.
    pub allow: Vec<String>,
    pub set: Vec<(String, String)>,
    pub input: Option<Vec<u8>>,
    /// What it says about errors is kept apart from its output.
    pub apart: bool,
}

impl Launch {
    pub fn new(program: PathBuf, args: &[&str], folder: &Path) -> Self {
        Self {
            program,
            args: args.iter().map(OsString::from).collect(),
            folder: folder.to_path_buf(),
            timeout: Duration::from_secs(60),
            allow: vec![],
            set: vec![],
            input: None,
            apart: false,
        }
    }
}

pub struct Finished {
    pub code: Option<i32>,
    pub output: String,
    /// Only if it was to be kept apart.
    pub errors: String,
    /// The output as it came, for lists that a program reads. None: it was too long, and a part of it is missing.
    pub raw: Option<Vec<u8>>,
    pub took: Duration,
}

/// The beginning and the end of what a program writes, however much it is.
#[derive(Default)]
struct Written {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    total: u64,
}

impl Written {
    fn push(&mut self, bytes: &[u8]) {
        self.total += bytes.len() as u64;
        let room = HEAD - self.head.len();
        let (first, rest) = bytes.split_at(room.min(bytes.len()));
        self.head.extend_from_slice(first);
        self.tail.extend(rest);
        let over = self.tail.len().saturating_sub(TAIL);
        self.tail.drain(..over);
    }
    fn text(&self) -> String {
        let mut out = clean(&self.head);
        if !self.tail.is_empty() {
            let left_out = self.total - (self.head.len() + self.tail.len()) as u64;
            if left_out > 0 {
                out.push_str(&format!("\n[… {left_out} bytes left out here …]\n"));
            }
            let (a, b) = self.tail.as_slices();
            out.push_str(&clean(&[a, b].concat()));
        }
        out
    }
    fn raw(&self) -> Option<Vec<u8>> {
        let (a, b) = self.tail.as_slices();
        let all = [&self.head, a, b].concat();
        (all.len() as u64 == self.total).then_some(all)
    }
    fn end(&self, bytes: usize) -> String {
        let all = self.text();
        let mut from = all.len().saturating_sub(bytes);
        while !all.is_char_boundary(from) {
            from += 1;
        }
        all[from..].to_string()
    }
}

/// Without colours and without progress bars that write over themselves.
fn clean(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut line = 0;
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => out.truncate(line),
            '\n' => {
                out.push('\n');
                line = out.len();
            }
            '\u{8}' | '\u{7}' => {}
            c => out.push(c),
        }
    }
    out
}

/// What a program needs from the environment. Everything else, above all keys and tokens, stays here.
fn environment(allow: &[String]) -> Vec<(OsString, OsString)> {
    const HARMLESS: [&str; 46] = [
        "PATH",
        "PATHEXT",
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "COMSPEC",
        "TEMP",
        "TMP",
        "TMPDIR",
        "HOME",
        "HOMEDRIVE",
        "HOMEPATH",
        "USERPROFILE",
        "USERNAME",
        "USER",
        "LOGNAME",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "COMMONPROGRAMFILES",
        "COMMONPROGRAMFILES(X86)",
        "COMMONPROGRAMW6432",
        "ALLUSERSPROFILE",
        "PUBLIC",
        "OS",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TZ",
        "SHELL",
        "JAVA_HOME",
        "GOPATH",
        "GOROOT",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "NVM_DIR",
        "PNPM_HOME",
        "COMPOSER_HOME",
        "DOTNET_ROOT",
        "PHPRC",
        "PYTHONIOENCODING",
    ];
    let own = std::env::vars_os().filter(|(name, _)| {
        let name = name.to_string_lossy();
        HARMLESS.iter().any(|h| h.eq_ignore_ascii_case(&name)) || allow.iter().any(|a| a.eq_ignore_ascii_case(&name))
    });
    #[cfg(target_os = "macos")]
    let own = own.filter(|(name, _)| name != "PATH").chain([("PATH".into(), mac::folders().into())]);
    own.collect()
}

/// The folders in which programs are looked for.
fn folders() -> Option<OsString> {
    #[cfg(target_os = "macos")]
    return Some(mac::folders().into());
    #[cfg(not(target_os = "macos"))]
    std::env::var_os("PATH")
}

/// For the start of the app. On a Mac it takes a moment to find out where programs lie, so that the first one that is needed
/// does not have to wait. And without more room for open files, a few of them would use up what there is.
pub fn get_ready() {
    #[cfg(target_os = "macos")]
    {
        mac::more_files();
        std::thread::spawn(mac::folders);
    }
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\', ':']) {
        return None;
    }
    std::env::split_paths(&folders()?).filter(|f| f.is_absolute()).find_map(|f| runnable(&f.join(name)))
}

/// What helps against a program that is not installed, when more is known about that. It follows another sentence.
pub fn how_to_get(name: &str) -> &'static str {
    #[cfg(target_os = "macos")]
    if !name.contains('/') && mac::stands_in(&Path::new("/usr/bin").join(name)) {
        return " On a Mac it is part of Apple's developer tools. To install them, type xcode-select --install in the Terminal.";
    }
    let _ = name;
    ""
}

/// The file itself or, on Windows, the file with one of the endings that can be run.
pub fn runnable(path: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        let known = ["exe", "com", "bat", "cmd"];
        if path.extension().is_some_and(|e| known.iter().any(|k| e.eq_ignore_ascii_case(k))) && path.is_file() {
            return Some(path.to_path_buf());
        }
        let name = path.file_name()?.to_string_lossy().into_owned();
        return known.iter().map(|k| path.with_file_name(format!("{name}.{k}"))).find(|p| p.is_file());
    }
    #[cfg(target_os = "macos")]
    if mac::stands_in(path) {
        return None;
    }
    path.is_file().then(|| path.to_path_buf())
}

pub struct Started {
    pub child: Child,
    pub job: Job,
}

/// While somebody has this, nobody else starts a program. Windows gives a new program everything that can be passed on at
/// that moment, so what is meant for one of them could reach another.
pub(crate) struct Alone(#[allow(dead_code)] MutexGuard<'static, ()>);

pub(crate) fn alone() -> Alone {
    static ONE: Mutex<()> = Mutex::new(());
    Alone(lock(&ONE))
}

/// Starts a program with pipes for its input and output.
pub fn start(launch: &Launch) -> Result<Started> {
    alone().start(launch)
}

impl Alone {
    pub(crate) fn start(&self, launch: &Launch) -> Result<Started> {
        let input = if launch.input.is_some() { Stdio::piped() } else { Stdio::null() };
        self.start_between(launch, input, Stdio::piped())
    }

    /// The same, with ends that are already there for its input and output.
    pub(crate) fn start_between(&self, launch: &Launch, input: Stdio, output: Stdio) -> Result<Started> {
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .current_dir(&launch.folder)
            .env_clear()
            .envs(environment(&launch.allow))
            // No questions, no colours, no pager: nobody sits in front of it.
            .envs([
                ("CI", "1"),
                ("NO_COLOR", "1"),
                ("TERM", "dumb"),
                ("GIT_TERMINAL_PROMPT", "0"),
                ("GIT_PAGER", "cat"),
                ("PAGER", "cat"),
                ("PYTHONIOENCODING", "utf-8"),
                ("PYTHONUTF8", "1"),
            ])
            .envs(launch.set.iter().map(|(k, v)| (k, v)))
            .stdin(input)
            .stdout(output)
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(crate::job::FLAGS);
        #[cfg(unix)]
        command.process_group(0);
        let name = launch.program.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let child = command.spawn().map_err(|e| {
            Failure::failed(if cfg!(windows) && e.raw_os_error() == Some(NEEDS_RIGHTS) {
                format!(
                    "{name} only starts with administrator rights, and it was started without them. Nothing was run."
                )
            } else {
                format!("{name} could not be started: {e}")
            })
        })?;
        #[cfg(windows)]
        let job = Job::hold(child.raw_handle(), child.id());
        #[cfg(unix)]
        let job = Job::hold(child.id());
        // Without the job nothing could stop what it starts, so then it does not run at all.
        let job = job.map_err(|e| Failure::failed(format!("{name} could not be started: {e}")))?;
        Ok(Started { child, job })
    }
}

fn collect(
    from: Option<impl AsyncRead + Unpin + Send + 'static>,
    into: &Arc<Mutex<Written>>,
) -> tokio::task::JoinHandle<()> {
    let into = into.clone();
    tokio::spawn(async move {
        let Some(mut from) = from else { return };
        let mut buffer = vec![0u8; 16 * 1024];
        while let Ok(n @ 1..) = from.read(&mut buffer).await {
            lock(&into).push(&buffer[..n]);
        }
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs a program to its end.
pub async fn execute(launch: &Launch, cancel: &CancellationToken) -> Result<Finished> {
    let begun = Instant::now();
    let Started { mut child, job } = start(launch)?;
    let written = Arc::new(Mutex::new(Written::default()));
    let errors = if launch.apart { Arc::default() } else { written.clone() };
    let readers = [collect(child.stdout.take(), &written), collect(child.stderr.take(), &errors)];
    if let (Some(input), Some(mut pipe)) = (launch.input.clone(), child.stdin.take()) {
        tokio::spawn(async move {
            let _ = pipe.write_all(&input).await;
        });
    }
    let end = tokio::select! {
        status = child.wait() => Ok(status),
        _ = cancel.cancelled() => Err(Failure::new(FailureKind::Cancelled, "Stopped.")),
        _ = tokio::time::sleep(launch.timeout) => Err(Failure::new(FailureKind::Timeout, format!("Stopped after {} seconds.", launch.timeout.as_secs_f64()))),
    };
    if end.is_err() {
        job.kill();
    }
    // Its last words may still be on their way to us, also when it was stopped.
    let all = async {
        for reader in readers {
            let _ = reader.await;
        }
    };
    // A helper it left behind may keep the output open for ever.
    let _ = tokio::time::timeout(Duration::from_millis(700), all).await;
    if end.is_ok() {
        job.kill();
    }
    let output = lock(&written).text();
    match end {
        Ok(status) => {
            let status = status.map_err(|e| Failure::failed(e.to_string()))?;
            let errors = if launch.apart { lock(&errors).text() } else { String::new() };
            Ok(Finished { code: status.code(), output, errors, raw: lock(&written).raw(), took: begun.elapsed() })
        }
        Err(mut failure) => {
            let last = output.trim_end();
            if !last.is_empty() {
                failure.message.push_str(&format!(" The last output was:\n{}", crate::middle_cut(last, 4_000)));
            }
            Err(failure)
        }
    }
}

// In the background ----------------------------------------------------------------------------

struct Running {
    id: String,
    title: String,
    owner: String,
    since: Instant,
    written: Arc<Mutex<Written>>,
    /// None while it runs, then its exit code if it has one, and when that was.
    end: Mutex<Option<(Option<i32>, i64)>>,
    stop: CancellationToken,
}

/// Programs that keep running while the work goes on, such as a development server.
#[derive(Default)]
pub struct Processes {
    all: Mutex<HashMap<String, Arc<Running>>>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Background {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub seconds: u64,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub ended_at: Option<i64>,
    pub output: String,
}

impl Processes {
    fn begin(&self, launch: &Launch, title: String, owner: &str) -> Result<Arc<Running>> {
        let mut all = lock(&self.all);
        if all.values().filter(|r| lock(&r.end).is_none()).count() >= MOST_IN_BACKGROUND {
            return Err(Failure::failed(format!(
                "{MOST_IN_BACKGROUND} programs are already running in the background. Stop one first."
            )));
        }
        let Started { mut child, job } = start(launch)?;
        let written = Arc::new(Mutex::new(Written::default()));
        collect(child.stdout.take(), &written);
        collect(child.stderr.take(), &written);
        let running = Arc::new(Running {
            id: domain::ids::new_id("proc"),
            title,
            owner: owner.to_string(),
            since: Instant::now(),
            written,
            end: Mutex::new(None),
            stop: CancellationToken::new(),
        });
        all.insert(running.id.clone(), running.clone());
        let own = running.clone();
        tokio::spawn(async move {
            let code = tokio::select! {
                status = child.wait() => status.ok().and_then(|s| s.code()),
                _ = own.stop.cancelled() => {
                    job.kill();
                    child.wait().await.ok().and_then(|s| s.code())
                }
            };
            drop(job);
            *lock(&own.end) = Some((code, SystemClock.now()));
        });
        Ok(running)
    }

    fn view(r: &Running, bytes: usize) -> Background {
        let end = *lock(&r.end);
        Background {
            id: r.id.clone(),
            title: r.title.clone(),
            owner: r.owner.clone(),
            seconds: r.since.elapsed().as_secs(),
            running: end.is_none(),
            exit_code: end.and_then(|(code, _)| code),
            ended_at: end.map(|(_, at)| at),
            output: lock(&r.written).end(bytes),
        }
    }

    pub fn list(&self) -> Vec<Background> {
        let mut out: Vec<Background> = lock(&self.all).values().map(|r| Self::view(r, 2_000)).collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn look(&self, id: &str, bytes: usize) -> Option<Background> {
        lock(&self.all).get(id).map(|r| Self::view(r, bytes))
    }

    pub async fn stop(&self, id: &str) -> Option<Background> {
        let running = lock(&self.all).get(id).cloned()?;
        running.stop.cancel();
        for _ in 0..100 {
            if lock(&running.end).is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Some(Self::view(&running, 4_000))
    }

    /// When a run ends, so does what it started.
    pub fn stop_all_of(&self, owner: &str) {
        for r in lock(&self.all).values().filter(|r| r.owner == owner) {
            r.stop.cancel();
        }
    }

    pub fn stop_all(&self) {
        for r in lock(&self.all).values() {
            r.stop.cancel();
        }
    }
}

// What needs a closer look ---------------------------------------------------------------------

fn stem(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    for end in [".exe", ".cmd", ".bat", ".com"] {
        if let Some(rest) = name.strip_suffix(end) {
            return rest.to_string();
        }
    }
    name
}

/// Whether a program is given code instead of the name of a file: -c, and also -Ic, -pe, --eval=x and -recho(1);
fn runs_text(name: &str, args: &[String]) -> bool {
    // Letters that stand for code, and letters with a value of their own, which may follow at once or as the next word.
    let (code, value) = match name {
        "python" | "python3" | "py" | "pypy" | "pypy3" => ("c", "WXQ"),
        "node" | "nodejs" | "bun" | "deno" => ("ep", "rC"),
        "php" => ("rBRE", "dczftSF"),
        "ruby" | "jruby" => ("e", "rICEFKWxT"),
        "perl" => ("eE", "IMmFxCD"),
        "lua" | "luajit" | "rscript" | "r" | "julia" | "groovy" | "elixir" | "swift" => ("eE", ""),
        "awk" | "gawk" | "mawk" => return !args.iter().any(|a| a.starts_with("-f") || a.starts_with("--file")),
        _ => return false,
    };
    // A script can also be written as an address.
    if args.iter().any(|a| a.contains("data:")) {
        return true;
    }
    let mut rest = args.iter().peekable();
    while let Some(arg) = rest.next() {
        if arg == "--" {
            return false;
        }
        // From another program, or typed.
        if arg == "-" || (name == "deno" && arg == "eval") {
            return true;
        }
        if let Some(long) = arg.strip_prefix("--") {
            if matches!(long.split('=').next(), Some("eval" | "print" | "run-code" | "process-code")) {
                return true;
            }
            // The next word may be its value or already the script. What comes after it is looked at in both cases.
            if !long.contains('=') && rest.peek().is_some_and(|next| !next.starts_with('-')) {
                rest.next();
            }
        } else if let Some(letters) = arg.strip_prefix('-') {
            // "python -m pytest -c x": from here on the words belong to the module.
            if code == "c" && letters.contains('m') && !letters.contains('c') {
                return false;
            }
            for (at, letter) in letters.char_indices() {
                if code.contains(letter) {
                    return true;
                }
                if value.contains(letter) {
                    if at + letter.len_utf8() == letters.len() {
                        rest.next();
                    }
                    break;
                }
            }
        } else {
            return false;
        }
    }
    false
}

/// The words of a command without its options. `with_value`: options that take the next word.
fn words<'a>(args: &'a [String], with_value: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if with_value.contains(&arg.as_str()) {
            rest.next();
        } else if !arg.starts_with(['-', '+']) {
            out.push(arg.as_str());
        }
    }
    out
}

fn risk_of_git(args: &[String]) -> Option<&'static str> {
    let harmless = ["--no-pager", "-P", "--no-optional-locks", "--literal-pathspecs"];
    let mut rest = args.iter().map(String::as_str).skip_while(|a| harmless.contains(a));
    let command = rest.next().unwrap_or("");
    let rest: Vec<&str> = rest.collect();
    let has = |flags: &[&str]| rest.iter().any(|a| flags.contains(a));
    Some(match command {
        "" | "--version" | "--help" | "-v" | "-h" => return None,
        // -c, -C, --git-dir, --exec-path: another folder, or settings that can name programs.
        _ if command.starts_with('-') => "Changes how git works for this command.",
        "push" => "Sends your code to a server.",
        "reset" if !has(&["--hard", "--merge", "--keep"]) => return None,
        "branch" | "tag" if !has(&["-d", "-D", "--delete", "-f", "--force", "-m", "-M", "--move"]) => return None,
        "branch" | "tag" => "Deletes or renames a branch or a tag.",
        "grep" if !rest.iter().any(|a| a.starts_with("-O") || a.starts_with("--open")) => return None,
        "clean" | "reset" | "restore" | "checkout" | "stash" | "rebase" | "rm" | "filter-branch" | "gc" | "prune"
        | "reflog" | "update-ref" | "worktree" | "sparse-checkout" => "Can throw away changes that were not committed.",
        "config" | "remote" | "submodule" | "hook" | "lfs" | "maintenance" => "Changes how git works in this project.",
        "status" | "diff" | "log" | "show" | "blame" | "shortlog" | "describe" | "ls-files" | "ls-tree"
        | "rev-parse" | "rev-list" | "merge-base" | "name-rev" | "count-objects" | "check-ignore" | "check-attr"
        | "version" | "help" | "add" | "commit" | "switch" | "merge" | "mv" | "init" | "cherry-pick" | "revert"
        | "apply" | "am" | "fetch" | "pull" => return None,
        _ => "This is not one of git's usual commands.",
    })
}

/// Why a command always needs a yes, in words for the user. Allowing a program once never covers these.
pub fn risk(program: &str, args: &[String]) -> Option<String> {
    let name = stem(program);
    if runs_text(&name, args) {
        return Some("Runs code that the model wrote just now.".into());
    }
    let with_value: &[&str] = match name.as_str() {
        "npm" | "pnpm" | "yarn" | "bun" => {
            &["--prefix", "-w", "--workspace", "--registry", "--userconfig", "--dir", "-C", "--filter", "-F", "--cwd"]
        }
        "cargo" => &["--config", "-Z", "-C", "--color"],
        "composer" => &["-d", "--working-dir"],
        _ => &[],
    };
    let words: Vec<String> = words(args, with_value).into_iter().map(str::to_ascii_lowercase).collect();
    let word = |n: usize| words.get(n).map_or("", String::as_str);
    let first = word(0);
    let has = |flags: &[&str]| args.iter().any(|a| flags.contains(&a.to_ascii_lowercase().as_str()));
    let why = match name.as_str() {
        "cmd" | "powershell" | "pwsh" | "bash" | "sh" | "zsh" | "fish" | "dash" | "ksh" | "wsl" | "cscript"
        | "wscript" | "mshta" | "busybox" | "env" | "xargs" | "start" | "conhost" => {
            "Starts a shell, which can do anything you can do."
        }
        "rm" | "rmdir" | "del" | "erase" | "rd" | "shred" | "dd" | "cipher" | "rimraf" => {
            "Deletes files without keeping a copy."
        }
        "find" if has(&["-delete", "-exec", "-execdir", "-ok", "-okdir"]) => {
            "Can delete files or start other programs."
        }
        "sudo" | "su" | "doas" | "runas" | "gsudo" => "Asks for administrator rights.",
        "reg" | "regedit" | "regsvr32" | "rundll32" | "schtasks" | "sc" | "net" | "netsh" | "bcdedit" | "diskpart"
        | "format" | "shutdown" | "takeown" | "icacls" | "cacls" | "attrib" | "setx" | "wmic" | "systemctl"
        | "launchctl" | "crontab" | "chown" | "mount" | "umount" | "taskkill" | "kill" | "killall" | "pkill"
        | "defaults" | "csrutil" => "Changes the system or stops other programs.",
        "winget" | "choco" | "scoop" | "msiexec" | "apt" | "apt-get" | "yum" | "dnf" | "pacman" | "brew" | "snap" => {
            "Installs or removes software on this computer."
        }
        "curl" | "wget" | "scp" | "sftp" | "ftp" | "ssh" | "rsync" | "nc" | "ncat" | "telnet" | "bitsadmin"
        | "certutil" | "rclone" => "Can send files to other computers.",
        "gh" | "glab" | "aws" | "gcloud" | "az" | "kubectl" | "terraform" | "tofu" | "pulumi" | "ansible"
        | "ansible-playbook" | "firebase" | "vercel" | "netlify" | "wrangler" | "heroku" | "fly" | "flyctl"
        | "doctl" | "railway" | "supabase" | "stripe" | "twine" => "Changes things outside this computer.",
        "mysql" | "mariadb" | "mysqladmin" | "psql" | "dropdb" | "pg_restore" | "sqlcmd" | "sqlite3" | "mongosh"
        | "mongo" | "redis-cli" => "Can change or delete data in a database.",
        "git" => risk_of_git(args)?,
        "npx" | "bunx" | "uvx" | "pipx" => "Downloads a program and runs it.",
        "npm" | "pnpm" | "yarn" | "bun" => match first {
            "publish" | "unpublish" | "deprecate" | "login" | "adduser" | "logout" | "token" | "owner" | "access" => {
                "Publishes or changes a package under your name."
            }
            "dlx" | "exec" | "x" | "create" | "init" if !word(1).is_empty() => "Downloads a program and runs it.",
            _ if has(&["-g", "--global", "--location=global"]) || first == "global" => {
                "Installs software for the whole computer."
            }
            _ => return None,
        },
        "cargo" => match first {
            "publish" | "yank" | "login" | "owner" => "Publishes or changes a package under your name.",
            "install" | "uninstall" => "Installs software for the whole computer.",
            _ => return None,
        },
        "python" | "python3" | "py" if args.first().is_some_and(|a| a == "-m") => match args.get(1).map(String::as_str)
        {
            Some(module @ ("pip" | "pipx" | "uv")) => return risk(module, &args[2..]),
            _ => return None,
        },
        "pip" | "pip3" | "gem" | "go" | "uv"
            if matches!(first, "install" | "uninstall" | "tool" | "push")
                || (name == "uv" && first == "pip" && matches!(word(1), "install" | "uninstall")) =>
        {
            "Installs software for the whole computer."
        }
        "go" | "deno" if first == "run" && words.iter().any(|w| w.contains('@') || w.contains("://")) => {
            "Downloads a program and runs it."
        }
        "dotnet" if first == "tool" || first == "nuget" => "Installs or publishes a package.",
        "mvn" | "mvnw" | "gradle" | "gradlew" if words.iter().any(|w| w == "deploy" || w.ends_with("publish")) => {
            "Publishes a package."
        }
        "composer" if first == "global" => "Installs software for the whole computer.",
        "docker" | "podman" => "Works with containers, which can reach files outside the project.",
        "osascript" => "Can control other programs.",
        _ => return None,
    };
    Some(why.into())
}

/// The name under which a program is asked about. Windows does not care about its ending or its capital letters.
fn known_as(program: &str) -> String {
    if cfg!(windows) { stem(program) } else { program.to_string() }
}

/// "skill:pdf/scripts/fill.py" is the file scripts/fill.py of the skill pdf, and "skill:pdf/" its whole folder.
fn in_skill(text: &str) -> Option<(&str, &str)> {
    let (skill, file) = text.strip_prefix("skill:")?.split_once(['/', '\\'])?;
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (!skill.is_empty() && skill.bytes().all(plain)).then_some((skill, file))
}

fn skill_file(skill: &str, file: &str, ctx: &Ctx) -> Result<PathBuf> {
    let none = || Failure::invalid(format!("There is no skill \"{skill}\" here."));
    ctx.skills.as_ref().ok_or_else(none)?.find(skill, file)
}

/// An argument that is such a name, or has one behind a "=": what stands before it, the skill, and the file.
fn names_a_file(arg: &str) -> Option<(&str, &str, &str)> {
    let (option, name) = arg.split_at(arg.find("=skill:").map_or(0, |at| at + 1));
    in_skill(name).map(|(skill, file)| (option, skill, file))
}

/// What a remembered yes covers: exactly this command, in this folder. One more word can change everything about it, so a yes
/// for "cargo test" says nothing about "cargo test --config x".
fn subject(line: &str, folder: &str) -> String {
    if folder == "." { line.to_string() } else { format!("{folder}> {line}") }
}

/// Every part of an argument that could be a path: --out=x, -ox, /out:C:\x, a,b.
fn paths_in(arg: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for part in arg.split(['=', ',', ';', '"', '\'', '@']).filter(|p| !p.is_empty() && !p.contains("://")) {
        let short = part.strip_prefix('-').filter(|p| !p.starts_with('-'));
        match short.map(|p| p.split_at(p.chars().next().map_or(0, char::len_utf8))) {
            Some((_, rest)) => out.push(rest),
            None if part.starts_with("--") => {}
            None => out.push(part),
        }
        // A drive can also stand in the middle, behind an option of a Windows program.
        for (at, _) in part.match_indices([':']).filter(|(at, _)| *at > 1) {
            let drive = part[..at].ends_with(|c: char| c.is_ascii_alphabetic())
                && (part.starts_with('/') || part[at + 1..].starts_with(['\\', '/']))
                && !part[..at - 1].ends_with(|c: char| c.is_alphanumeric());
            if drive {
                out.push(&part[at - 1..]);
            }
        }
    }
    out
}

/// Arguments that lead out of the project.
fn outside(w: &Workspace, folder: &Path, args: &[String]) -> Option<String> {
    let leads_out = |value: &str| {
        // The home folder. And another computer: only looking for it would already greet it with the user's name.
        if value == "~" || ["~/", "~\\", "\\\\", "//"].iter().any(|start| value.starts_with(start)) {
            return true;
        }
        // "D:x" is a file in whatever folder that drive stands in.
        if cfg!(windows)
            && matches!(value.as_bytes(), [d, b':', rest @ ..] if d.is_ascii_alphabetic() && !rest.starts_with(b"\\") && !rest.starts_with(b"/"))
        {
            return true;
        }
        let path = Path::new(value);
        let absolute = path.is_absolute() || (cfg!(windows) && value.starts_with('\\'));
        let climbs = path.components().any(|c| c == std::path::Component::ParentDir);
        if !absolute && !climbs {
            return false;
        }
        let whole = if absolute { path.to_path_buf() } else { folder.join(path) };
        match whole.canonicalize() {
            Ok(real) => !plain(real).starts_with(w.root()),
            Err(_) => climbs || w.target(value).is_err(),
        }
    };
    // The address of a page is no path, unless it is the address of a file.
    let is_file = |arg: &str| {
        let low = arg.to_ascii_lowercase();
        low.match_indices("file:").any(|(at, _)| !low[..at].ends_with(|c: char| c.is_alphanumeric()))
    };
    args.iter().find(|arg| is_file(arg) || paths_in(arg).into_iter().any(&leads_out)).cloned()
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// A command as text. It stands for exactly these words and no others, however they are cut.
fn shown(program: &str, args: &[String]) -> String {
    std::iter::once(program).chain(args.iter().map(String::as_str)).map(quoted).collect::<Vec<_>>().join(" ")
}

fn quoted(word: &str) -> String {
    if !word.is_empty() && !word.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"') {
        return word.to_string();
    }
    // As programs on Windows read it: a "\" counts double only in front of a quote.
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in word.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    out
}

/// How a test program is told to run only some of the tests. None: nobody knows, and a word it takes for something else could
/// do anything. "make test deploy" is two orders.
fn only_some(program: &str, args: &[String], filter: &str) -> Option<Vec<String>> {
    let list = |words: &[&str]| Some(words.iter().map(|w| w.to_string()).collect());
    match stem(program).as_str() {
        "cargo" | "pnpm" | "yarn" | "bun" | "npx" | "jest" | "vitest" | "pytest" => list(&[filter]),
        "npm" => list(&["--", filter]),
        "go" => list(&["-run", filter]),
        "python" | "python3" | "py" if args.iter().any(|a| a == "pytest" || a == "unittest") => list(&["-k", filter]),
        "node" => list(&[&format!("--test-name-pattern={filter}")]),
        "php" | "dotnet" | "phpunit" | "pest" => list(&["--filter", filter]),
        "composer" => list(&["--", "--filter", filter]),
        "gradle" | "gradlew" => list(&["--tests", filter]),
        "mvn" | "mvnw" => list(&[&format!("-Dtest={filter}")]),
        _ => None,
    }
}

/// The program, its arguments, and how many of them the user has to agree to: which of the tests run is not one of them.
fn line(name: &str, args: &Value, ctx: &Ctx) -> Result<(String, Vec<String>, usize)> {
    if matches!(name, "run_command" | admin::NAME) {
        let program = text_of(args, "program").trim().to_string();
        let list = strings(&args["args"]);
        if program.contains(char::is_whitespace) && list.is_empty() && !program.contains(['/', '\\']) {
            return Err(Failure::invalid(format!(
                "\"{program}\" is a whole line. Give the program in \"program\" and each argument in \"args\"."
            )));
        }
        let all = list.len();
        return Ok((program, list, all));
    }
    let own = match name {
        "run_tests" => &ctx.commands.test,
        "lint_code" => &ctx.commands.lint,
        _ => &ctx.commands.build,
    };
    let mut words = if own.is_empty() { detect(ctx.workspace()?.root(), name)? } else { own.clone() };
    let program = words.remove(0);
    let fixed = words.len();
    if let Some(filter) = args["filter"].as_str().map(str::trim).filter(|f| !f.is_empty()) {
        if filter.starts_with(['-', '+', '@', '/']) || filter.contains("://") {
            return Err(Failure::invalid("The filter must be a part of a test's name."));
        }
        let more = only_some(&program, &words, filter).ok_or_else(|| {
            Failure::invalid(format!(
                "Nobody knows how {program} is told to run only some tests. Leave the filter out, or use run_command."
            ))
        })?;
        words.extend(more);
    }
    Ok((program, words, fixed))
}

/// The usual command for the kind of project this is.
pub fn detect(root: &Path, what: &str) -> Result<Vec<String>> {
    let has = |name: &str| root.join(name).exists();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap_or_default();
    let script = |file: &str, names: &[&str]| -> Option<String> {
        let json: Value = serde_json::from_str(&read(file)).ok()?;
        names
            .iter()
            .find(|n| {
                json["scripts"][**n].as_str().is_some_and(|s| !s.contains("no test specified"))
                    || json["scripts"][**n].is_array()
            })
            .map(|n| n.to_string())
    };
    let words = |line: &str| Ok(line.split(' ').map(str::to_string).collect());
    let pick = |test: &str, lint: &str, build: &str| match what {
        "run_tests" => test.to_string(),
        "lint_code" => lint.to_string(),
        _ => build.to_string(),
    };
    if has("Cargo.toml") {
        return words(&pick("cargo test", "cargo clippy --all-targets", "cargo build"));
    }
    if has("artisan") && what == "run_tests" {
        return words("php artisan test");
    }
    if has("composer.json") {
        let names: &[&str] = match what {
            "run_tests" => &["test", "tests", "phpunit"],
            "lint_code" => &["lint", "check", "analyse", "phpstan", "cs"],
            _ => &["build"],
        };
        if let Some(script) = script("composer.json", names) {
            return words(&format!("composer {script}"));
        }
        for (tool, line, kind) in [
            ("vendor/bin/pest", "php vendor/bin/pest", "run_tests"),
            ("vendor/bin/phpunit", "php vendor/bin/phpunit", "run_tests"),
            ("vendor/bin/phpstan", "php vendor/bin/phpstan analyse --no-progress", "lint_code"),
            ("vendor/bin/pint", "php vendor/bin/pint --test", "lint_code"),
        ] {
            if kind == what && has(tool) {
                return words(line);
            }
        }
    }
    if has("package.json") {
        let names: &[&str] = match what {
            "run_tests" => &["test", "test:unit", "tests"],
            "lint_code" => &["lint", "check", "typecheck", "type-check"],
            _ => &["build", "compile"],
        };
        if let Some(script) = script("package.json", names) {
            let manager = if has("pnpm-lock.yaml") {
                "pnpm"
            } else if has("yarn.lock") {
                "yarn"
            } else if has("bun.lockb") || has("bun.lock") {
                "bun"
            } else {
                "npm"
            };
            return words(&format!("{manager} run {script}"));
        }
        if what == "run_tests" && has("tests") {
            return words("node --test");
        }
    }
    if has("go.mod") {
        return words(&pick("go test ./...", "go vet ./...", "go build ./..."));
    }
    if ["pyproject.toml", "pytest.ini", "setup.py", "requirements.txt", "tox.ini"].iter().any(|f| has(f)) {
        return words(&pick("python -m pytest -q", "python -m ruff check .", "python -m compileall -q ."));
    }
    let any = |ends: &[&str]| {
        std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| ends.iter().any(|x| e.file_name().to_string_lossy().ends_with(x)))
    };
    if any(&[".sln", ".slnx", ".csproj", ".fsproj"]) {
        return words(&pick("dotnet test", "dotnet format --verify-no-changes", "dotnet build"));
    }
    if has("pom.xml") {
        return words(&pick("mvn -q test", "mvn -q verify", "mvn -q package"));
    }
    if has("Makefile") {
        let target = pick("test", "lint", "build");
        if read("Makefile").lines().any(|l| l.starts_with(&format!("{target}:"))) {
            return words(&format!("make {target}"));
        }
    }
    let kind = pick("tests", "checks", "build");
    Err(Failure::invalid(format!(
        "No command for the {kind} of this project was found. Use run_command, or ask the user to set one in the project's settings."
    )))
}

struct Ready {
    program: PathBuf,
    name: String,
    args: Vec<String>,
    /// The same as the program gets them: with the places of files that belong to skills.
    given: Vec<OsString>,
    /// How many of the arguments a yes has to name.
    fixed: usize,
    folder: PathBuf,
}

fn prepare(name: &str, args: &Value, ctx: &Ctx) -> Result<Ready> {
    let w = ctx.workspace()?;
    let (program_name, mut list, fixed) = line(name, args, ctx)?;
    let folder = w.existing(text_of(args, "folder"))?;
    if !folder.is_dir() {
        return Err(Failure::invalid("\"folder\" must be a folder."));
    }
    let mut given: Vec<OsString> = list.iter().map(OsString::from).collect();
    let mut of_skill = None;
    if name == "run_command" {
        of_skill = in_skill(&program_name);
        for (arg, given) in list.iter_mut().zip(&mut given) {
            let Some((option, skill, file)) = names_a_file(arg) else { continue };
            *given = OsString::from(option);
            given.push(skill_file(skill, file, ctx)?);
            // A file has one name, or a remembered yes would not hold for it the next time.
            *arg = format!("{option}skill:{skill}/{}", file.replace('\\', "/"));
        }
    }
    let (program, name) = if let Some((skill, file)) = of_skill {
        let path = runnable(&skill_file(skill, file, ctx)?).ok_or_else(|| {
            Failure::invalid(format!(
                "This computer cannot run \"{program_name}\" by itself. Run the program it is written for, such as python or node, and give this name as its first argument."
            ))
        })?;
        (path, program_name.replace('\\', "/"))
    } else if program_name.contains(['/', '\\']) {
        // A program of the project itself, such as vendor/bin/pint. On Windows its runnable twin has another ending.
        let inside = w.existing(&program_name).or_else(|e| w.target(&program_name).map_err(|_| e));
        let path = inside?;
        let path = runnable(&path)
            .ok_or_else(|| Failure::invalid(format!("\"{program_name}\" is not a program this computer can run.")))?;
        // Its place belongs to its name: x/cargo.cmd is not the cargo that a yes was given for.
        let name = w.show(&path);
        (path, if name.contains('/') { name } else { format!("./{name}") })
    } else {
        let path = find_program(&program_name).ok_or_else(|| {
            let more =
                if matches!(program_name.as_str(), "ls" | "dir" | "cat" | "type" | "echo" | "cd" | "copy" | "mkdir") {
                    " Use the file tools for that."
                } else {
                    how_to_get(&program_name)
                };
            Failure::new(FailureKind::NotFound, format!("The program \"{program_name}\" is not installed.{more}"))
        })?;
        (path, known_as(&program_name))
    };
    Ok(Ready { program, name, args: list, given, fixed, folder })
}

pub fn plan(name: &str, args: &Value, ctx: &Ctx) -> Result<Plan> {
    match name {
        "inspect_process" => return Ok(Plan::new(Access::Free, "Look at a running program")),
        "cancel_process" => return Ok(Plan::new(Access::Free, "Stop a running program")),
        _ => {}
    }
    let ready = prepare(name, args, ctx)?;
    let w = ctx.workspace()?;
    let line = shown(&ready.name, &ready.args);
    let folder = w.show(&ready.folder);
    let stays = args["background"] == true;
    let mut summary = format!("Run {}", crate::middle_cut(&line, 300));
    if folder != "." {
        summary.push_str(&format!(" in the folder {folder}"));
    }
    if stays {
        summary.push_str(" and leave it running");
    }
    let mut plan = Plan::new(Access::Run, summary);
    plan.risk = risk(&ready.name, &ready.args)
        .or_else(|| outside(w, &ready.folder, &ready.args).map(|a| format!("Uses something outside the project: {a}")));
    let named = shown(&ready.name, &ready.args[..ready.fixed]);
    plan.subject = Some(subject(&named, &folder));
    plan.about = vec![named];
    plan.details = json!({ "program": ready.program.to_string_lossy(), "args": ready.args, "folder": folder, "line": line, "background": stays });
    if name == admin::NAME {
        plan.summary.push_str(", with administrator rights");
        let all = "With administrator rights it can change everything on this computer.";
        plan.risk = Some(plan.risk.take().map_or_else(|| all.into(), |more| format!("{all} {more}")));
        plan.stamp = Some(stamp(&ready, w)?);
        plan.details["admin"] = true.into();
        plan.details["windows_asks"] = ctx.admin.as_ref().is_some_and(|a| !a.are_on()).into();
        plan.details["runs"] = own_files(&ready, w)
            .iter()
            .map(|f| {
                let text = std::fs::read(f).ok().filter(|b| b.len() <= 4 * 1024 * 1024).and_then(|b| crate::decode(&b));
                let (lines, cut) = text.as_ref().map_or((0, false), |t| (t.lines().count(), t.len() > SHOWN_OF_A_FILE));
                let text = text.map(|t| crate::middle_cut(&t, SHOWN_OF_A_FILE));
                json!({ "path": w.show(f), "text": text, "lines": lines, "cut": cut })
            })
            .collect();
    }
    Ok(plan)
}

/// The files of the project that a command names, the program itself included. What stands in them is what really runs, and
/// an agent may have written it.
fn own_files(ready: &Ready, w: &Workspace) -> Vec<PathBuf> {
    let folder = w.show(&ready.folder);
    let there = |name: &str| {
        let alone = folder == "." || Path::new(name).is_absolute();
        // It never looks outside, not even for whether something is there: that could greet another computer.
        w.existing(&if alone { name.to_string() } else { format!("{folder}/{name}") }).ok().filter(|p| p.is_file())
    };
    let mut out: Vec<PathBuf> = Some(ready.program.clone()).filter(|p| p.starts_with(w.root())).into_iter().collect();
    for name in ready.args.iter().flat_map(|a| std::iter::once(a.as_str()).chain(paths_in(a))) {
        if let Some(file) = there(name).filter(|f| !out.contains(f)) {
            out.push(file);
        }
    }
    out
}

/// What the user has agreed to when they said yes: this program, and these files with this in them.
fn stamp(ready: &Ready, w: &Workspace) -> Result<String> {
    let mut all = ready.program.to_string_lossy().into_owned();
    for file in own_files(ready, w) {
        let hash = crate::hash_file(&file).map_err(|e| Failure::failed(format!("{}: {e}", w.show(&file))))?;
        all.push_str(&format!("\n{}\n{hash}", file.display()));
    }
    Ok(crate::hash(all.as_bytes()))
}

fn launch_of(ready: &Ready, name: &str, args: &Value, ctx: &Ctx) -> Launch {
    let seconds = args["timeout_seconds"].as_u64().unwrap_or(match name {
        "run_command" => ctx.seconds,
        _ => crate::spec(name).map_or(ctx.seconds, |s| s.timeout_ms / 1000).max(ctx.seconds),
    });
    Launch {
        args: ready.given.clone(),
        timeout: Duration::from_secs(seconds),
        allow: ctx.env.clone(),
        ..Launch::new(ready.program.clone(), &[], &ready.folder)
    }
}

fn report(line: &str, done: &Finished) -> Output {
    let code = done.code.map_or("none".to_string(), |c| c.to_string());
    let body = if done.output.trim().is_empty() { "(no output)" } else { done.output.trim_end() };
    let text = format!("$ {line}\nexit code {code}, {:.1} s\n{body}", done.took.as_secs_f64());
    let summary = match done.code {
        Some(0) => format!("{line}: done"),
        _ => format!("{line}: exit code {code}"),
    };
    Output { untrusted: true, exit_code: done.code, ..Output::new(summary, text) }
}

/// Runs a command with administrator rights. The user has said yes to it, and Windows asks them too when the rights are not
/// switched on yet.
pub async fn with_rights(args: &Value, plan: &Plan, ctx: &Ctx) -> Result<Output> {
    let rights = ctx.admin.as_ref().ok_or_else(|| Failure::refused("There are no administrator rights here."))?;
    let helper = tokio::select! {
        helper = rights.get() => helper.map_err(|f| {
            let more = if f.kind == FailureKind::Refused { " Do not ask for these rights again." } else { "" };
            Failure { message: format!("{} Nothing was run.{more}", f.message), ..f }
        })?,
        _ = ctx.cancel.cancelled() => return Err(Failure::new(FailureKind::Cancelled, "Stopped.")),
    };
    // It can take a while until the user has answered twice. Only what they have seen is run.
    let (own, given) = (ctx.clone(), args.clone());
    let (ready, now) = crate::blocking(move || {
        let ready = prepare(admin::NAME, &given, &own)?;
        let now = stamp(&ready, own.workspace()?)?;
        Ok((ready, now))
    })
    .await?;
    if plan.stamp.as_ref() != Some(&now) {
        return Err(Failure::failed(
            "What it would run has changed since the user looked at it. Nothing was run. Call it again, so that they can look once more.",
        ));
    }
    let done = helper.run(&launch_of(&ready, admin::NAME, args, ctx), &ctx.cancel).await?;
    Ok(report(&shown(&ready.name, &ready.args), &done))
}

/// Programs like to print where their files lie. The names of folders on this computer are no business of a provider when
/// they have nothing to do with the project.
pub async fn tool(name: &str, args: &Value, ctx: &Ctx) -> Result<Output> {
    let done = work(name, args, ctx).await;
    let Some(skills) = &ctx.skills else { return done };
    match done {
        Ok(out) => Ok(Output { text: skills.hide(out.text), ..out }),
        Err(e) => Err(Failure { message: skills.hide(e.message), ..e }),
    }
}

async fn work(name: &str, args: &Value, ctx: &Ctx) -> Result<Output> {
    let describe = |b: &Background| {
        let state = if b.running {
            format!("running for {} s", b.seconds)
        } else {
            b.exit_code.map_or("stopped".to_string(), |c| format!("ended with exit code {c}"))
        };
        format!("{} {}: {state}\n{}", b.id, b.title, b.output)
    };
    match name {
        "inspect_process" => {
            let id = text_of(args, "id");
            let list = if id.is_empty() {
                ctx.processes.list().into_iter().filter(|b| b.owner == ctx.owner).collect()
            } else {
                vec![ctx.processes.look(id, 16_000).ok_or_else(|| {
                    Failure::new(FailureKind::NotFound, format!("There is no program with the id \"{id}\"."))
                })?]
            };
            let text = if list.is_empty() {
                "No program is running in the background.".into()
            } else {
                list.iter().map(describe).collect::<Vec<_>>().join("\n")
            };
            return Ok(Output { untrusted: true, ..Output::new(format!("{} programs", list.len()), text) });
        }
        "cancel_process" => {
            let id = text_of(args, "id");
            let ended = ctx.processes.stop(id).await.ok_or_else(|| {
                Failure::new(FailureKind::NotFound, format!("There is no program with the id \"{id}\"."))
            })?;
            return Ok(Output { untrusted: true, ..Output::new(format!("Stopped {}", ended.title), describe(&ended)) });
        }
        _ => {}
    }
    let ready = prepare(name, args, ctx)?;
    let line = shown(&ready.name, &ready.args);
    let launch = launch_of(&ready, name, args, ctx);
    if args["background"] == true {
        let running = ctx.processes.begin(&launch, line.clone(), &ctx.owner)?;
        // Long enough to see a wrong option or a port that is taken.
        for _ in 0..15 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if lock(&running.end).is_some() {
                break;
            }
        }
        let now = Processes::view(&running, 4_000);
        return Ok(Output {
            untrusted: true,
            data: json!({ "process": now.id }),
            exit_code: now.exit_code,
            ..Output::new(format!("Started {line}"), describe(&now))
        });
    }
    Ok(report(&line, &execute(&launch, &ctx.cancel).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;

    /// The browser gets two pipes that can be passed on. Whatever else starts at that moment must not get them too.
    #[tokio::test(flavor = "multi_thread")]
    async fn one_program_starts_after_the_other() {
        let first = alone();
        let (done, other) = std::sync::mpsc::channel();
        tokio::spawn(async move {
            let itself = Launch::new(std::env::current_exe().unwrap(), &["--list"], &std::env::temp_dir());
            done.send(start(&itself).is_ok())
        });
        assert!(other.recv_timeout(Duration::from_millis(400)).is_err(), "it did not wait");
        drop(first);
        assert!(other.recv().unwrap());
    }

    fn list(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn dangerous_commands_are_recognised() {
        for line in [
            "git push origin main",
            "git reset --hard",
            "git clean -fdx",
            "npm publish",
            "npm i -g x",
            "npx cowsay",
            "rm -rf x",
            "powershell -c x",
            "C:\\Windows\\System32\\cmd.exe /c del x",
            "BASH -c x",
            "curl http://x",
            "sudo ls",
            "reg add x",
            "python -c x",
            "node -e x",
            "cargo publish",
            "cargo install x",
            "docker run x",
            "gh pr create",
            "winget install x",
            "taskkill /im x",
            "git -c core.pager=x log",
            "pip install x",
            "yarn global add x",
            // Written together, or behind other options.
            "python -Ic x",
            "python -cprint(1)",
            "python -X dev -c x",
            "py -3.12 -c x",
            "python -m pip install x",
            "uv pip install x",
            "uvx cowsay",
            "node -pe 1",
            "node --eval=x",
            "node --import data:text/javascript,x a.js",
            "node --conditions dev -e x",
            "node -",
            "deno eval x",
            "deno run https://x.test/a.ts",
            "bun -e x",
            "php -recho(1);",
            "php -d a=b -r x",
            "ruby -rjson -e x",
            "ruby -ne x",
            "perl -lane x",
            "awk BEGIN{system(1)}",
            "git --git-dir .git push",
            "git -C sub push",
            "git --no-pager push",
            "git branch -D x",
            "git bisect run x",
            "git grep -Oless x",
            "git rebase --exec x",
            "npm --prefix web publish",
            "pnpm --filter web publish",
            "npm exec x",
            "cargo +nightly publish",
            "cargo --config a=b publish",
            "mvn -q deploy",
            "gradle :lib:publish",
            "go run x.test/y@latest",
            "find . -name x -delete",
            "mysql -u root",
        ] {
            let words = list(line);
            assert!(risk(&words[0], &words[1..]).is_some(), "{line}");
        }
        for line in [
            "git status",
            "git add .",
            "npm run build",
            "npm install",
            "cargo test",
            "php artisan test",
            "python -m pytest",
            "node server.js",
            "composer install",
            "go test ./...",
            "make",
            "python -m pytest -c pytest.ini",
            "python -W ignore app.py -c x",
            "node --test-reporter=dot server.js -e x",
            "node --require=./a.js server.js",
            "php -d memory_limit=1G artisan test",
            "php artisan tinker -e x",
            "ruby -Ilib test.rb",
            "deno run main.ts",
            "awk -f sum.awk data.txt",
            "git --no-pager log -1",
            "git branch --list",
            "git reset HEAD a.txt",
            "npm run publish-docs",
            "npm test -- access",
            "cargo test publish",
        ] {
            let words = list(line);
            assert_eq!(risk(&words[0], &words[1..]), None, "{line}");
        }
    }

    #[test]
    fn a_yes_covers_one_command_in_one_folder() {
        let runs = if cfg!(windows) { "x/cargo.cmd" } else { "x/cargo" };
        let f =
            Folder::new(&[("a.js", ""), ("web/a.js", ""), (runs, ""), ("package.json", r#"{"scripts":{"test":"x"}}"#)]);
        let ctx = f.ctx();
        let of = |args: Value| plan("run_command", &args, &ctx).unwrap();
        let node = |args: &[&str]| of(json!({ "program": "node", "args": args })).subject.unwrap();
        assert_eq!(node(&["--check", "a.js"]), "node --check a.js");
        assert_eq!(node(&["a b", "", "say \"x\"", "c:\\d \\"]), r#"node "a b" "" "say \"x\"" "c:\d \\""#);
        // However the words are cut, two different commands never look the same.
        let cuts: [&[&str]; 7] =
            [&["a", "b"], &["a b"], &["a\" \"b"], &["\"a\"", "\"b\""], &["a\\\" b"], &["a\\", "\" b"], &["a b\\"]];
        let all: std::collections::HashSet<String> = cuts.iter().map(|c| node(c)).collect();
        assert_eq!(all.len(), cuts.len(), "{all:?}");

        let there = of(json!({ "program": "node", "args": ["a.js"], "folder": "web", "background": true }));
        assert_eq!(there.subject.as_deref(), Some("web> node a.js"));
        assert_eq!(there.summary, "Run node a.js in the folder web and leave it running");
        assert_eq!(there.about, ["node a.js"]);
        // A program of the project is not the one of the same name that is installed.
        assert_eq!(of(json!({ "program": "x/cargo", "args": ["test"] })).subject.unwrap(), format!("{runs} test"));
        // Which of the tests run is no reason for another question.
        let tests = plan("run_tests", &json!({ "filter": "login" }), &ctx).unwrap();
        assert_eq!(tests.subject.as_deref(), Some("npm run test"));
        assert_eq!(tests.details["line"], "npm run test -- login");
    }

    #[test]
    fn a_filter_for_tests_is_never_an_order() {
        let f = Folder::new(&[("Makefile", "test:\n\tx\ndeploy:\n\ty\n")]);
        let mut ctx = f.ctx();
        let run = |ctx: &Ctx, filter: &str| line("run_tests", &json!({ "filter": filter }), ctx);
        assert!(run(&ctx, "").is_ok());
        assert!(run(&ctx, "deploy").unwrap_err().message.contains("only some tests"));
        let words = |own: &str, filter: &str, ctx: &mut Ctx| {
            ctx.commands.test = list(own);
            run(ctx, filter).map(|(p, a, _)| shown(&p, &a)).unwrap_or_else(|e| e.message)
        };
        for (own, expected) in [
            ("cargo test", "cargo test login"),
            ("mvn -q test", "mvn -q test -Dtest=login"),
            ("gradlew test", "gradlew test --tests login"),
            ("composer test", "composer test -- --filter login"),
            ("python -m pytest -q", "python -m pytest -q -k login"),
            ("node --test", "node --test --test-name-pattern=login"),
        ] {
            assert_eq!(words(own, "login", &mut ctx), expected);
        }
        assert!(words("tools/run.sh", "login", &mut ctx).contains("only some tests"));
        for bad in ["--config=x", "+nightly", "https://x.test/a", "/etc"] {
            assert!(words("cargo test", bad, &mut ctx).contains("part of a test's name"), "{bad}");
        }
    }

    #[test]
    fn output_is_readable() {
        assert_eq!(clean(b"\x1b[31mred\x1b[0m\r\n 10%\r 50%\r100%\ndone\x1b]0;title\x07!"), "red\n100%\ndone!");
        let mut w = Written::default();
        w.push(&vec![b'a'; HEAD + 10]);
        w.push(&vec![b'b'; TAIL + 5]);
        let text = w.text();
        assert!(text.contains("[… 15 bytes left out here …]") && text.ends_with("bbb"), "{}", w.total);
        assert_eq!(w.end(3), "bbb");
    }

    #[tokio::test]
    async fn runs_a_program_with_exact_arguments_and_a_clean_environment() {
        let f = Folder::new(&[(
            "show.js",
            "console.log(JSON.stringify(process.argv.slice(2)));console.log(Object.keys(process.env).join());console.error('err');process.exit(3)",
        )]);
        let out = f
            .call("run_command", json!({ "program": "node", "args": ["show.js", "a b", "$HOME && dir", "\"q\"", "*"] }))
            .await
            .unwrap();
        assert_eq!(out.exit_code, Some(3));
        assert!(out.text.contains(r#"["a b","$HOME && dir","\"q\"","*"]"#), "{}", out.text);
        assert!(out.text.contains("err") && out.untrusted);
        // Cargo sets dozens of variables for this test, and none of them is on the list.
        assert!(!out.text.contains("CARGO_PKG_NAME") && out.text.to_uppercase().contains("PATH"));
        let why = f.call("run_command", json!({ "program": "npm run build" })).await.unwrap_err();
        assert!(why.message.contains("args"), "{}", why.message);
        assert_eq!(
            f.call("run_command", json!({ "program": "no-such-program-x" })).await.unwrap_err().kind,
            FailureKind::NotFound
        );
    }

    /// A skill that lies beside the project.
    struct One(PathBuf);
    impl crate::SkillFiles for One {
        fn find(&self, skill: &str, file: &str) -> Result<PathBuf> {
            let path = self.0.join(file.replace('\\', "/"));
            if skill != "pdf" || !path.exists() {
                return Err(Failure::invalid(format!("The skill {skill} has no file {file}.")));
            }
            Ok(path)
        }
        fn hide(&self, text: String) -> String {
            text.replace(&*self.0.to_string_lossy(), "skill:pdf")
        }
    }

    #[tokio::test]
    async fn programs_can_use_the_files_of_a_skill_and_nobody_sees_where_they_lie() {
        let f = Folder::new(&[("a.txt", "")]);
        let place = f.beside("Somebody Private");
        std::fs::create_dir_all(place.join("scripts")).unwrap();
        let script = "console.log(process.argv.slice(1).join('\\n')); if (process.argv[3] === 'stay') setInterval(() => {}, 1000)";
        std::fs::write(place.join("scripts").join("say.js"), script).unwrap();
        let mut ctx = f.ctx();
        let args = |list: &[&str]| json!({ "program": "node", "args": list });
        let node = args(&[
            "skill:pdf/scripts/say.js",
            "--from=skill:pdf\\scripts\\say.js",
            "stay?",
            "skill:pdf/",
            "skill: pdf/x",
        ]);
        let why = plan("run_command", &node, &ctx).unwrap_err().message;
        assert_eq!(why, "There is no skill \"pdf\" here.");
        ctx.skills = Some(Arc::new(One(place.clone())));
        let asked = plan("run_command", &node, &ctx).unwrap();
        // The question, the rule and the ledger have the names, and there is nothing in them that leads out of the project.
        assert!(
            asked.subject.unwrap().starts_with("node skill:pdf/scripts/say.js --from=skill:pdf/scripts/say.js stay?")
        );
        assert_eq!(asked.risk, None);
        assert!(!asked.details["args"].to_string().contains("Private"));
        let out = tool("run_command", &node, &ctx).await.unwrap();
        let lines: Vec<String> = out.text.lines().skip(2).map(|l| l.replace('\\', "/")).collect();
        let expected =
            ["skill:pdf/scripts/say.js", "--from=skill:pdf/scripts/say.js", "stay?", "skill:pdf/", "skill: pdf/x"];
        assert_eq!(lines, expected, "{}", out.text);
        // Also of one that keeps running, whenever somebody looks.
        let mut stays = args(&["skill:pdf/scripts/say.js", "skill:pdf/scripts/say.js", "stay"]);
        stays["background"] = true.into();
        let id = tool("run_command", &stays, &ctx).await.unwrap().data["process"].clone();
        let mut said = String::new();
        for _ in 0..100 {
            said = tool("inspect_process", &json!({ "id": id }), &ctx).await.unwrap().text;
            if said.contains("stay\n") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(said.contains("stay\n") && said.contains("skill:pdf") && !said.contains("Private"), "{said}");
        let end = tool("cancel_process", &json!({ "id": id }), &ctx).await.unwrap().text;
        assert!(!end.contains("Private"), "{end}");
        // And of one that had to be stopped. A busy computer needs longer to start it.
        stays["background"] = false.into();
        for seconds in [2, 10, 40] {
            stays["timeout_seconds"] = seconds.into();
            let why = tool("run_command", &stays, &ctx).await.unwrap_err();
            assert_eq!(why.kind, FailureKind::Timeout);
            assert!(!why.message.contains("Private"), "{}", why.message);
            if why.message.replace('\\', "/").contains("skill:pdf/scripts/say.js\nstay") {
                break;
            }
            assert!(seconds < 40, "{}", why.message);
        }
        // What is no program itself, what is not there, and what leads out of it.
        let alone = |program: &str| plan("run_command", &json!({ "program": program }), &ctx);
        assert_eq!(alone("skill:pdf/scripts/say.js").is_ok(), cfg!(unix));
        assert!(alone("skill:pdf/no.js").unwrap_err().message.contains("has no file no.js"));
        assert!(alone("skill:word/x").unwrap_err().message.contains("skill word"));
        let out = plan("run_command", &args(&["skill:pdf/../../x"]), &ctx);
        assert!(out.is_err() || out.unwrap().risk.is_some());
        // With administrator rights nothing of a skill is run.
        let raised = json!({ "program": "node", "args": ["skill:pdf/scripts/say.js"] });
        assert_eq!(prepare(admin::NAME, &raised, &ctx).unwrap().given, ["skill:pdf/scripts/say.js"]);
    }

    #[tokio::test]
    async fn stop_reaches_everything_a_program_started() {
        // The parent starts a child that answers a file with a file. If only the parent dies, the answer appears.
        let f = Folder::new(&[
            (
                "child.js",
                "const fs = require('fs'); fs.writeFileSync('up.txt', ''); setInterval(() => fs.existsSync('ask.txt') && fs.writeFileSync('answer.txt', ''), 20)",
            ),
            (
                "parent.js",
                "require('child_process').spawn(process.execPath, ['child.js'], { stdio: 'ignore' }); console.log('here'); setInterval(() => {}, 1000)",
            ),
        ]);
        // On a busy computer both need longer to start, so it may take a second try.
        for seconds in [2, 10, 40] {
            let args = json!({ "program": "node", "args": ["parent.js"], "timeout_seconds": seconds });
            let why = f.call("run_command", args).await.unwrap_err();
            assert_eq!(why.kind, FailureKind::Timeout);
            if f.has("up.txt") {
                assert!(why.message.contains("here"), "{}", why.message);
                break;
            }
        }
        assert!(f.has("up.txt"), "the child never started");
        std::fs::write(f.workspace.root().join("ask.txt"), "").unwrap();
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert!(!f.has("answer.txt"), "the child survived");
    }

    #[tokio::test]
    async fn a_stopped_program_is_heard_to_its_last_word() {
        let say =
            "console.log('my last words'); require('fs').writeFileSync('said.txt', ''); setInterval(() => {}, 1000)";
        let f = Folder::new(&[("say.js", say)]);
        let ctx = f.ctx();
        let args = json!({ "program": "node", "args": ["say.js"] });
        let launch = launch_of(&prepare("run_command", &args, &ctx).unwrap(), "run_command", &args, &ctx);
        let cancel = CancellationToken::new();
        let (done, _) = tokio::join!(execute(&launch, &cancel), async {
            // A very busy computer: until the stop nobody here comes to read what it says.
            for _ in 0..2_400 {
                if f.has("said.txt") {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            cancel.cancel();
        });
        let why = done.err().unwrap();
        assert!(why.kind == FailureKind::Cancelled && why.message.contains("my last words"), "{why}");
    }

    #[tokio::test]
    async fn a_program_in_the_background_can_be_watched_and_stopped() {
        let f = Folder::new(&[("serve.js", "console.log('listening'); setInterval(() => console.log('tick'), 50)")]);
        let ctx = f.ctx();
        let args = json!({ "program": "node", "args": ["serve.js"], "background": true });
        let out = tool("run_command", &args, &ctx).await.unwrap();
        let id = out.data["process"].as_str().unwrap().to_string();
        assert!(out.text.contains("running"), "{}", out.text);
        // On a busy computer its first words take a while.
        let mut seen = String::new();
        for _ in 0..100 {
            seen = tool("inspect_process", &json!({ "id": id }), &ctx).await.unwrap().text;
            if seen.contains("listening") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(seen.contains("listening"), "{seen}");
        assert!(tool("inspect_process", &json!({}), &ctx).await.unwrap().text.contains(&id));
        let end = tool("cancel_process", &json!({ "id": id }), &ctx).await.unwrap();
        assert!(!end.text.contains("running"), "{}", end.text);
        assert!(tool("inspect_process", &json!({ "id": "nothing" }), &ctx).await.is_err());
    }

    #[test]
    fn arguments_that_leave_the_project_are_seen() {
        let f = Folder::new(&[("a.txt", "")]);
        let w = &f.workspace;
        let check = |args: &[&str]| outside(w, w.root(), &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert_eq!(check(&["a.txt", "--file=a.txt", "https://x.y/z", "/c-flag-like"]).is_some(), cfg!(unix));
        assert!(check(&["../x"]).is_some());
        assert!(check(&["--out=../../x"]).is_some());
        assert!(check(&["~/.ssh/id_rsa"]).is_some());
        assert!(check(&[&w.root().join("a.txt").to_string_lossy()]).is_none());
        for climbing in ["-o../../x", "a.txt,../../x", "@../../x", "KEY=../../x", "-Wl,-rpath,../../x"] {
            assert!(check(&[climbing]).is_some(), "{climbing}");
        }
        // Another computer is not even looked for.
        assert!(check(&["\\\\server\\share\\x"]).is_some() && check(&["--log=//server/share"]).is_some());
        // A folder whose name only begins like that of the project.
        assert!(check(&[&format!("{}-twin{}x", w.root().display(), std::path::MAIN_SEPARATOR)]).is_some());
        assert!(check(&["-x", "@scope/package", "a=b", "test:unit", "--if-present", "12:30"]).is_none());
        // An address in front does not hide what stands behind it, and a file can be written as an address too.
        assert!(check(&["https://a.example/x?to=1", "--url=https://a.example/../x"]).is_none());
        assert!(
            check(&["https://a.example,../../x"]).is_some()
                && check(&["--config=https://a.example;~/.ssh/id"]).is_some()
        );
        assert!(check(&["file:///etc/passwd"]).is_some() && check(&["--from=FILE:/C:/x"]).is_some());
        assert!(check(&["--profile:fast", "profile://x"]).is_none());
        if cfg!(windows) {
            assert!(check(&["D:x"]).is_some() && check(&["-oD:x"]).is_some() && check(&["/out:D:x"]).is_some());
            assert!(check(&["C:\\Windows\\win.ini"]).is_some());
            assert!(check(&["/out:C:\\Windows\\x.dll"]).is_some() && check(&["-IC:/Windows"]).is_some());
        }
    }

    #[test]
    fn finds_the_projects_own_commands() {
        let kind = |files: &[(&str, &str)], what: &str| {
            detect(Folder::new(files).workspace.root(), what).map(|w| w.join(" ")).unwrap_or_else(|e| e.message)
        };
        assert_eq!(kind(&[("Cargo.toml", "")], "run_tests"), "cargo test");
        assert_eq!(
            kind(
                &[
                    ("package.json", r#"{"scripts":{"test":"vitest run","build":"vite build"}}"#),
                    ("pnpm-lock.yaml", "")
                ],
                "compile_project"
            ),
            "pnpm run build"
        );
        assert_eq!(
            kind(
                &[
                    ("package.json", r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#),
                    ("tests/a.js", "")
                ],
                "run_tests"
            ),
            "node --test"
        );
        assert_eq!(kind(&[("composer.json", "{}"), ("vendor/bin/pest", "")], "run_tests"), "php vendor/bin/pest");
        assert_eq!(kind(&[("go.mod", "")], "lint_code"), "go vet ./...");
        assert!(kind(&[("readme.txt", "")], "run_tests").contains("No command"));
    }
}
