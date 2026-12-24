//! A copy of a project in which agents can work without touching the user's files, and the way back.

use crate::search::walk;
use crate::{Failure, FailureKind, Result, Workspace, hash, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use tokio_util::sync::CancellationToken;

const MOST_FILES: usize = 40_000;
const MOST_BYTES: u64 = 2_000_000_000;
/// Installed packages are not copied. A link to them is enough to run the tests.
const LINKED: [&str; 4] = ["node_modules", "vendor", ".venv", "venv"];

/// The project as it was when the copy was made: every file with its hash.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    New,
    Changed,
    Gone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    pub path: String,
    pub kind: Kind,
    /// The file in the copy. None: it is gone there.
    pub after: Option<Vec<u8>>,
}

fn broken(what: &str, e: impl std::fmt::Display) -> Failure {
    Failure::failed(format!("The copy of the project could not be made ({what}): {e}"))
}

/// Copies what belongs to the project: everything that its .gitignore does not leave out, and its .env files.
pub fn make(from: &Workspace, to: &Path, cancel: &CancellationToken) -> Result<Snapshot> {
    let mut snapshot = Snapshot::default();
    let mut bytes = 0;
    fs::create_dir_all(to).map_err(|e| broken("folder", e))?;
    link_packages(from.root(), to);
    for f in walk(from.root(), None, cancel) {
        let shown = from.show(&f.path);
        let target = to.join(&shown);
        if f.is_dir {
            fs::create_dir_all(&target).map_err(|e| broken(&shown, e))?;
            link_packages(&f.path, &target);
            continue;
        }
        // It can lead out of the project, and then the copy would hold files that were never a part of it.
        if f.is_link {
            continue;
        }
        bytes += f.size;
        if snapshot.files.len() >= MOST_FILES || bytes > MOST_BYTES {
            return Err(Failure::refused(format!(
                "The project is too large to work in a copy of it (more than {MOST_FILES} files or {}).",
                size(MOST_BYTES)
            )));
        }
        // A file that another program holds is not worth giving up for.
        let Ok(content) = fs::read(&f.path) else { continue };
        fs::write(&target, &content).map_err(|e| broken(&shown, e))?;
        snapshot.files.insert(shown, hash(&content));
    }
    if cancel.is_cancelled() {
        return Err(Failure::new(FailureKind::Cancelled, "Stopped."));
    }
    for entry in fs::read_dir(from.root()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if name.starts_with(".env") && is_file && !snapshot.files.contains_key(&name) {
            let _ = fs::copy(entry.path(), to.join(&name));
        }
    }
    Ok(snapshot)
}

fn link_packages(from: &Path, to: &Path) {
    for name in LINKED {
        let (target, link) = (from.join(name), to.join(name));
        // Packages that are kept in the project itself are copied like everything else.
        let ignored = || name != "vendor" || !walk(from, Some(1), &CancellationToken::new()).any(|f| f.path == target);
        if target.is_dir() && !link.exists() && ignored() {
            // Without the link the tests may not run, which is then plain to see.
            let _ = imp::link_folder(&target, &link);
        }
    }
}

/// What is different in the copy.
pub fn differences(copy: &Workspace, snapshot: &Snapshot, cancel: &CancellationToken) -> Result<Vec<Difference>> {
    let mut left: BTreeMap<&String, &String> = snapshot.files.iter().collect();
    let mut out = Vec::new();
    for f in walk(copy.root(), None, cancel).filter(|f| !f.is_dir && !f.is_link) {
        let shown = copy.show(&f.path);
        let old = left.remove(&shown);
        if f.size > MOST_BYTES / 20 {
            continue;
        }
        let Ok(content) = fs::read(&f.path) else { continue };
        match old {
            Some(before) if *before == hash(&content) => {}
            Some(_) => out.push(Difference { path: shown, kind: Kind::Changed, after: Some(content) }),
            None => out.push(Difference { path: shown, kind: Kind::New, after: Some(content) }),
        }
    }
    if cancel.is_cancelled() {
        return Err(Failure::new(FailureKind::Cancelled, "Stopped."));
    }
    out.extend(left.into_keys().map(|path| Difference { path: path.clone(), kind: Kind::Gone, after: None }));
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Takes the copy away. Links in it are removed, never what they point to.
pub fn remove(copy: &Path) -> std::io::Result<()> {
    if copy.exists() { fs::remove_dir_all(copy) } else { Ok(()) }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;

    const MOUNT_POINT: u32 = 0xA000_0003;

    /// A junction: unlike a symbolic link it needs no special rights.
    pub fn link_folder(target: &Path, link: &Path) -> io::Result<()> {
        let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
        let real: Vec<u16> = r"\??\".encode_utf16().chain(shown.iter().copied()).collect();
        let (real_bytes, shown_bytes) = (real.len() * 2, shown.len() * 2);
        let length = 8 + real_bytes + 2 + shown_bytes + 2;
        if length > 16_000 {
            return Err(io::Error::other("the path is too long"));
        }
        let mut data: Vec<u8> = Vec::with_capacity(8 + length);
        data.extend(MOUNT_POINT.to_le_bytes());
        for n in [length, 0, 0, real_bytes, real_bytes + 2, shown_bytes] {
            data.extend((n as u16).to_le_bytes());
        }
        for unit in real.into_iter().chain([0]).chain(shown).chain([0]) {
            data.extend(unit.to_le_bytes());
        }
        std::fs::create_dir(link)?;
        let name: Vec<u16> = link.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `name` ends with a zero and lives until after the call; the other pointers are null, which is allowed.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        let mut result = Ok(());
        if handle == INVALID_HANDLE_VALUE {
            result = Err(io::Error::last_os_error());
        } else {
            let mut returned = 0u32;
            // SAFETY: the handle is open, and pointer and length describe `data`, which lives until after the call.
            let ok = unsafe {
                DeviceIoControl(
                    handle,
                    FSCTL_SET_REPARSE_POINT,
                    data.as_ptr().cast(),
                    data.len() as u32,
                    std::ptr::null_mut(),
                    0,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                result = Err(io::Error::last_os_error());
            }
            // SAFETY: the handle was opened above and is closed once.
            unsafe { CloseHandle(handle) };
        }
        if result.is_err() {
            let _ = std::fs::remove_dir(link);
        }
        result
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn link_folder(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(target, link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;

    #[test]
    fn work_in_a_copy_and_see_what_changed() {
        let f = Folder::new(&[
            (".gitignore", "node_modules\n.env\nout\n"),
            (".env", "A=1"),
            ("a.txt", "one\r\n"),
            ("b.txt", "two\n"),
            ("src/c.txt", "three\n"),
            ("out/big.bin", "x"),
            ("node_modules/p/index.js", "module.exports = 7"),
            ("web/node_modules/q/index.js", "module.exports = 8"),
        ]);
        let to = f.workspace.root().parent().unwrap().join("copy");
        let cancel = CancellationToken::new();
        let snapshot = make(&f.workspace, &to, &cancel).unwrap();
        assert_eq!(snapshot.files.keys().collect::<Vec<_>>(), [".gitignore", "a.txt", "b.txt", "src/c.txt"]);
        let copy = Workspace::open(&to).unwrap();
        assert!(differences(&copy, &snapshot, &cancel).unwrap().is_empty());
        let read = |name: &str| fs::read_to_string(to.join(name)).unwrap_or_default();
        assert_eq!(
            (read(".env").as_str(), read("a.txt").as_str(), read("out/big.bin").as_str()),
            ("A=1", "one\r\n", "")
        );
        assert!(read("node_modules/p/index.js").contains('7') && read("web/node_modules/q/index.js").contains('8'));

        fs::write(to.join("a.txt"), "ONE\r\n").unwrap();
        fs::remove_file(to.join("b.txt")).unwrap();
        fs::write(to.join("src/new.txt"), "new").unwrap();
        let seen: Vec<(String, Kind)> =
            differences(&copy, &snapshot, &cancel).unwrap().into_iter().map(|d| (d.path, d.kind)).collect();
        let expected = [("a.txt", Kind::Changed), ("b.txt", Kind::Gone), ("src/new.txt", Kind::New)];
        assert_eq!(seen, expected.map(|(p, k)| (p.to_string(), k)));
        assert_eq!(f.read("a.txt"), "one\r\n", "the user's file is as it was");

        remove(&to).unwrap();
        assert!(!to.exists() && f.has("node_modules/p/index.js"), "only the link went away");
        remove(&to).unwrap();
        cancel.cancel();
        assert_eq!(make(&f.workspace, &to, &cancel).unwrap_err().kind, FailureKind::Cancelled);
    }

    #[test]
    fn a_link_to_a_file_elsewhere_is_not_followed() {
        let secret = Folder::new(&[("key.txt", "the secret word")]);
        let f = Folder::new(&[("a.txt", "one")]);
        let (from, link) = (secret.workspace.root().join("key.txt"), f.workspace.root().join("notes.txt"));
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&from, &link);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&from, &link);
        // Windows allows it only to developers and administrators.
        if let Err(e) = made {
            if !cfg!(windows) {
                panic!("{e}");
            }
            eprintln!("no link could be made, so nothing was tested: {e}");
            return;
        }
        let cancel = CancellationToken::new();
        let to = f.workspace.root().parent().unwrap().join("copy");
        let snapshot = make(&f.workspace, &to, &cancel).unwrap();
        assert!(!snapshot.files.contains_key("notes.txt") && !to.join("notes.txt").exists());
        let q = crate::search::Query {
            text: "secret word",
            regex: false,
            ignore_case: true,
            files: None,
            context: 0,
            most: 10,
        };
        assert_eq!(crate::search::search(&f.workspace, f.workspace.root(), &q, &cancel).unwrap().1, 0);
        assert!(crate::search::list(&f.workspace, f.workspace.root(), 1, &cancel).0.contains("notes.txt  (a link)"));
    }

    #[test]
    fn packages_that_belong_to_the_project_are_copied() {
        let f = Folder::new(&[("vendor/own/lib.php", "<?php")]);
        let to = f.workspace.root().parent().unwrap().join("copy");
        let snapshot = make(&f.workspace, &to, &CancellationToken::new()).unwrap();
        assert!(snapshot.files.contains_key("vendor/own/lib.php"));
        fs::write(to.join("vendor/own/lib.php"), "changed").unwrap();
        assert_eq!(f.read("vendor/own/lib.php"), "<?php");
    }
}
