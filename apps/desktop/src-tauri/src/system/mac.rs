//! What the app leaves in the user's own part of a Mac: the start at sign-in, and the command line in every terminal. And how
//! a new version takes the place of this one.

use domain::brand::brand;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Error, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The new version, started by the old one before anything else, writes the keys that come through its input into the
/// keychain. Then macOS lets it read them without asking the user.
const TAKE_KEYS: &str = "--take-keys";

/// Work of this program that needs no window. None: it is the app.
pub fn other_work() -> Option<ExitCode> {
    let mut args = std::env::args_os();
    let name = args.next()?;
    let name = Path::new(&name).file_name();
    // The command line is this program under another name, see `terminal`.
    if name == Some(OsStr::new(&brand().slug)) && name != Some(OsStr::new(&brand().name)) {
        return Some(cli::run());
    }
    if args.next()? != TAKE_KEYS {
        return None;
    }
    let mut keys = String::new();
    let read = std::io::stdin().read_to_string(&mut keys).map_err(|e| e.to_string());
    let done = read.and_then(|_| api::take_over_keys(&brand().identifier, &keys).map_err(|e| e.to_string()));
    Some(if done.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// The app that this program lies in, such as /Applications/Name.app. A developer's build lies in none.
fn bundle() -> Option<PathBuf> {
    around(&std::env::current_exe().ok()?.canonicalize().ok()?)
}

fn around(program: &Path) -> Option<PathBuf> {
    let app = program.ancestors().nth(3)?;
    let inside = program.parent() == Some(&app.join("Contents").join("MacOS"));
    (inside && app.extension() == Some(OsStr::new("app"))).then(|| app.to_path_buf())
}

fn run(program: &str, args: &[&OsStr]) -> Result<()> {
    let done = Command::new(program).args(args).stdin(Stdio::null()).output()?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    Err(Error::other(format!("{program}: {}", said.trim().lines().next_back().unwrap_or("it did not work"))))
}

// A new version ------------------------------------------------------------------------------------

/// Why a new version cannot take the place of this one. None: it can.
pub fn cannot_update() -> Option<&'static str> {
    static WHY: OnceLock<Option<&str>> = OnceLock::new();
    *WHY.get_or_init(|| {
        let Some(app) = bundle() else {
            return Some("This is a developer's build and not the app. Get the new version from the website.");
        };
        why_not(&app)
    })
}

fn why_not(app: &Path) -> Option<&'static str> {
    // An app that came through a browser and was never moved is started by macOS from a place where nothing can be changed.
    if app.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return Some(
            "macOS runs this copy from a locked place, because the app was never moved. End it, move it to Applications, open it there and try again.",
        );
    }
    let folder = app.parent()?;
    run("/bin/test", &["-w".as_ref(), folder.as_ref()]).err().map(|_| {
        "This account may not change the folder that the app lies in. Run the line from the website to get the new version."
    })
}

/// A new version takes the place of the files, and whoever is still at work goes on with the old ones.
pub fn line_is_busy() -> bool {
    false
}

/// Puts the new version in the place of this one and opens it. The engine is closed by now, and this program ends after that.
pub fn install(setup: &Path, data: &Path) -> Result<()> {
    let app = bundle().ok_or_else(|| Error::other("this program lies in no app"))?;
    let room = setup.with_file_name("unpacked");
    empty(&room)?;
    fs::create_dir_all(&room)?;
    let new = unpack(setup, &room)?;
    // Before anything changes: only this version may read them without a question.
    let keys = api::keys_to_hand_over(&brand().identifier);
    swap(&new, &app)?;
    let _ = empty(&room);
    let handed = match keys {
        Ok(Some(keys)) => hand_over(&app.join("Contents").join("MacOS").join(&brand().name), &keys),
        Ok(None) => Ok(()),
        Err(e) => Err(Error::other(e.to_string())),
    };
    if let Err(e) = handed {
        tracing::warn!("the new version did not get the keys, so macOS will ask once whether it may read them: {e}");
    }
    let own = data != api::app::usual_folder();
    open(&app, if own { vec!["--data".into(), data.into()] } else { Vec::new() })
}

/// Has macOS open an app, also if one of it is still there.
fn open(app: &Path, args: Vec<OsString>) -> Result<()> {
    let mut all = vec!["-n".into(), app.into()];
    if !args.is_empty() {
        all.push("--args".into());
        all.extend(args);
    }
    run("/usr/bin/open", &all.iter().map(OsString::as_os_str).collect::<Vec<_>>())
}

/// Starts this program once more. The new one waits until this one has given back its data.
pub fn start_again(args: Vec<OsString>) -> Result<()> {
    match bundle() {
        Some(app) => open(&app, args),
        None => Command::new(std::env::current_exe()?).args(args).spawn().map(drop),
    }
}

/// The app out of the file that was downloaded, if nothing in it has changed since it was packed.
fn unpack(archive: &Path, to: &Path) -> Result<PathBuf> {
    run("/usr/bin/ditto", &["-x".as_ref(), "-k".as_ref(), archive.as_ref(), to.as_ref()])?;
    let app = to.join(format!("{}.app", brand().name));
    whole(&app)?;
    Ok(app)
}

/// Whether everything of an app is there, as it was when it was signed.
fn whole(app: &Path) -> Result<()> {
    run("/usr/bin/codesign", &["--verify".as_ref(), app.as_ref()])
}

/// The names that the new and the old app have for a moment, beside the app. The Finder does not show them.
fn beside(app: &Path) -> [PathBuf; 2] {
    let name = app.file_name().unwrap_or_default().to_string_lossy();
    ["new", "old"].map(|what| app.with_file_name(format!(".{name}.{what}")))
}

fn empty(folder: &Path) -> Result<()> {
    if folder.exists() { fs::remove_dir_all(folder) } else { Ok(()) }
}

/// Puts the app `new` where `app` is. If that does not work, the old one is where it was.
fn swap(new: &Path, app: &Path) -> Result<()> {
    let [next, old] = beside(app);
    empty(&next)?;
    empty(&old)?;
    run("/usr/bin/ditto", &[new.as_ref(), next.as_ref()])?;
    // On a full disk ditto leaves out what does not fit, and says that all is well.
    if whole(&next).is_err() {
        let _ = empty(&next);
        return Err(Error::other("the new version does not fit beside the old one. Make some room on that disk"));
    }
    let done = exchange(&next, app, &old);
    if done.is_err() {
        let _ = empty(&next);
    }
    done
}

fn exchange(next: &Path, app: &Path, old: &Path) -> Result<()> {
    fs::rename(app, old)?;
    fs::rename(next, app).inspect_err(|_| {
        let _ = fs::rename(old, app);
    })
}

/// Takes away what an update has left beside the app: the version before this one, which may just be ending.
pub fn tidy() {
    let Some(app) = bundle() else { return };
    std::thread::spawn(move || {
        for left in beside(&app) {
            for _ in 0..20 {
                if empty(&left).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
}

fn hand_over(program: &Path, keys: &str) -> Result<()> {
    let mut new = Command::new(program)
        .arg(TAKE_KEYS)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Its input ends right after that.
    let written = new.stdin.take().map_or(Ok(()), |mut input| input.write_all(keys.as_bytes()));
    let begun = Instant::now();
    loop {
        if let Some(status) = new.try_wait()? {
            written?;
            return if status.success() { Ok(()) } else { Err(Error::other("it could not write them down")) };
        }
        if begun.elapsed() > Duration::from_secs(20) {
            let _ = new.kill();
            let _ = new.wait();
            return Err(Error::other("it took too long"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

// The start at sign-in -----------------------------------------------------------------------------

/// Starts when the user signs in, or no longer. An entry that belongs to another copy of the app is left alone.
pub fn autostart(on: bool, data: &Path) -> Result<()> {
    let Some(home) = std::env::home_dir() else { return Ok(()) };
    let file = home.join("Library").join("LaunchAgents").join(format!("{}.plist", brand().identifier));
    let program = std::env::current_exe()?;
    let own = (data != api::app::usual_folder()).then(|| data.to_string_lossy());
    keep(&file, &agent(&program.to_string_lossy(), own.as_deref()), on)
}

fn keep(file: &Path, text: &str, on: bool) -> Result<()> {
    let there = fs::read_to_string(file).is_ok_and(|t| t == text);
    match (on, there) {
        (true, false) => {
            fs::create_dir_all(file.parent().unwrap_or(file))?;
            fs::write(file, text)
        }
        (false, true) => fs::remove_file(file),
        _ => Ok(()),
    }
}

/// What macOS reads at sign-in. The last entry tells it which app this is about: without that it could not ask for the
/// app by its name, and in its settings the entry would stand under a name that nobody knows.
fn agent(program: &str, data: Option<&str>) -> String {
    let plain = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let words = [program, "--background"].into_iter().chain(data.into_iter().flat_map(|d| ["--data", d]));
    let words: String = words.map(|w| format!("\n\t\t<string>{}</string>", plain(w))).collect();
    let id = plain(&brand().identifier);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{id}</string>
	<key>ProgramArguments</key>
	<array>{words}
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>{id}</string>
</dict>
</plist>
"#
    )
}

// The command line ---------------------------------------------------------------------------------

/// Puts the command line into the PATH of new terminals, or takes it out. It is a link to this very program: to macOS both
/// are one then, and it does not ask again about the keys.
pub fn terminal(on: bool) -> Result<()> {
    let (Some(app), Some(home)) = (bundle(), std::env::home_dir()) else { return Ok(()) };
    let Some(folder) = api::app::usual_folder().parent().map(|p| p.join("bin")) else { return Ok(()) };
    in_terminal(on, &app.join("Contents").join("MacOS").join(&brand().name), &folder, &home)
}

fn in_terminal(on: bool, program: &Path, folder: &Path, home: &Path) -> Result<()> {
    let link = folder.join(&brand().slug);
    let there = fs::read_link(&link).ok();
    if !on && there.is_none() {
        return Ok(());
    }
    if there.is_some() && (!on || there.as_deref() != Some(program)) {
        fs::remove_file(&link)?;
    }
    if on && there.as_deref() != Some(program) {
        fs::create_dir_all(folder)?;
        std::os::unix::fs::symlink(program, &link)?;
    }
    if !on {
        let _ = fs::remove_dir(folder);
    }
    let place = folder.strip_prefix(home).map_or_else(|_| folder.into(), |f| Path::new("$HOME").join(f));
    let line = format!("export PATH=\"$PATH:{}\" # {}", place.display(), brand().name);
    for file in start_files(home) {
        let old = match fs::read(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        match with_line(&old, line.as_bytes(), on) {
            // There was nothing in it but this line.
            Some(new) if new.is_empty() && !file.is_symlink() => fs::remove_file(&file)?,
            Some(new) => rewrite(&file, &new)?,
            None => {}
        }
    }
    Ok(())
}

/// Gives a file of the user another content. If that does not work, on a full disk for example, it is as it was. Some people
/// only have a link in this place, and that one stays.
fn rewrite(file: &Path, text: &[u8]) -> Result<()> {
    let real = file.canonicalize().unwrap_or_else(|_| file.into());
    let next = real.with_file_name(format!("{}.new", real.file_name().unwrap_or_default().to_string_lossy()));
    fs::create_dir_all(real.parent().unwrap_or(&real))?;
    let written = fs::write(&next, text).and_then(|()| match fs::metadata(&real) {
        Ok(old) => fs::set_permissions(&next, old.permissions()),
        Err(_) => Ok(()),
    });
    let done = written.and_then(|()| fs::rename(&next, &real));
    if done.is_err() {
        let _ = fs::remove_file(&next);
    }
    done
}

/// The files that a new window of the terminal reads: the one of zsh, and those of bash and fish if they are used here. All
/// three understand the same line.
fn start_files(home: &Path) -> Vec<PathBuf> {
    // Some people keep the files of zsh in a folder of their own, and only zsh knows which one.
    let mut ask = Command::new("/bin/zsh");
    ask.args(["-c", r#"print -rn -- "$ZDOTDIR""#]).env("HOME", home).stdin(Stdio::null());
    let own = ask.output().ok().map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).into_owned()));
    let zsh = own.filter(|f| f.is_absolute() && f.is_dir()).unwrap_or_else(|| home.into());
    let bash = [".bash_profile", ".bash_login", ".profile"].map(|n| home.join(n)).into_iter().find(|f| f.is_file());
    let fish = home.join(".config").join("fish");
    let fish = fish.is_dir().then(|| fish.join("conf.d").join(format!("{}.fish", brand().slug)));
    std::iter::once(zsh.join(".zprofile")).chain(bash).chain(fish).collect()
}

/// `text` with this line at its end, or without it. None: it is so already. Everything else stays as it is, also what is no
/// readable text.
fn with_line(text: &[u8], line: &[u8], on: bool) -> Option<Vec<u8>> {
    let lines = || text.split_inclusive(|b| *b == b'\n');
    let is_it = |l: &&[u8]| l.strip_suffix(b"\n").unwrap_or(l) == line;
    match (on, lines().any(|l| is_it(&l))) {
        (true, false) => {
            let gap: &[u8] = if text.is_empty() || text.ends_with(b"\n") { b"" } else { b"\n" };
            Some([text, gap, line, b"\n"].concat())
        }
        (false, true) => Some(lines().filter(|l| !is_it(l)).collect::<Vec<_>>().concat()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own below the one for temporary files.
    struct Room(PathBuf);
    impl Room {
        fn new(name: &str) -> Self {
            let room = std::env::temp_dir().join(format!("{}-{name}", domain::ids::new_id("room")));
            fs::create_dir_all(&room).unwrap();
            Self(room.canonicalize().unwrap())
        }
        /// An app that only consists of a script, signed for this computer.
        fn app(&self, at: &str, script: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;
            let app = self.0.join(at).join(format!("{}.app", brand().name));
            let programs = app.join("Contents").join("MacOS");
            fs::create_dir_all(&programs).unwrap();
            let program = programs.join(&brand().name);
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            let about = format!(
                "<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>{}</string><key>CFBundleIdentifier</key><string>test.app</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>",
                brand().name
            );
            fs::write(app.join("Contents").join("Info.plist"), about).unwrap();
            run("/usr/bin/codesign", &["--force".as_ref(), "--sign".as_ref(), "-".as_ref(), app.as_ref()]).unwrap();
            app
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn script(app: &Path) -> String {
        fs::read_to_string(app.join("Contents").join("MacOS").join(&brand().name)).unwrap()
    }

    #[test]
    fn only_a_program_inside_an_app_can_be_replaced() {
        let app = PathBuf::from("/Applications/Name.app");
        assert_eq!(around(Path::new("/Applications/Name.app/Contents/MacOS/Name")), Some(app.clone()));
        for no in
            ["/x/target/debug/desktop", "/Name.app/Contents/Resources/Name", "/x/Name/Contents/MacOS/Name", "/Name"]
        {
            assert_eq!(around(Path::new(no)), None, "{no}");
        }
        let locked = "/private/var/folders/x/T/AppTranslocation/1-2/d/Name.app";
        assert!(why_not(Path::new(locked)).unwrap().contains("move it to Applications"));
        assert!(why_not(Path::new("/System/Applications/Name.app")).unwrap().contains("may not change the folder"));
        let room = Room::new("may");
        assert_eq!(why_not(&room.0.join("Name.app")), None);
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let room = Room::new("swap");
        let old = room.app("Applications", "#!/bin/sh\n# old\n");
        let new = room.app("new", "#!/bin/sh\n# new\n");
        // What an update before this one has left.
        let [next, before] = beside(&old);
        fs::create_dir_all(before.join("Contents")).unwrap();
        // The way a new version comes: packed, and out of a folder beside it.
        let archive = room.0.join("app.zip");
        let pack: [&OsStr; 5] = ["-c".as_ref(), "-k".as_ref(), "--keepParent".as_ref(), new.as_ref(), archive.as_ref()];
        run("/usr/bin/ditto", &pack).unwrap();
        let unpacked = unpack(&archive, &room.0.join("unpacked")).unwrap();
        swap(&unpacked, &old).unwrap();
        assert!(script(&old).contains("# new") && script(&before).contains("# old") && !next.exists());

        // One that was changed after it was signed, and one that is not there at all.
        fs::write(new.join("Contents").join("MacOS").join(&brand().name), "#!/bin/sh\n# another\n").unwrap();
        run("/usr/bin/ditto", &pack).unwrap();
        let other = room.0.join("other");
        assert!(unpack(&archive, &other).is_err() && swap(&new, &old).is_err());
        assert!(exchange(&next, &old, &before.with_extension("aside")).is_err());
        assert!(script(&old).contains("# new") && whole(&old).is_ok() && !next.exists(), "the app is as it was");
    }

    #[test]
    fn the_new_version_gets_the_keys_through_its_input() {
        let room = Room::new("keys");
        let keeps = format!("#!/bin/sh\n[ \"$1\" = {TAKE_KEYS} ] && cat > '{}/got'\n", room.0.display());
        let app = room.app("a", &keeps);
        let program = app.join("Contents").join("MacOS").join(&brand().name);
        hand_over(&program, r#"{"one":"key"}"#).unwrap();
        assert_eq!(fs::read_to_string(room.0.join("got")).unwrap(), r#"{"one":"key"}"#);
        let app = room.app("b", "#!/bin/sh\nexit 1\n");
        assert!(hand_over(&app.join("Contents").join("MacOS").join(&brand().name), "{}").is_err());
    }

    #[test]
    fn the_start_at_sign_in_is_written_as_macos_reads_it() {
        let room = Room::new("agent");
        let file = room.0.join("LaunchAgents").join("a.plist");
        let program = "/Applications/A & B <1>.app/Contents/MacOS/A";
        let text = agent(program, Some("/x/My chats"));
        keep(&file, &text, true).unwrap();
        let ask = |key: &str| {
            let out =
                Command::new("/usr/bin/plutil").args(["-extract", key, "raw", "-o", "-"]).arg(&file).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let words = ["0", "1", "2", "3"].map(|n| ask(&format!("ProgramArguments.{n}")));
        assert_eq!(words, [program, "--background", "--data", "/x/My chats"]);
        assert_eq!((ask("RunAtLoad"), ask("ProgramArguments")), ("true".into(), "4".into()));
        assert_eq!(
            (ask("Label"), ask("AssociatedBundleIdentifiers")),
            (brand().identifier.clone(), brand().identifier.clone())
        );
        // Another copy of the app does not take it away.
        keep(&file, &agent("/x/Other.app/Contents/MacOS/A", None), false).unwrap();
        assert!(file.exists());
        keep(&file, &text, false).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn every_new_terminal_knows_the_command() {
        let home = Room::new("home");
        let folder = home.0.join("Library").join("x").join("bin");
        let program = home.0.join("Name");
        fs::write(&program, "#!/bin/sh\necho it runs\n").unwrap();
        run("/bin/chmod", &["755".as_ref(), program.as_ref()]).unwrap();
        // One that only has a last line without its end and lies in another place, and one of bash. And fish is used here.
        let (zsh, bash) = (home.0.join(".zprofile"), home.0.join(".profile"));
        fs::write(home.0.join("mine"), "export A=1").unwrap();
        run("/bin/chmod", &["600".as_ref(), home.0.join("mine").as_ref()]).unwrap();
        std::os::unix::fs::symlink(home.0.join("mine"), &zsh).unwrap();
        fs::write(&bash, "export B=1\n").unwrap();
        fs::create_dir_all(home.0.join(".config").join("fish")).unwrap();
        let fish = home.0.join(".config").join("fish").join("conf.d").join(format!("{}.fish", brand().slug));
        let hears = |shell: &str| {
            let line = format!("{}; echo $A$B", brand().slug);
            let said =
                Command::new(shell).args(["-l", "-c", &line]).env("HOME", &home.0).env_remove("ZDOTDIR").output();
            String::from_utf8_lossy(&said.unwrap().stdout).into_owned()
        };
        assert_eq!((hears("/bin/zsh"), hears("/bin/bash")), ("1\n".into(), "1\n".into()));
        for _ in 0..2 {
            in_terminal(true, &program, &folder, &home.0).unwrap();
        }
        assert_eq!((hears("/bin/zsh"), hears("/bin/bash")), ("it runs\n1\n".into(), "it runs\n1\n".into()));
        for file in [&zsh, &bash, &fish] {
            assert_eq!(fs::read_to_string(file).unwrap().matches("export PATH=").count(), 1, "one line, not two");
        }
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&zsh).unwrap().permissions().mode() & 0o777, 0o600, "nobody else could read it");
        // The app was moved.
        let moved = home.0.join("Moved");
        fs::rename(&program, &moved).unwrap();
        in_terminal(true, &moved, &folder, &home.0).unwrap();
        assert!(hears("/bin/zsh").starts_with("it runs"));

        in_terminal(false, &moved, &folder, &home.0).unwrap();
        assert_eq!(fs::read_to_string(&zsh).unwrap(), "export A=1\n");
        assert_eq!(fs::read_to_string(&bash).unwrap(), "export B=1\n");
        assert!(zsh.is_symlink() && !folder.exists() && !fish.exists());
        let left = fs::read_dir(&home.0).unwrap().flatten().map(|f| f.file_name().into_string().unwrap());
        let left: Vec<_> = left.filter(|n| n.ends_with(".new")).collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_file_that_only_had_this_line_goes_away() {
        let home = Room::new("bare");
        let own = home.0.join("zsh");
        fs::create_dir_all(&own).unwrap();
        fs::write(home.0.join(".zshenv"), "ZDOTDIR=$HOME/zsh\n: > $HOME/asked\n").unwrap();
        let folder = home.0.join("bin");
        in_terminal(false, Path::new("/bin/ls"), &folder, &home.0).unwrap();
        assert!(!home.0.join("asked").exists(), "the files of the user run for nothing at every start");
        in_terminal(true, Path::new("/bin/ls"), &folder, &home.0).unwrap();
        assert!(own.join(".zprofile").exists() && !home.0.join(".zprofile").exists());
        in_terminal(false, Path::new("/bin/ls"), &folder, &home.0).unwrap();
        assert!(!own.join(".zprofile").exists());
    }

    #[test]
    fn only_the_own_line_comes_and_goes() {
        let change = |text: &[u8], on| with_line(text, b"export PATH=x # App", on);
        let is = |text: &[u8]| Some(text.to_vec());
        assert_eq!(change(b"", true), is(b"export PATH=x # App\n"));
        assert_eq!(change(b"a", true), is(b"a\nexport PATH=x # App\n"));
        // Letters of another time, which are no text today.
        let all = b"\xe4\nexport PATH=x # App\nb";
        assert_eq!((change(all, true), change(b"a\n", false)), (None, None));
        assert_eq!(change(all, false), is(b"\xe4\nb"));
        // A line that only begins like it belongs to the user.
        assert_eq!(change(b"export PATH=x # App 2\n", false), None);
    }

    #[test]
    fn a_file_that_cannot_be_written_stays_as_it_is() {
        use std::os::unix::fs::PermissionsExt;
        let room = Room::new("full");
        let file = room.0.join("mine");
        fs::write(&file, "all of it").unwrap();
        fs::set_permissions(&room.0, fs::Permissions::from_mode(0o555)).unwrap();
        let done = rewrite(&file, b"half");
        fs::set_permissions(&room.0, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(done.is_err() && fs::read_to_string(&file).unwrap() == "all of it");
        rewrite(&file, b"new").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    }
}
