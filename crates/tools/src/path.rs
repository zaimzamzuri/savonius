//! Keeps every file operation inside the folder the user chose. The check runs on the real place a path leads to,
//! after links have been followed, never on the text of the path alone.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("\"{0}\" is outside the project folder.")]
    Outside(String),
    #[error("\"{0}\" does not exist.")]
    Missing(String),
    #[error("\"{0}\" is not a name a file can have.")]
    BadName(String),
    #[error("\"{0}\" belongs to git itself and is not changed by tools.")]
    GitOwned(String),
    #[error("{0}")]
    Io(String),
}

type Result<T> = std::result::Result<T, PathError>;

/// Windows hands out paths like "\\?\C:\x", which other programs do not understand.
pub fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        Some(rest) if rest.starts_with("UNC\\") => PathBuf::from(format!("\\{}", &rest[3..])),
        _ => path,
    }
}

/// How long to wait for a virus scanner, as Go does it with single files and npm with the many of a download.
pub const A_MOMENT: Duration = Duration::from_secs(2);
pub const A_MINUTE: Duration = Duration::from_secs(60);

/// Moves a file or a folder that was written just now. On Windows a virus scanner may still be reading it, and as long as it
/// does, neither the file nor the folder around it can be moved. So there it is tried again, for up to this long.
pub fn move_to(from: &Path, to: &Path, patience: Duration) -> io::Result<()> {
    let begun = Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Err(e) if is_held(&e) && begun.elapsed() < patience => std::thread::sleep(Duration::from_millis(40)),
            done => return done,
        }
    }
}

/// "Access is denied" or "used by another process", which Windows both says while somebody reads it.
fn is_held(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32))
}

const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];

/// Names that Windows would read as something other than a plain file, on every system: a project is often shared.
pub fn good_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    let port = (stem.starts_with("com") || stem.starts_with("lpt"))
        && stem.chars().count() == 4
        && stem.chars().last().is_some_and(|c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'));
    !(name.is_empty()
        || name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        || name.chars().any(char::is_control)
        || (name.ends_with([' ', '.']) && !matches!(name, "." | ".."))
        || DEVICES.contains(&stem.as_str())
        || port)
}

impl Workspace {
    /// Refuses folders that hold more than one project: a whole drive, the home folder, the system.
    pub fn open(root: &Path) -> Result<Self> {
        let shown = root.display().to_string();
        let real = root.canonicalize().map_err(|_| PathError::Missing(shown.clone()))?;
        if !real.is_dir() {
            return Err(PathError::Io(format!("\"{shown}\" is not a folder.")));
        }
        let root = plain(real);
        let too_wide = |why: &str| Err(PathError::Io(format!("\"{shown}\" {why}. Choose the folder of one project.")));
        if root.parent().is_none() {
            return too_wide("is a whole drive");
        }
        let same = |var: &str| std::env::var_os(var).and_then(|v| Path::new(&v).canonicalize().ok()).map(plain);
        for var in ["USERPROFILE", "HOME"] {
            if let Some(home) = same(var)
                && (home == root || home.starts_with(&root))
            {
                return too_wide("holds all your files");
            }
        }
        for var in ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
            if let Some(system) = same(var)
                && (root.starts_with(&system) || system.starts_with(&root))
            {
                return too_wide("belongs to the system");
            }
        }
        const SYSTEM: [&str; 13] = [
            "/etc",
            "/usr",
            "/bin",
            "/sbin",
            "/boot",
            "/opt",
            "/var",
            // On a Mac /etc and /var are links that lead here.
            "/private",
            "/private/etc",
            "/private/var",
            "/System",
            "/Library",
            "/Applications",
        ];
        if cfg!(unix) && SYSTEM.iter().any(|p| root == Path::new(p)) {
            return too_wide("belongs to the system");
        }
        if cfg!(target_os = "macos") {
            const DRIVES: &str = "/Volumes";
            if root == Path::new(DRIVES) || root.parent() == Some(Path::new(DRIVES)) {
                return too_wide("is a whole drive");
            }
            if std::fs::read_dir(&root).is_err_and(|e| e.raw_os_error() == Some(KEPT_AWAY)) {
                return Err(PathError::Io(format!("macOS does not let the app read \"{shown}\". {ALLOW_IT}")));
            }
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path as the user knows it: relative to the project, with forward slashes.
    pub fn show(&self, path: &Path) -> String {
        let inside = path.strip_prefix(&self.root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        if inside.is_empty() { ".".into() } else { inside }
    }

    fn join(&self, text: &str) -> Result<PathBuf> {
        let text = text.trim();
        // The long form of a path has rules of its own: what is a separator everywhere else is a letter there. So it is
        // read in the usual form, or not at all.
        let given = plain(PathBuf::from(if text.is_empty() { "." } else { text }));
        // "C:\project\a.txt" is fine when it is in the project; the drive and the root are not names to check.
        let mut out = PathBuf::new();
        let mut depth = 0usize;
        if given.is_absolute() {
            out = given.to_path_buf();
        } else {
            out.push(&self.root);
        }
        for part in given.components() {
            match part {
                Component::Normal(name) => {
                    let name = name.to_string_lossy();
                    if !good_name(&name) {
                        return Err(PathError::BadName(text.into()));
                    }
                    depth += 1;
                    if !given.is_absolute() {
                        out.push(&*name);
                    }
                }
                Component::CurDir => {}
                Component::ParentDir if given.is_absolute() => return Err(PathError::Outside(text.into())),
                Component::ParentDir => {
                    // "a/../b" is harmless, "../b" is not.
                    if depth == 0 {
                        return Err(PathError::Outside(text.into()));
                    }
                    depth -= 1;
                    out.pop();
                }
                // "C:x" and "\x" depend on where the program happens to stand.
                Component::Prefix(_) | Component::RootDir if !given.is_absolute() => {
                    return Err(PathError::Outside(text.into()));
                }
                Component::Prefix(p) if !matches!(p.kind(), std::path::Prefix::Disk(_)) => {
                    return Err(PathError::Outside(text.into()));
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn inside(&self, real: PathBuf, text: &str) -> Result<PathBuf> {
        let real = plain(real);
        if real.starts_with(&self.root) { Ok(real) } else { Err(PathError::Outside(text.trim().into())) }
    }

    /// A file or folder that is there.
    pub fn existing(&self, text: &str) -> Result<PathBuf> {
        let path = self.join(text)?;
        match path.canonicalize() {
            Ok(real) => self.inside(real, text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // Say "outside" before "missing", so that nobody can find out what exists elsewhere.
                self.target(text)?;
                Err(PathError::Missing(text.trim().into()))
            }
            Err(e) => Err(PathError::Io(format!("\"{}\": {e}", text.trim()))),
        }
    }

    /// A place to write to. The nearest folder that is there decides where it really is.
    pub fn target(&self, text: &str) -> Result<PathBuf> {
        let path = self.join(text)?;
        let mut there = path.as_path();
        let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
        let real = loop {
            match there.canonicalize() {
                Ok(real) => break real,
                Err(_) => {
                    // A link that leads nowhere would be followed by the write.
                    if there.symlink_metadata().is_ok() {
                        return Err(PathError::Outside(text.trim().into()));
                    }
                    let (Some(name), Some(parent)) = (there.file_name(), there.parent()) else {
                        return Err(PathError::Outside(text.trim().into()));
                    };
                    rest.push(name);
                    there = parent;
                }
            }
        };
        let mut out = self.inside(real, text)?;
        out.extend(rest.iter().rev());
        if out == self.root {
            return Err(PathError::Io("This is the project folder itself.".into()));
        }
        // The last word is about the finished path, whatever was thought of its parts before.
        let outside = || PathError::Outside(text.trim().into());
        for part in out.strip_prefix(&self.root).map_err(|_| outside())?.components() {
            let Component::Normal(name) = part else { return Err(outside()) };
            // Hooks and settings in there are run by git, so writing them would be running a program. The folder of a
            // project inside the project is no better, and a file of this name leads git to any folder.
            if seen(&name.to_string_lossy()).eq_ignore_ascii_case(".git") {
                return Err(PathError::GitOwned(text.trim().into()));
            }
        }
        Ok(out)
    }
}

/// What macOS answers when the user has not allowed the app to reach a place, such as their documents.
const KEPT_AWAY: i32 = 1;
const ALLOW_IT: &str = "Allow the app under System Settings > Privacy & Security > Files & Folders.";

/// A name without the letters that nobody sees. Drives of older Macs leave them out when they compare names, so that
/// ".g\u{200c}it" is ".git" there. Git goes by the same list.
fn seen(name: &str) -> String {
    let unseen =
        |c: char| matches!(c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}');
    name.chars().filter(|c| !unseen(*c)).collect()
}

/// Folders in which a program keeps its keys. Every file in them counts.
pub fn is_for_secrets(folder: &Path) -> bool {
    let name = seen(&folder.file_name().unwrap_or_default().to_string_lossy()).to_ascii_lowercase();
    matches!(name.as_str(), ".ssh" | ".gnupg" | ".aws" | ".kube" | ".azure")
}

/// Files that usually hold passwords or keys. Their text would travel to the provider of the model.
pub fn may_hold_secrets(path: &Path) -> bool {
    let name = seen(&path.file_name().unwrap_or_default().to_string_lossy()).to_ascii_lowercase();
    let ext = Path::new(&name).extension().unwrap_or_default().to_string_lossy();
    let harmless = [".example", ".sample", ".template", ".dist", ".pub"].iter().any(|e| name.ends_with(e));
    if harmless {
        return false;
    }
    let folder = path.parent().unwrap_or(Path::new(""));
    let of =
        |folders: &[&str]| folders.iter().any(|f| folder.file_name().is_some_and(|name| name.eq_ignore_ascii_case(f)));
    let account = name.ends_with(".json")
        && ["service-account", "service_account", "serviceaccount", "firebase-adminsdk", "client_secret"]
            .iter()
            .any(|part| name.contains(part));
    is_for_secrets(folder)
        // The address of a server in there can have a password in it.
        || (name == "config" && of(&[".git"]))
        || (name == "config.json" && of(&[".docker"]))
        || account
        || name.contains(".tfstate")
        || name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".env")
        || matches!(
            &*ext,
            "pem" | "key" | "pfx" | "p12" | "p8" | "jks" | "keystore" | "kdbx" | "ppk" | "ovpn" | "tfvars"
        )
        || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"].iter().any(|n| name.starts_with(n))
        || matches!(
            name.as_str(),
            ".npmrc"
                | ".pypirc"
                | ".netrc"
                | "_netrc"
                | ".git-credentials"
                | ".htpasswd"
                | "auth.json"
                | "credentials"
                | "credentials.json"
                | "secrets.json"
                | "secrets.toml"
                | "secrets.yml"
                | "secrets.yaml"
                | "secrets.php"
                | "wp-config.php"
                | "local.settings.json"
                | "kubeconfig"
                | ".envrc"
                | ".dockercfg"
                | ".vault-token"
                | ".s3cfg"
                | ".boto"
                | ".pgpass"
                | ".my.cnf"
        )
}

/// An error from the system in words that help. Windows' ransomware protection answers "not found" for files that could be made.
pub fn explain(e: &io::Error, path: &Path, shown: &str) -> String {
    let folder_is_there = path.parent().is_some_and(Path::is_dir);
    if cfg!(windows) && folder_is_there && matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied)
    {
        return format!(
            "Windows did not let the app write \"{shown}\". Most often this is \"Controlled folder access\", which protects Documents, Desktop and Pictures from new programs. \
             Allow the app under Windows Security > Virus & threat protection > Ransomware protection, or keep the project in another folder."
        );
    }
    if cfg!(target_os = "macos") && e.raw_os_error() == Some(KEPT_AWAY) {
        return format!("macOS did not let the app write \"{shown}\". {ALLOW_IT} Or use another folder.");
    }
    format!("\"{shown}\" could not be written: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;

    #[test]
    fn stays_inside_the_project() {
        let f = Folder::new(&[("src/a.txt", "a")]);
        let w = &f.workspace;
        assert_eq!(w.show(&w.existing("src/a.txt").unwrap()), "src/a.txt");
        assert_eq!(w.show(&w.existing("src/../src/./a.txt").unwrap()), "src/a.txt");
        assert_eq!(w.show(&w.existing("").unwrap()), ".");
        let whole = w.root().join("src").join("a.txt");
        assert!(w.existing(&whole.to_string_lossy()).is_ok());
        assert_eq!(w.show(&w.target("new/deep/b.txt").unwrap()), "new/deep/b.txt");
        for bad in [
            "../x",
            "src/../../x",
            "a/../../x",
            "/etc/passwd",
            "\\Windows\\win.ini",
            "C:x",
            "C:\\Windows\\win.ini",
            "\\\\server\\share\\x",
            "\\\\?\\C:\\Windows\\win.ini",
            "//server/share",
        ] {
            assert!(w.existing(bad).is_err(), "{bad}");
            assert!(w.target(bad).is_err(), "{bad}");
        }
        assert!(matches!(w.existing("nothing.txt"), Err(PathError::Missing(_))));
        assert!(matches!(w.existing("../nothing.txt"), Err(PathError::Outside(_))));
    }

    /// This is what a virus scanner does to files that were written just now.
    #[cfg(windows)]
    #[test]
    fn what_somebody_still_reads_is_moved_a_moment_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Folder::new(&[("new/a.txt", "a"), ("b.txt", "b")]);
        let at = |name: &str| f.workspace.root().join(name);
        let nobody_waits = Duration::ZERO;
        for (from, read, to) in [("new", "new/a.txt", "there"), ("b.txt", "b.txt", "c.txt")] {
            // Others may read it too, but nobody may move it or throw it away.
            let reader = std::fs::OpenOptions::new().read(true).share_mode(1).open(at(read)).unwrap();
            assert!(move_to(&at(from), &at(to), nobody_waits).is_err() && at(from).exists(), "{from}");
            let reads = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                drop(reader);
            });
            move_to(&at(from), &at(to), A_MINUTE).unwrap();
            assert!(at(to).exists() && !at(from).exists(), "{from}");
            reads.join().unwrap();
        }
        let begun = Instant::now();
        assert!(move_to(&at("nothing"), &at("x"), A_MINUTE).is_err());
        assert!(begun.elapsed() < Duration::from_secs(5), "waiting does not help against that");
    }

    /// After "\\\\?\\" Windows knows only one separator, so a "/" there is a letter of a name. Joined to another path it
    /// becomes a separator again, and a name that starts with one replaces everything before it.
    #[cfg(windows)]
    #[test]
    fn a_name_with_a_separator_in_it_leads_nowhere() {
        let f = Folder::new(&[("src/a.txt", "a")]);
        let w = &f.workspace;
        let root = w.root().display();
        for bad in [
            format!(r"\\?\{root}\/Users/Public/x.cmd"),
            format!(r"\\?\{root}\x/../../../y.cmd"),
            format!(r"\\?\{root}\x/../.git/hooks/pre-commit"),
            format!(r"\\?\{root}\src/../../out.txt"),
            format!(r"\\.\{root}\x.txt"),
            r"\\?\GLOBALROOT\Device\x".to_string(),
            r"\\?\UNC\server\share\x".to_string(),
            format!("//?/{root}/x.txt"),
        ] {
            if let Ok(path) = w.target(&bad) {
                assert!(path.starts_with(w.root()) && !w.show(&path).contains(".git"), "{bad} leads to {path:?}");
                assert!(path.components().all(|c| c != Component::ParentDir), "{bad} leads to {path:?}");
            }
            if let Ok(path) = w.existing(&bad) {
                assert!(path.starts_with(w.root()), "{bad} leads to {path:?}");
            }
        }
        // The same place written in the long way is still the same place.
        assert_eq!(w.show(&w.existing(&format!(r"\\?\{root}\src\a.txt")).unwrap()), "src/a.txt");
        assert_eq!(w.show(&w.target(&format!(r"\\?\{root}\new\b.txt")).unwrap()), "new/b.txt");
    }

    #[test]
    fn no_folder_of_git_is_changed_at_any_depth() {
        let f = Folder::new(&[("sub/.git/config", "[core]"), ("a.txt", "a")]);
        for bad in
            [".git", "sub/.git", "sub/.git/config", "sub/.GIT/hooks/post-checkout", "new/deep/.git", "sub/.git/x/y"]
        {
            assert!(matches!(f.workspace.target(bad), Err(PathError::GitOwned(_))), "{bad}");
        }
        assert!(f.workspace.existing("sub/.git/config").is_ok(), "reading it is no problem");
        assert!(f.workspace.target("sub/.gitignore").is_ok() && f.workspace.target("git/config").is_ok());
    }

    #[test]
    fn a_folder_with_a_similar_name_is_not_inside() {
        let f = Folder::new(&[("a.txt", "a")]);
        let twin = PathBuf::from(format!("{}-twin", f.workspace.root().display()));
        std::fs::create_dir_all(&twin).unwrap();
        std::fs::write(twin.join("b.txt"), "b").unwrap();
        assert!(f.workspace.existing(&twin.join("b.txt").to_string_lossy()).is_err());
        std::fs::remove_dir_all(&twin).unwrap();
    }

    #[test]
    fn odd_names_are_refused() {
        let f = Folder::new(&[]);
        for bad in [
            "a.txt:hidden",
            "NUL",
            "nul.txt",
            "com1",
            "COM1.log",
            "a|b",
            "a?",
            "trailing.",
            "trailing ",
            "x/con/y",
            "a\nb",
            ".git/hooks/pre-commit",
            ".GIT/config",
        ] {
            let bad = if bad.ends_with(' ') { format!("{bad}/x") } else { bad.to_string() };
            assert!(f.workspace.target(&bad).is_err(), "{bad:?}");
        }
        for good in
            ["console.log", "common.rs", ".gitignore", ".github/x.yml", "日本語.txt", "with space.txt", "com10.txt"]
        {
            assert!(f.workspace.target(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn links_out_of_the_project_are_refused() {
        let f = Folder::new(&[("a.txt", "a")]);
        let outside = Folder::new(&[("secret.txt", "s")]);
        let link = f.workspace.root().join("door");
        // Windows makes junctions without special rights; symbolic links need them.
        let made = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(outside.workspace.root())
                .output()
                .is_ok_and(|o| o.status.success())
        } else {
            std::process::Command::new("ln")
                .arg("-s")
                .arg(outside.workspace.root())
                .arg(&link)
                .status()
                .is_ok_and(|s| s.success())
        };
        assert!(made, "the test could not make a link");
        assert!(matches!(f.workspace.existing("door/secret.txt"), Err(PathError::Outside(_))));
        assert!(matches!(f.workspace.target("door/new.txt"), Err(PathError::Outside(_))));
        assert!(matches!(f.workspace.target("door"), Err(PathError::Outside(_))));
    }

    #[test]
    fn wide_folders_are_no_project() {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap();
        assert!(Workspace::open(Path::new(&home)).is_err());
        assert!(Workspace::open(Path::new(&home).parent().unwrap()).is_err());
        assert!(Workspace::open(Path::new(if cfg!(windows) { "C:\\" } else { "/" })).is_err());
        assert!(Workspace::open(Path::new("nowhere-at-all")).is_err());
        #[cfg(target_os = "macos")]
        for wide in ["/etc", "/var", "/private", "/Applications", "/Library", "/Volumes", "/opt"] {
            let said = Workspace::open(Path::new(wide)).err().map(|e| e.to_string()).unwrap_or_default();
            assert!(wide == "/opt" || said.contains("Choose the folder of one project"), "{wide}: {said}");
        }
    }

    /// What the system says about a file decides, not how somebody writes its name.
    #[test]
    fn another_spelling_of_a_name_opens_nothing_more() {
        let f = Folder::new(&[(".env", "KEY=1"), (".git/config", "x"), ("Notes.txt", "n")]);
        let w = &f.workspace;
        for hidden in [".e\u{200d}nv", "\u{feff}.env", ".s\u{200b}sh"] {
            assert_eq!(may_hold_secrets(Path::new(hidden)), !hidden.contains('\u{200b}'), "{hidden:?}");
        }
        assert!(may_hold_secrets(Path::new(".ss\u{200c}h/known_hosts")));
        for git in [".git/hooks/x", ".GIT/hooks/x", ".g\u{200c}it/hooks/x", "sub/.gi\u{202e}t/config"] {
            assert!(matches!(w.target(git), Err(PathError::GitOwned(_))), "{git:?}");
        }
        // Windows and the Mac find the same file under both names, and then its own name is what counts.
        let real = w.existing(".ENV").ok();
        assert!(real.is_some() || !cfg!(any(windows, target_os = "macos")));
        if let Some(real) = real {
            assert_eq!(w.show(&real), ".env");
            assert_eq!(w.show(&w.existing("NOTES.TXT").unwrap()), "Notes.txt");
            assert_eq!(w.show(&w.target("NOTES.TXT").unwrap()), "Notes.txt");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keeping_the_app_away_is_explained() {
        let said = |code: i32| explain(&io::Error::from_raw_os_error(code), Path::new("/x/a.txt"), "a.txt");
        assert!(said(1).contains("Files & Folders") && !said(13).contains("Files & Folders"));
    }

    #[test]
    fn files_with_secrets_are_known() {
        for yes in [
            ".env",
            ".env.production",
            "server.key",
            "id_rsa",
            "x/.npmrc",
            "wp-config.php",
            "prod.env",
            "a.PEM",
            ".git/config",
            "deploy/.kube/config",
            ".ssh/known_hosts",
            ".docker/config.json",
            "acme-firebase-adminsdk-x1.json",
            "terraform.tfstate.backup",
        ] {
            assert!(may_hold_secrets(Path::new(yes)), "{yes}");
        }
        for no in [
            ".env.example",
            "id_rsa.pub",
            "environment.ts",
            "keyboard.js",
            "README.md",
            "config",
            "src/config.json",
            ".docker/nginx.conf",
            "accounts.json",
        ] {
            assert!(!may_hold_secrets(Path::new(no)), "{no}");
        }
    }
}
