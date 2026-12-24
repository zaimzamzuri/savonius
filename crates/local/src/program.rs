//! llama.cpp, the program that runs the models. The app brings one fixed version of it (config/llama.toml) and picks the
//! build that fits the graphics card. It lies in a folder of its own and changes nothing else on the computer.

use crate::fetch::{Fetch, Piece, Told, Word, enough_room, is_there, part_of, stopped};
use crate::machine::{Machine, Maker};
use crate::size_words;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;
use tools::{Failure, Result};
use zip::ZipArchive;

const OWN: &str = include_str!("../../../config/llama.toml");
/// Unpacked, a build takes about this many times the room of its packed files.
const GROWS: u64 = 4;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Builds {
    pub version: String,
    pub released: String,
    pub licence: String,
    pub page: String,
    pub address: String,
    #[serde(rename = "build")]
    pub builds: Vec<Build>,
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
    /// It needs a graphics card, but whose does not matter.
    #[serde(default)]
    pub any_card: bool,
    #[serde(rename = "file")]
    pub files: Vec<Packed>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Packed {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

impl Build {
    pub fn fits(&self, machine: &Machine) -> bool {
        let least =
            |have: Option<f64>, need: Option<f64>| need.is_none_or(|need| have.is_some_and(|have| have >= need));
        self.system == machine.system
            && match self.maker {
                Some(maker) => machine.cards.iter().any(|c| {
                    c.maker == maker && least(c.driver.parse().ok(), self.driver) && least(c.compute, self.compute)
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

    /// Those that run here, the best first.
    pub fn fitting(&self, machine: &Machine) -> Vec<&Build> {
        self.builds.iter().filter(|b| b.fits(machine)).collect()
    }

    fn folder(&self, root: &Path, build: &Build) -> PathBuf {
        root.join(format!("{}-{}", self.version, build.id))
    }

    pub fn installed(&self, root: &Path, build: &Build) -> Option<Installed> {
        let program = find(&self.folder(root, build))?;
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
                address: format!("{}{}", self.address, file.name),
                size: file.size,
                sha256: file.sha256.clone(),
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
        let stop = cancel.clone();
        let work = tokio::task::spawn_blocking(move || {
            let fresh = part_of(&folder);
            clear(&fresh)?;
            for file in &files {
                unpack(&packed.join(&file.name), &fresh, &stop)?;
            }
            if find(&fresh).is_none() {
                return Err(Failure::failed("The download holds no llama-server. Please report this."));
            }
            clear(&folder)?;
            std::fs::rename(&fresh, &folder)
                .map_err(|e| Failure::failed(format!("{} cannot be written: {e}.", folder.display())))?;
            for file in &files {
                let _ = std::fs::remove_file(packed.join(&file.name));
            }
            Ok(())
        });
        work.await.map_err(|e| Failure::failed(e.to_string()))??;
        self.installed(root, build).ok_or_else(|| {
            Failure::failed("llama.cpp was unpacked but is not there. A virus scanner may have taken it away.")
        })
    }

    /// Takes other versions and builds away, except the one that is given. What is still running stays until next time.
    pub fn tidy(&self, root: &Path, keep: Option<&str>) {
        let Ok(entries) = std::fs::read_dir(root) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Only what this app has made: names such as "b13692-vulkan".
            let ours = name
                .strip_prefix('b')
                .and_then(|n| n.split_once('-'))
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

/// The server lies in the folder itself or one below.
fn find(folder: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    let own = folder.join(name);
    if own.is_file() {
        return Some(own);
    }
    std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path().join(name)).find(|p| p.is_file())
}

fn unpack(packed: &Path, to: &Path, cancel: &CancellationToken) -> Result<()> {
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
    }

    #[test]
    fn the_list_is_complete() {
        let builds = Builds::own().unwrap();
        assert!(builds.address.starts_with("https://github.com/ggml-org/llama.cpp/releases/download/"));
        assert!(builds.address.ends_with(&format!("/{}/", builds.version)));
        for file in builds.builds.iter().flat_map(|b| &b.files) {
            assert!(file.sha256.len() == 64 && file.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", file.name);
            assert!(file.size > 10_000_000 && file.name.ends_with(".zip"), "{}", file.name);
        }
        let last = builds.builds.last().unwrap();
        assert!(!last.needs_card(), "the last one runs everywhere");
        assert!(builds.builds.iter().filter(|b| b.id != last.id).all(Build::needs_card));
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
        let packed = [pack(&[(name, b"program"), ("sub/one.dll", b"1")]), pack(&[("two.dll", b"2")])];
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
        });
        let build = Build {
            id: "test".into(),
            name: "Test".into(),
            system: "x".into(),
            maker: None,
            driver: None,
            compute: None,
            any_card: false,
            files: files.collect(),
        };
        let builds = Builds { version: "b7".into(), address, builds: vec![], ..Builds::own().unwrap() };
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
