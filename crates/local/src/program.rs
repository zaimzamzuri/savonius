//! The programs that run models: llama.cpp for those that answer (config/llama.toml), beside it MLX on Macs (config/mlx.toml),
//! OpenVINO on PCs with a chip by Intel (config/openvino.toml), Strata for large models on small cards (config/strata.toml) and
//! Betelgeuse for some cards by NVIDIA (config/betelgeuse.toml), and two more for pictures and sounds (config/media.toml). The app brings one fixed version of each and picks the build that
//! fits the graphics card. Each lies in a folder of its own and changes nothing else on the computer.

use crate::fetch::{Fetch, Piece, Told, Word, enough_room, is_there, part_of, stopped};
use crate::machine::{Machine, Maker};
use crate::size_words;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::Command;
use tokio_util::sync::CancellationToken;
use tools::path::{A_MINUTE, move_to};
use tools::{Failure, Result};
use zip::ZipArchive;

const OWN: &str = include_str!("../../../config/llama.toml");
/// Unpacked, a build takes about this many times the room of its packed files.
const GROWS: u64 = 4;

/// Which program runs a model that answers. The files of the model decide that.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runs {
    #[default]
    Llama,
    /// Made by Apple for its own chips. It reads models in a form of its own.
    Mlx,
    /// The same by Intel.
    #[serde(rename = "openvino")]
    OpenVino,
    /// It keeps the experts of a large model in RAM and works them out there. It has a list of models of its own.
    Strata,
    /// A relative of llama.cpp for some cards by NVIDIA. It runs the same files, so the user decides which of the two does.
    Betelgeuse,
}

impl Runs {
    pub const ALL: [Self; 5] = [Self::Llama, Self::Mlx, Self::OpenVino, Self::Strata, Self::Betelgeuse];

    pub fn title(self) -> &'static str {
        match self {
            Self::Llama => "llama.cpp",
            Self::Mlx => "MLX",
            Self::OpenVino => "OpenVINO",
            Self::Strata => "Strata",
            Self::Betelgeuse => "Betelgeuse",
        }
    }

    /// Where it looks for the key that everybody has to know who asks it.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::OpenVino => "API_KEY",
            Self::Strata => "STRATA_API_KEY",
            _ => "LLAMA_API_KEY",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Builds {
    /// As people call it, like "llama.cpp".
    pub title: String,
    /// The file that is started, without ".exe".
    pub program: String,
    /// What stands before the first number of every version. Only folders with such names are ever taken away.
    pub starts: String,
    pub version: String,
    pub released: String,
    pub licence: String,
    pub page: String,
    pub address: String,
    #[serde(rename = "build")]
    pub builds: Vec<Build>,
    /// What every build needs as well.
    #[serde(default, rename = "part", skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Packed>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub id: String,
    pub name: String,
    pub system: String,
    #[serde(default)]
    pub maker: Option<Maker>,
    #[serde(default)]
    pub driver: Option<f64>,
    #[serde(default)]
    pub compute: Option<f64>,
    /// It was built for cards up to this number only. None: newer ones run it as well.
    #[serde(default)]
    pub compute_most: Option<f64>,
    /// It needs a graphics card, but whose does not matter.
    #[serde(default)]
    pub any_card: bool,
    /// The oldest macOS that it was built for, if that is newer than the one this app needs.
    #[serde(default)]
    pub macos: u32,
    #[serde(rename = "file")]
    pub files: Vec<Packed>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Packed {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// Its whole address, or what follows on the one of the program. None: its name does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The folder below the one of the program into which it is unpacked. Empty: that one itself.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
}

impl Packed {
    fn address_below(&self, base: &str) -> String {
        match self.address.as_deref().unwrap_or(&self.name) {
            whole if whole.starts_with("https://") => whole.into(),
            rest => format!("{base}{rest}"),
        }
    }
}

impl Build {
    pub fn fits(&self, machine: &Machine) -> bool {
        let least =
            |have: Option<f64>, need: Option<f64>| need.is_none_or(|need| have.is_some_and(|have| have >= need));
        self.system == machine.system
            && self.macos <= machine.macos
            && match self.maker {
                Some(maker) => machine.cards.iter().any(|c| {
                    c.maker == maker
                        && least(c.driver.parse().ok(), self.driver)
                        && least(c.compute, self.compute)
                        && self.compute_most.is_none_or(|most| c.compute.is_some_and(|have| have <= most))
                }),
                None => !self.any_card || !machine.cards.is_empty(),
            }
    }
    /// It works on a graphics card, so it is of no use where it does not find one.
    pub fn needs_card(&self) -> bool {
        self.any_card || self.maker.is_some()
    }
    /// Bytes to download.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// The program, ready to be started.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Installed {
    pub version: String,
    pub build: String,
    pub program: PathBuf,
}

impl Builds {
    pub fn own() -> std::result::Result<Self, String> {
        toml::from_str(OWN).map_err(|e| format!("config/llama.toml: {e}"))
    }

    /// Puts what every build needs into each of them.
    pub fn whole(mut self) -> Self {
        let parts = std::mem::take(&mut self.parts);
        for build in &mut self.builds {
            build.files.extend(parts.iter().cloned());
        }
        self
    }

    /// Those that run here, the best first.
    pub fn fitting(&self, machine: &Machine) -> Vec<&Build> {
        self.builds.iter().filter(|b| b.fits(machine)).collect()
    }

    /// None of them runs here, and with this macOS one would.
    pub fn wants_macos(&self, machine: &Machine) -> Option<u32> {
        let close = self.builds.iter().filter(|b| b.system == machine.system && b.macos > machine.macos);
        close.map(|b| b.macos).min().filter(|_| self.fitting(machine).is_empty())
    }

    fn folder(&self, root: &Path, build: &Build) -> PathBuf {
        root.join(format!("{}-{}", self.version, build.id))
    }

    pub fn installed(&self, root: &Path, build: &Build) -> Option<Installed> {
        let program = find(&self.folder(root, build), &self.program)?;
        Some(Installed { version: self.version.clone(), build: build.id.clone(), program })
    }

    /// Downloads and unpacks a build. The folder gets its name last, so one with the right name is complete.
    pub async fn install(
        &self,
        build: &Build,
        root: &Path,
        fetch: &Fetch,
        cancel: &CancellationToken,
        told: Told<'_>,
    ) -> Result<Installed> {
        if let Some(there) = self.installed(root, build) {
            return Ok(there);
        }
        let packed = root.join("downloads");
        let missing =
            build.files.iter().filter(|f| !is_there(&packed.join(&f.name), f.size)).map(|f| f.size).sum::<u64>();
        enough_room(root, missing + build.size() * GROWS)?;
        let mut before = 0;
        for file in &build.files {
            let piece = Piece {
                address: file.address_below(&self.address),
                size: file.size,
                sha256: file.sha256.clone(),
                ..Default::default()
            };
            let all = |word: Word| {
                told(match word {
                    Word::There(n) => Word::There(before + n),
                    waits => waits,
                });
            };
            fetch.file(&piece, &packed.join(&file.name), cancel, &all).await?;
            before += file.size;
        }
        let (folder, files) = (self.folder(root, build), build.files.clone());
        let (stop, program) = (cancel.clone(), self.program.clone());
        let work = tokio::task::spawn_blocking(move || {
            let fresh = part_of(&folder);
            clear(&fresh)?;
            for file in &files {
                unpack(&packed.join(&file.name), &below(&fresh, &file.to), &stop)?;
            }
            if find(&fresh, &program).is_none() {
                return Err(Failure::failed(format!("The download holds no {program}. Please report this.")));
            }
            clear(&folder)?;
            move_to(&fresh, &folder, A_MINUTE)
                .map_err(|e| Failure::failed(format!("{} cannot be written: {e}.", folder.display())))?;
            for file in &files {
                let _ = std::fs::remove_file(packed.join(&file.name));
            }
            Ok(())
        });
        work.await.map_err(|e| Failure::failed(e.to_string()))??;
        self.installed(root, build).ok_or_else(|| {
            let title = &self.title;
            Failure::failed(format!("{title} was unpacked but is not there. A virus scanner may have taken it away."))
        })
    }

    /// Takes other versions and builds away, except the one that is given. What is still running stays until next time.
    pub fn tidy(&self, root: &Path, keep: Option<&str>) {
        let Ok(entries) = std::fs::read_dir(root) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Only what this app has made: names such as "b13692-vulkan" or "v0.9.9-metal".
            let ours = name
                .strip_prefix(self.starts.as_str())
                .and_then(|n| n.split_once(['-', '.']))
                .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if ours && keep != Some(name.as_str()) && entry.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    pub fn name_of(&self, build: &Build) -> String {
        format!("{}-{}", self.version, build.id)
    }
}

fn clear(folder: &Path) -> Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Failure::failed(format!(
            "{} cannot be replaced: {e}. Stop the models that are running, and try again.",
            folder.display()
        ))),
        _ => Ok(()),
    }
}

fn below(folder: &Path, to: &str) -> PathBuf {
    if to.is_empty() { folder.to_path_buf() } else { folder.join(to) }
}

/// The program lies in the folder itself or one below. One in Python has the same name everywhere.
fn find(folder: &Path, program: &str) -> Option<PathBuf> {
    let ending = if program.ends_with(".py") { "" } else { std::env::consts::EXE_SUFFIX };
    let name = format!("{program}{ending}");
    let own = folder.join(&name);
    if own.is_file() {
        return Some(own);
    }
    std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path().join(&name)).find(|p| p.is_file())
}

/// The files for Macs are packed in this way, and hold links from one file to another. The tar of macOS knows both, and
/// refuses names that lead out of the folder.
fn untar(packed: &Path, to: &Path) -> Result<()> {
    let problem = |e: &str| Failure::failed(format!("{} cannot be unpacked: {}.", packed.display(), e.trim()));
    std::fs::create_dir_all(to).map_err(|e| problem(&e.to_string()))?;
    // It finds out by itself how the file is packed.
    let done = Command::new("/usr/bin/tar").arg("-xf").arg(packed).arg("-C").arg(to).output();
    let done = done.map_err(|e| problem(&e.to_string()))?;
    if done.status.success() { Ok(()) } else { Err(problem(&String::from_utf8_lossy(&done.stderr))) }
}

fn unpack(packed: &Path, to: &Path, cancel: &CancellationToken) -> Result<()> {
    let name = packed.to_string_lossy();
    if [".tar.gz", ".tar.xz"].iter().any(|end| name.ends_with(end)) {
        return untar(packed, to);
    }
    let problem = |e: &dyn std::fmt::Display| Failure::failed(format!("{} cannot be unpacked: {e}.", packed.display()));
    let file = File::open(packed).map_err(|e| problem(&e))?;
    let mut zip = ZipArchive::new(BufReader::with_capacity(1 << 20, file)).map_err(|e| problem(&e))?;
    let mut size = 0u64;
    for n in 0..zip.len() {
        size = size.saturating_add(zip.by_index(n).map_err(|e| problem(&e))?.size());
    }
    enough_room(to, size)?;
    tracing::info!("unpacking {} ({})", packed.display(), size_words(size));
    for n in 0..zip.len() {
        if cancel.is_cancelled() {
            return Err(stopped());
        }
        let mut entry = zip.by_index(n).map_err(|e| problem(&e))?;
        // A name such as "../../x" would lead out of the folder.
        let name = entry.enclosed_name().filter(|_| !entry.is_symlink());
        let path = to.join(name.ok_or_else(|| problem(&"it holds a file that leads elsewhere"))?);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| problem(&e))?;
            continue;
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| problem(&e))?;
        }
        let mut out = File::create(&path).map_err(|e| problem(&e))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| problem(&e))?;
        #[cfg(unix)]
        if entry.unix_mode().is_some_and(|mode| mode & 0o100 != 0) {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&path, mode).map_err(|e| problem(&e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Card, GIB};
    use sha2::{Digest, Sha256};
    use std::io::Write;

    fn machine(cards: Vec<Card>) -> Machine {
        Machine { system: "windows-x86_64".into(), cards, ..Default::default() }
    }

    fn nvidia(driver: &str, compute: f64) -> Card {
        let (driver, compute) = (driver.to_string(), Some(compute));
        Card { maker: Maker::Nvidia, memory: 12 * GIB, driver, compute, ..Default::default() }
    }

    fn apple() -> Card {
        Card { maker: Maker::Apple, shared: true, memory: 5 * GIB, ..Default::default() }
    }

    #[test]
    fn every_computer_gets_the_right_build() {
        let builds = Builds::own().unwrap();
        let best = |cards| builds.fitting(&machine(cards)).first().map(|b| b.id.clone()).unwrap();
        assert_eq!(best(vec![nvidia("621.24", 8.6)]), "cuda-13.5");
        assert_eq!(best(vec![nvidia("580.88", 7.5)]), "cuda-13.5");
        assert_eq!(best(vec![nvidia("581.10", 6.1)]), "cuda-12.4", "a card from before Turing");
        assert_eq!(best(vec![nvidia("551.78", 8.6)]), "cuda-12.4");
        assert_eq!(best(vec![nvidia("472.12", 8.6)]), "vulkan", "an old driver");
        assert_eq!(best(vec![Card { maker: Maker::Amd, memory: 16 * GIB, ..Default::default() }]), "vulkan");
        assert_eq!(best(vec![]), "cpu");
        assert!(builds.fitting(&Machine { system: "plan9".into(), ..Default::default() }).is_empty());
        let mac = |cards| Machine { system: "macos-aarch64".into(), cards, ..Default::default() };
        let ids = |machine: &Machine| builds.fitting(machine).iter().map(|b| b.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&mac(vec![apple()])), ["metal", "mac-cpu"]);
        assert_eq!(ids(&mac(vec![])), ["mac-cpu"], "a Mac that only exists in software");
        assert!(ids(&Machine { system: "macos-x86_64".into(), ..Default::default() }).is_empty());
    }

    #[test]
    fn the_list_is_complete() {
        let builds = Builds::own().unwrap();
        assert!(builds.address.starts_with("https://github.com/ggml-org/llama.cpp/releases/download/"));
        assert!(builds.address.ends_with(&format!("/{}/", builds.version)));
        for build in &builds.builds {
            let kind = if build.system.starts_with("macos") { ".tar.gz" } else { ".zip" };
            for file in &build.files {
                assert!(file.sha256.len() == 64 && file.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", file.name);
                assert!(file.size > 10_000_000 && file.name.ends_with(kind), "{}", file.name);
            }
        }
        for system in ["windows-x86_64", "macos-aarch64"] {
            let needs: Vec<bool> = builds.builds.iter().filter(|b| b.system == system).map(Build::needs_card).collect();
            let (last, others) = needs.split_last().unwrap();
            assert!(!last && !others.is_empty() && others.iter().all(|n| *n), "{system}: the last one runs everywhere");
        }
    }

    #[test]
    fn every_mac_gets_the_right_mlx() {
        let builds = crate::whole::Other::mlx().unwrap().program;
        let mac =
            |macos: u32| Machine { system: "macos-aarch64".into(), macos, cards: vec![apple()], ..Default::default() };
        let best = |macos| builds.fitting(&mac(macos)).first().map(|b| b.id.clone());
        assert_eq!(best(28).as_deref(), Some("macos-27"));
        assert_eq!(best(26).as_deref(), Some("macos-26"));
        assert_eq!(best(15).as_deref(), Some("macos-15"));
        assert_eq!((best(14), builds.wants_macos(&mac(14))), (None, Some(15)));
        assert!(builds.fitting(&machine(vec![nvidia("621.24", 8.6)])).is_empty());
        let mut sums = std::collections::HashMap::new();
        for build in &builds.builds {
            assert!(build.files.len() > 30, "{}: with everything that all of them need", build.id);
            let python = build.files.iter().filter(|f| f.to.is_empty()).collect::<Vec<_>>();
            assert!(python.len() == 1 && python[0].name.starts_with("cpython-3.13."), "{python:?}");
            for file in &build.files {
                assert!(file.sha256.len() == 64 && file.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", file.name);
                let address = file.address_below(&builds.address);
                let theirs = [
                    "https://files.pythonhosted.org/packages/",
                    "https://github.com/astral-sh/python-build-standalone/",
                ];
                assert!(theirs.iter().any(|t| address.starts_with(t)), "{address}");
                assert!(address.replace("%2B", "+").ends_with(&format!("/{}", file.name)), "{address}");
                assert!(
                    file.name.ends_with(".whl") && file.to == "site" || file.name.ends_with(".tar.gz"),
                    "{}",
                    file.name
                );
                assert_eq!(sums.entry(&file.name).or_insert(&file.sha256), &&file.sha256);
            }
        }
    }

    fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn installs_once_and_tidies_up() {
        let name = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
        let packed = [
            pack(&[(name, b"program"), ("sub/one.dll", b"1")]),
            pack(&[("two.dll", b"2")]),
            pack(&[("three.py", b"3")]),
        ];
        let served = packed.clone();
        let app = axum::Router::new().route(
            "/{n}",
            axum::routing::get(async move |axum::extract::Path(n): axum::extract::Path<usize>| served[n].clone()),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let files = packed.iter().enumerate().map(|(n, bytes)| Packed {
            name: n.to_string(),
            size: bytes.len() as u64,
            sha256: Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect(),
            // The last one is what every build needs, and lies in a folder below.
            to: if n == 2 { "site".into() } else { String::new() },
            address: (n == 2).then(|| "2".into()),
        });
        let mut files: Vec<Packed> = files.collect();
        let part = files.pop().unwrap();
        let build = Build {
            id: "test".into(),
            name: "Test".into(),
            system: "x".into(),
            maker: None,
            driver: None,
            compute: None,
            compute_most: None,
            any_card: false,
            macos: 0,
            files,
        };
        let builds =
            Builds { version: "b7".into(), address, builds: vec![build], parts: vec![part], ..Builds::own().unwrap() };
        let builds = builds.whole();
        let build = builds.builds[0].clone();
        let root = crate::sample::folder();
        for old in ["b6-test", "b6-vulkan", "my own things"] {
            std::fs::create_dir_all(root.join(old)).unwrap();
        }
        assert!(builds.installed(&root, &build).is_none());
        let seen = std::sync::Mutex::new(vec![]);
        let told = |word: Word| {
            if let Word::There(n) = word {
                seen.lock().unwrap().push(n);
            }
        };
        let fetch = Fetch::new("test").unwrap().hasty();
        let there = builds.install(&build, &root, &fetch, &CancellationToken::new(), &told).await.unwrap();
        assert_eq!(std::fs::read(&there.program).unwrap(), b"program");
        assert!(
            there.program.with_file_name("two.dll").is_file()
                && there.program.with_file_name("sub").join("one.dll").is_file()
        );
        assert_eq!(seen.lock().unwrap().last(), Some(&build.size()));
        assert_eq!(builds.installed(&root, &build), Some(there));
        assert_eq!(std::fs::read_dir(root.join("downloads")).unwrap().count(), 0, "the packed files are gone");
        builds.tidy(&root, Some(&builds.name_of(&build)));
        assert!(root.join("b7-test").exists() && root.join("my own things").exists());
        assert!(!root.join("b6-test").exists() && !root.join("b6-vulkan").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn a_file_for_macs_keeps_its_links() {
        let root = crate::sample::folder();
        let (from, to) = (root.join("from"), root.join("to"));
        std::fs::create_dir_all(from.join("llama-b7")).unwrap();
        std::fs::write(from.join("llama-b7/llama-server"), "program").unwrap();
        std::os::unix::fs::symlink("llama-server", from.join("llama-b7/libllama.dylib")).unwrap();
        let tar = |args: &[&std::ffi::OsStr]| {
            assert!(Command::new("/usr/bin/tar").args(args).status().unwrap().success());
        };
        for (name, how) in [("one.tar.gz", "-czf"), ("one.tar.xz", "-cJf")] {
            let (packed, to) = (root.join(name), to.join(name));
            tar(&[how.as_ref(), packed.as_ref(), "-C".as_ref(), from.as_ref(), "llama-b7".as_ref()]);
            unpack(&packed, &to, &CancellationToken::new()).unwrap();
            assert_eq!(find(&to, "llama-server").unwrap(), to.join("llama-b7/llama-server"));
            assert_eq!(std::fs::read_link(to.join("llama-b7/libllama.dylib")).unwrap(), Path::new("llama-server"));
        }
        let packed = root.join("one.tar.gz");
        std::fs::write(&packed, "no such file").unwrap();
        let end = unpack(&packed, &to, &CancellationToken::new());
        assert!(end.unwrap_err().message.contains("cannot be unpacked"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_program_in_a_zip_can_be_started() {
        use std::os::unix::fs::PermissionsExt;
        let root = crate::sample::folder();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, mode) in [("sd-cli", 0o755), ("notes.txt", 0o644)] {
            zip.start_file(name, zip::write::SimpleFileOptions::default().unix_permissions(mode)).unwrap();
            zip.write_all(b"x").unwrap();
        }
        std::fs::write(root.join("one.zip"), zip.finish().unwrap().into_inner()).unwrap();
        unpack(&root.join("one.zip"), &root.join("in"), &CancellationToken::new()).unwrap();
        let runs =
            |name: &str| std::fs::metadata(root.join("in").join(name)).unwrap().permissions().mode() & 0o100 != 0;
        assert!(runs("sd-cli") && !runs("notes.txt"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_leaves_its_folder() {
        let root = crate::sample::folder();
        std::fs::write(root.join("bad.zip"), pack(&[("../out.txt", b"x")])).unwrap();
        let end = unpack(&root.join("bad.zip"), &root.join("in"), &CancellationToken::new());
        assert!(end.unwrap_err().message.contains("leads elsewhere"));
        assert!(!root.join("out.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
