//! Programs on a Mac. An app from the desktop is told less about them than a terminal is, and some that lie there are none.

use crate::job::Job;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant};

/// Where Homebrew and most installers put programs.
const USUAL: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];
/// All that an app from the desktop is told.
const SYSTEM: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];
/// Some people's start files do a lot. Without an answer after this long the usual places have to do.
const PATIENCE: Duration = Duration::from_secs(10);
const MARKS: [&str; 2] = ["FOLDERS-BEGIN", "FOLDERS-END"];

/// The folders in which programs are looked for: the same as in the user's terminal. Node, Cargo and others often lie in
/// folders that only its start files name.
pub fn folders() -> &'static OsStr {
    static ONCE: OnceLock<OsString> = OnceLock::new();
    ONCE.get_or_init(|| {
        let own = std::env::var_os("PATH").unwrap_or_default();
        together(&own, || {
            let shell = std::env::var_os("SHELL").map_or_else(|| "/bin/zsh".into(), PathBuf::from);
            ask(&shell, &std::env::home_dir()?, PATIENCE)
        })
    })
}

/// The app's own folders with those of the terminal, which is only asked when the app was not started from one.
fn together(own: &OsStr, terminal: impl FnOnce() -> Option<OsString>) -> OsString {
    let split = |folders: &OsStr| std::env::split_paths(folders).collect::<Vec<_>>();
    let usual = USUAL.map(PathBuf::from).to_vec();
    let from_desktop = split(own).iter().all(|f| SYSTEM.iter().any(|s| f == Path::new(s)));
    let all = match from_desktop.then(terminal).flatten() {
        Some(said) => [split(&said), split(own), usual],
        None if from_desktop => [usual, split(own), vec![]],
        None => [split(own), usual, vec![]],
    };
    let mut out: Vec<PathBuf> = Vec::new();
    for folder in all.into_iter().flatten().filter(|f| f.is_absolute()) {
        if !out.contains(&folder) {
            out.push(folder);
        }
    }
    std::env::join_paths(out).unwrap_or_else(|_| own.to_os_string())
}

/// What a new window of the user's terminal has in PATH. Their start files run for it, as they do for every such window.
fn ask(shell: &Path, home: &Path, patience: Duration) -> Option<OsString> {
    // Programs, not words of the shell: these are the same in every one of them.
    let line = format!("/bin/echo {}; /usr/bin/printenv PATH; /bin/echo {}", MARKS[0], MARKS[1]);
    let mut command = Command::new(shell);
    // csh knows no such thing as a window's shell that runs one line.
    let csh = shell.file_name().is_some_and(|n| n == "csh" || n == "tcsh");
    command.args(if csh { &["-i", "-c"][..] } else { &["-i", "-l", "-c"] }).arg(line);
    let kept = ["USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE", "ZDOTDIR"];
    command
        .env_clear()
        .envs(kept.iter().filter_map(|k| Some((k, std::env::var_os(k)?))))
        .envs([("HOME", home.as_os_str()), ("PATH", &std::env::join_paths(SYSTEM).ok()?)])
        // The most used collection of start files would look for updates, or put the shell into another program.
        .envs([("TERM", "dumb"), ("DISABLE_AUTO_UPDATE", "true"), ("ZSH_TMUX_AUTOSTART", "false")])
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = command.spawn().ok()?;
    let job = Job::hold(Some(child.id())).ok()?;
    let mut out = child.stdout.take()?;
    let (tell, hear) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(n @ 1..) = out.read(&mut buffer) {
            if tell.send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let until = Instant::now() + patience;
    let mut said = Vec::new();
    // Not until it closes its output: something that a start file left running may never do that.
    while !said.windows(MARKS[1].len()).any(|w| w == MARKS[1].as_bytes()) {
        let Ok(more) = hear.recv_timeout(until.saturating_duration_since(Instant::now())) else { break };
        said.extend(more);
    }
    drop(job);
    let _ = child.wait();
    let said = String::from_utf8(said).ok()?;
    let folders = said.split_once(MARKS[0])?.1.split_once(MARKS[1])?.0.trim();
    (!folders.is_empty()).then(|| folders.into())
}

/// macOS lets a program have 256 files and connections open at once, and the programs that it starts as well, if it does not
/// ask for more. This is the most it gives to those that ask (OPEN_MAX in Apple's sys/syslimits.h).
const FILES: libc::rlim_t = 10_240;

pub fn more_files() {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: the first call fills this structure, the second one only reads it.
    #[allow(unsafe_code)]
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) == 0 && limit.rlim_cur < FILES {
            limit.rlim_cur = limit.rlim_max.min(FILES);
            libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit);
        }
    }
}

/// Without Apple's developer tools git, python3, make and many others in /usr/bin are stand-ins: all they do is to open a
/// window that offers to install those tools. Nobody asked for that window when the app only looks at a project.
pub fn stands_in(program: &Path) -> bool {
    const DOOR: &[u8] = b"/usr/lib/libxcselect.dylib";
    program.parent() == Some(Path::new("/usr/bin"))
        && std::fs::metadata(program).is_ok_and(|m| m.len() < 1 << 20)
        && std::fs::read(program).is_ok_and(|bytes| bytes.windows(DOOR.len()).any(|w| w == DOOR))
        && !has_tools()
}

/// Whether Apple's developer tools are installed. This only looks, it never offers them.
fn has_tools() -> bool {
    let mut look = Command::new("/usr/bin/xcode-select");
    look.arg("-p").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    look.status().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;
    use std::os::unix::fs::PermissionsExt;

    const DESKTOP: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

    #[test]
    fn an_app_from_the_desktop_finds_what_the_terminal_finds() {
        let all =
            |own: &str, said: Option<&str>| together(own.as_ref(), || said.map(OsString::from)).into_string().unwrap();
        assert_eq!(
            all(DESKTOP, Some("/Users/a/.nvm/bin:/opt/homebrew/bin:.:/usr/bin:/bin")),
            "/Users/a/.nvm/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin"
        );
        assert_eq!(all(DESKTOP, None), format!("/opt/homebrew/bin:/usr/local/bin:{DESKTOP}"));
        assert_eq!(all("", None), "/opt/homebrew/bin:/usr/local/bin");
        // Started from a terminal it has everything already, and nobody is asked.
        let own = together("/x/bin:/usr/bin".as_ref(), || panic!("the terminal was asked"));
        assert_eq!(own, "/x/bin:/usr/bin:/opt/homebrew/bin:/usr/local/bin");
    }

    #[test]
    fn the_app_and_its_programs_may_have_many_files_open() {
        more_files();
        let ask = |what: &str| {
            let said = Command::new("/bin/sh").args(["-c", what]).output().unwrap();
            String::from_utf8(said.stdout).unwrap().trim().to_string()
        };
        let most = ask("ulimit -H -n").parse().unwrap_or(FILES).min(FILES);
        assert_eq!(ask("ulimit -S -n"), most.to_string());
    }

    #[tokio::test]
    async fn a_program_finds_the_others_as_well() {
        let look = super::super::Launch::new("/usr/bin/printenv".into(), &["PATH"], Path::new("/usr"));
        let said = super::super::execute(&look, &Default::default()).await.unwrap().output;
        assert_eq!(said.trim(), folders().to_str().unwrap());
        assert!(USUAL.iter().all(|f| said.contains(f)), "{said}");
    }

    #[test]
    fn a_shell_tells_what_its_start_files_add() {
        let add = |folder: &str| format!("echo Welcome; export PATH=\"/{folder}/bin:$PATH\"\n");
        let home = Folder::new(&[
            (".zprofile", &add("profile")),
            // One that never ends and keeps the output open.
            (".zshrc", &(add("rc") + "sleep 30 &\n")),
            (".bash_profile", &add("bash")),
            (".cshrc", "echo Welcome; setenv PATH /csh/bin:$PATH\n"),
        ]);
        let begun = Instant::now();
        let said = |shell: &str| {
            let said = ask(Path::new(shell), home.workspace.root(), Duration::from_secs(20));
            said.unwrap_or_else(|| panic!("{shell} said nothing")).into_string().unwrap()
        };
        let zsh = said("/bin/zsh");
        assert!(zsh.starts_with("/rc/bin:/profile/bin:") && zsh.contains("/usr/bin"), "{zsh}");
        assert!(said("/bin/bash").starts_with("/bash/bin:"));
        assert!(said("/bin/csh").starts_with("/csh/bin:"));
        assert!(begun.elapsed() < Duration::from_secs(20), "it waited for what a start file left running");
    }

    #[test]
    fn a_shell_that_says_nothing_is_not_waited_for() {
        let home = Folder::new(&[("slow", "#!/bin/sh\nsleep 60\n"), ("mute", "#!/bin/sh\nexit 3\n")]);
        let root = home.workspace.root();
        for (name, longest) in [("slow", 10), ("mute", 10)] {
            let shell = root.join(name);
            std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
            let begun = Instant::now();
            assert_eq!(ask(&shell, root, Duration::from_millis(400)), None, "{name}");
            assert!(begun.elapsed() < Duration::from_secs(longest), "{name}");
        }
        assert_eq!(ask(&root.join("no-shell"), root, PATIENCE), None);
    }

    #[test]
    fn stand_ins_of_apple_are_no_programs() {
        let tools = has_tools();
        for name in ["git", "make", "clang"] {
            assert_eq!(stands_in(&Path::new("/usr/bin").join(name)), !tools, "{name}");
            assert_eq!(super::super::runnable(&Path::new("/usr/bin").join(name)).is_some(), tools, "{name}");
        }
        assert!(!stands_in(Path::new("/usr/bin/perl")) && !stands_in(Path::new("/bin/ls")));
        // The same letters in a program of the user's own mean nothing.
        let own = Folder::new(&[("git", "/usr/lib/libxcselect.dylib")]);
        assert!(!stands_in(&own.workspace.root().join("git")));
    }
}
