//! Brings large files from the web: models, and the program that runs them. A download that was cut goes on where it
//! stopped, and a file gets its name only after its size and its sum were found right.

use crate::{machine, size_words};
use futures_util::StreamExt;
use reqwest::{Client, Response, StatusCode, Url, header, redirect};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::path::{A_MINUTE, move_to};
use tools::{Failure, FailureKind, Result};

/// What stays free on the drive.
const SPARE: u64 = 1 << 30;
/// Seconds between one try and the next. After the last one it is up to the user to go on.
const PAUSES: &[u64] = &[1, 2, 5, 10, 20, 30, 60, 60];
/// So long without a single byte, and the connection counts as dead.
const SILENCE: Duration = Duration::from_secs(45);
const LONGEST_PAUSE: u64 = 180;
const LONGEST_LIST: usize = 32 << 20;
/// A page keeps files up to this size in Git itself, and names them by Git's own sum.
const MOST_IN_GIT: u64 = 32 << 20;

/// A file on the web, and how to tell that it arrived whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub address: String,
    pub size: u64,
    pub sha256: String,
    /// Small files on Hugging Face have no other sum than the one by which Git knows them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub git: String,
}

impl Piece {
    /// Whether this is the file that was meant. `sum` is the SHA-256 of what came. A file without any sum is never right.
    fn is(&self, file: &Path, sum: &str) -> std::io::Result<bool> {
        if !self.sha256.is_empty() {
            return Ok(sum.eq_ignore_ascii_case(&self.sha256));
        }
        if self.git.is_empty() || self.size > MOST_IN_GIT {
            return Ok(false);
        }
        Ok(git_sum(&std::fs::read(file)?).eq_ignore_ascii_case(&self.git))
    }
}

/// The sum by which Git knows a file.
pub fn git_sum(bytes: &[u8]) -> String {
    let mut own = Sha1::new();
    own.update(format!("blob {}\0", bytes.len()));
    own.update(bytes);
    words_of(own)
}

/// What is heard of a file on its way.
pub enum Word<'a> {
    /// So many bytes of it are there.
    There(u64),
    /// The connection is gone, and it is tried again by itself.
    Waits(&'a Failure),
}

pub type Told<'a> = &'a (dyn Fn(Word) + Send + Sync);

#[derive(Clone)]
pub struct Fetch {
    http: Client,
    pauses: &'static [u64],
}

enum Stop {
    /// Trying again changes nothing.
    Final(Failure),
    /// Seconds the server wants us to wait, or 0.
    Again(Failure, u64),
    /// What is there does not belong to this file.
    Fresh(Failure),
}

pub(crate) fn stopped() -> Failure {
    Failure::new(FailureKind::Cancelled, "Stopped.")
}

fn on_this_computer(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// Everything comes over an encrypted connection. Only a server on this computer may do without one.
fn allowed(url: &Url) -> bool {
    url.scheme() == "https" || (url.scheme() == "http" && on_this_computer(url))
}

impl Fetch {
    pub fn new(user_agent: &str) -> std::result::Result<Self, String> {
        let http = Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(SILENCE)
            .referer(false)
            // Large files lie on other hosts than their pages. No key goes along, so that is harmless.
            .redirect(redirect::Policy::custom(|to| {
                let from_here = to.previous().first().is_some_and(on_this_computer);
                if to.previous().len() > 6 {
                    to.error("the address leads from one place to the next")
                } else if allowed(to.url()) && (from_here || !on_this_computer(to.url())) {
                    to.follow()
                } else {
                    to.error("the address leads to a place without encryption")
                }
            }))
            .build()
            .map_err(|e| format!("could not start the downloads: {e}"))?;
        Ok(Self { http, pauses: PAUSES })
    }

    /// Tries as often as usual, but without waiting long. For tests.
    #[doc(hidden)]
    pub fn hasty(mut self) -> Self {
        self.pauses = &[0, 0, 0];
        self
    }

    async fn ask(&self, address: &str, from: u64) -> std::result::Result<Response, Stop> {
        let url = Url::parse(address).ok().filter(allowed);
        let url = url.ok_or_else(|| Stop::Final(Failure::failed("The address of the file is not a safe one.")))?;
        let host = url.host_str().unwrap_or_default().to_string();
        let mut request = self.http.get(url);
        if from > 0 {
            request = request.header(header::RANGE, format!("bytes={from}-"));
        }
        let answer = request.send().await.map_err(|e| Stop::Again(broken(&host, &e), 0))?;
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        let wait = answer.headers().get(header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse().ok());
        let failure = match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Failure::refused(format!(
                "{host} gives this file only to people who signed in and agreed to its terms."
            )),
            StatusCode::NOT_FOUND | StatusCode::GONE => {
                Failure::new(FailureKind::NotFound, format!("{host} does not have this file."))
            }
            StatusCode::RANGE_NOT_SATISFIABLE => {
                return Err(Stop::Fresh(Failure::failed("The part that was there did not fit any more.")));
            }
            _ => Failure::failed(format!("{host} has a problem right now ({}).", status.as_u16())),
        };
        let again = status == StatusCode::TOO_MANY_REQUESTS
            || status == StatusCode::REQUEST_TIMEOUT
            || status.is_server_error();
        Err(if again { Stop::Again(failure, wait.unwrap_or(0).min(LONGEST_PAUSE)) } else { Stop::Final(failure) })
    }

    /// A list or a description, not a file.
    pub async fn json(&self, address: &str, cancel: &CancellationToken) -> Result<Value> {
        let bytes = self.bytes(address, LONGEST_LIST, cancel).await?;
        serde_json::from_slice(&bytes).map_err(|_| Failure::failed("The server answered something else than expected."))
    }

    /// Something small, as it is.
    pub async fn bytes(&self, address: &str, most: usize, cancel: &CancellationToken) -> Result<Vec<u8>> {
        let read = async {
            let answer = match self.ask(address, 0).await {
                Ok(answer) => answer,
                Err(Stop::Final(e) | Stop::Again(e, _) | Stop::Fresh(e)) => return Err(e),
            };
            let host = answer.url().host_str().unwrap_or_default().to_string();
            let mut bytes = Vec::new();
            let mut stream = answer.bytes_stream();
            while let Some(some) = stream.next().await {
                bytes.extend_from_slice(&some.map_err(|e| broken(&host, &e))?);
                if bytes.len() > most {
                    return Err(Failure::failed(format!("{host} sent more than can be read.")));
                }
            }
            Ok(bytes)
        };
        tokio::select! {
            out = read => out,
            _ = cancel.cancelled() => Err(stopped()),
            _ = tokio::time::sleep(Duration::from_secs(60)) => Err(Failure::new(FailureKind::Timeout, "The server did not answer in time. Try again later.")),
        }
    }

    /// Brings one file to its place. `told` hears how much of it is there.
    pub async fn file(&self, piece: &Piece, to: &Path, cancel: &CancellationToken, told: Told<'_>) -> Result<()> {
        if is_there(to, piece.size) {
            told(Word::There(piece.size));
            return Ok(());
        }
        let part = part_of(to);
        let folder = to.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder).map_err(|e| no_writing(folder, &e))?;
        let missing = piece.size.saturating_sub(std::fs::metadata(&part).map_or(0, |m| m.len()));
        enough_room(folder, missing)?;

        // Reads what is already there, because the sum goes over the whole file.
        let (place, most, stop) = (part.clone(), piece.size, cancel.clone());
        let opened = tokio::task::spawn_blocking(move || Writer::open(&place, most, &stop)).await;
        let mut writer = opened.map_err(|e| Failure::failed(e.to_string()))?.map_err(|e| no_writing(&part, &e))?;
        told(Word::There(writer.length));
        let mut tries = 0;
        while writer.length < piece.size {
            let before = writer.length;
            let (back, end) = self.go_on(piece, writer, cancel, told).await;
            writer = back.map_err(|e| no_writing(&part, &e))?;
            if cancel.is_cancelled() {
                return Err(stopped());
            }
            let (failure, wait) = match end {
                Ok(()) => continue,
                Err(Stop::Final(e)) => return Err(e),
                Err(Stop::Again(e, wait)) => (e, wait),
                Err(Stop::Fresh(e)) => {
                    writer.restart().map_err(|e| no_writing(&part, &e))?;
                    (e, 0)
                }
            };
            if writer.length > before {
                tries = 0;
            }
            let Some(pause) = self.pauses.get(tries) else { return Err(failure) };
            tries += 1;
            // Once is nothing: the next try begins a second later.
            if tries > 1 {
                told(Word::Waits(&failure));
            }
            tracing::info!("a download stopped: {failure} It goes on after {} s.", wait.max(*pause));
            tokio::select! {
                _ = cancel.cancelled() => return Err(stopped()),
                _ = tokio::time::sleep(Duration::from_secs(wait.max(*pause))) => {}
            }
        }
        // Until all of it is really on the drive takes a while.
        let closed = tokio::task::spawn_blocking(move || writer.close()).await;
        let sum = closed.map_err(|e| Failure::failed(e.to_string()))?.map_err(|e| no_writing(&part, &e))?;
        if !piece.is(&part, &sum).map_err(|e| no_writing(&part, &e))? {
            let _ = std::fs::remove_file(&part);
            return Err(Failure::failed(
                "The file arrived damaged: its sum is not the one its makers name. Nothing of it was kept. Download it again.",
            ));
        }
        let (from, place) = (part.clone(), to.to_path_buf());
        let moved = tokio::task::spawn_blocking(move || move_to(&from, &place, A_MINUTE)).await;
        moved.map_err(|e| Failure::failed(e.to_string()))?.map_err(|e| no_writing(to, &e))?;
        told(Word::There(piece.size));
        Ok(())
    }

    /// One connection, for as long as it lasts. The writer comes back in any case, except when the drive took nothing more.
    async fn go_on(
        &self,
        piece: &Piece,
        mut writer: Writer,
        cancel: &CancellationToken,
        told: Told<'_>,
    ) -> (std::io::Result<Writer>, std::result::Result<(), Stop>) {
        let asked = tokio::select! {
            asked = self.ask(&piece.address, writer.length) => asked,
            _ = cancel.cancelled() => return (Ok(writer), Ok(())),
        };
        let answer = match asked {
            Ok(answer) => answer,
            Err(stop) => return (Ok(writer), Err(stop)),
        };
        let goes_on = answer.status() == StatusCode::PARTIAL_CONTENT
            && answer
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with(&format!("bytes {}-", writer.length)));
        if !goes_on && let Err(e) = writer.restart() {
            return (Err(e), Ok(()));
        }
        let changed = || {
            Stop::Final(Failure::failed(
                "The file on the server has another size than it should have, so it was changed there. Look it up again.",
            ))
        };
        if answer.content_length().is_some_and(|n| n != piece.size - writer.length) {
            return (Ok(writer), Err(changed()));
        }
        let host = answer.url().host_str().unwrap_or_default().to_string();
        let mut there = writer.length;
        let (send, mut take) = tokio::sync::mpsc::channel::<Vec<u8>>(8);
        let writing = tokio::task::spawn_blocking(move || {
            while let Some(bytes) = take.blocking_recv() {
                writer.add(&bytes)?;
            }
            Ok(writer)
        });
        let mut stream = answer.bytes_stream();
        let mut block = Vec::with_capacity(BLOCK);
        let end = loop {
            let some = tokio::select! {
                some = stream.next() => some,
                _ = cancel.cancelled() => break Ok(()),
            };
            match some {
                Some(Ok(bytes)) => {
                    there += bytes.len() as u64;
                    if there > piece.size {
                        break Err(changed());
                    }
                    block.extend_from_slice(&bytes);
                    if block.len() >= BLOCK {
                        // The writer has given up: what is wrong with the drive comes out below.
                        if send.send(std::mem::replace(&mut block, Vec::with_capacity(BLOCK))).await.is_err() {
                            break Ok(());
                        }
                        told(Word::There(there));
                    }
                }
                Some(Err(e)) => break Err(Stop::Again(broken(&host, &e), 0)),
                None if there < piece.size => {
                    break Err(Stop::Again(Failure::failed(format!("{host} stopped sending half way.")), 0));
                }
                None => break Ok(()),
            }
        };
        if !block.is_empty() && !matches!(end, Err(Stop::Final(_))) {
            let _ = send.send(block).await;
        }
        drop(send);
        let back = writing.await.unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
        (back, end)
    }
}

/// So much is collected before it is written.
const BLOCK: usize = 1 << 20;

/// The unfinished file and the sum of what is in it.
struct Writer {
    file: File,
    sum: Sha256,
    length: u64,
}

impl Writer {
    fn open(part: &Path, most: u64, cancel: &CancellationToken) -> std::io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(part)?;
        let mut out = Self { file, sum: Sha256::new(), length: 0 };
        if out.file.metadata()?.len() > most {
            out.restart()?;
        }
        let mut buffer = vec![0; BLOCK];
        while !cancel.is_cancelled() {
            match out.file.read(&mut buffer)? {
                0 => return Ok(out),
                n => {
                    out.sum.update(&buffer[..n]);
                    out.length += n as u64;
                }
            }
        }
        Err(std::io::Error::other("stopped"))
    }
    fn restart(&mut self) -> std::io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.sum = Sha256::new();
        self.length = 0;
        Ok(())
    }
    fn add(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.file.write_all(bytes)?;
        self.sum.update(bytes);
        self.length += bytes.len() as u64;
        Ok(())
    }
    fn close(self) -> std::io::Result<String> {
        self.file.sync_all()?;
        Ok(words_of(self.sum))
    }
}

/// The sum of a file that is there.
pub fn sum_of(file: &Path) -> std::io::Result<String> {
    let mut file = File::open(file)?;
    let (mut sum, mut buffer) = (Sha256::new(), vec![0; BLOCK]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(words_of(sum)),
            n => sum.update(&buffer[..n]),
        }
    }
}

fn words_of(sum: impl Digest) -> String {
    sum.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Where a file grows until it is whole.
pub fn part_of(to: &Path) -> PathBuf {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    to.with_file_name(format!("{name}.part"))
}

/// A file has its name only when it was found right, so its size is enough to know it again.
pub fn is_there(file: &Path, size: u64) -> bool {
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() == size)
}

/// Before anything is brought: does it fit?
pub fn enough_room(folder: &Path, bytes: u64) -> Result<()> {
    match machine::room(folder) {
        Some(free) if free < bytes.saturating_add(SPARE) => Err(Failure::failed(format!(
            "There is not enough room: {} are free in {}, but this needs {}, and {} should stay free. Make room, or choose a folder on another drive.",
            size_words(free),
            folder.display(),
            size_words(bytes),
            size_words(SPARE)
        ))),
        _ => Ok(()),
    }
}

fn no_writing(place: &Path, e: &std::io::Error) -> Failure {
    if e.to_string() == "stopped" {
        return stopped();
    }
    let hint = match e.kind() {
        std::io::ErrorKind::StorageFull => " The drive is full: make room, or choose a folder on another drive.",
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
            " The system does not let the app write there. Choose another folder: some are protected, such as Documents."
        }
        _ => "",
    };
    Failure::failed(format!("{} cannot be written: {e}.{hint}", place.display()))
}

fn broken(host: &str, e: &reqwest::Error) -> Failure {
    let why = if e.is_timeout() {
        "did not answer in time"
    } else if e.is_connect() {
        "cannot be reached. Check your internet connection"
    } else if e.is_redirect() {
        "sends us to a place that is not safe"
    } else {
        "broke the connection"
    };
    Failure::failed(format!("{host} {why}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::State;
    use axum::http::{HeaderMap, Response as Reply};
    use axum::routing::get;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    /// A server for one file that breaks off after `breath` bytes each time.
    struct Server {
        file: Vec<u8>,
        breath: usize,
        ranges: bool,
        asked: AtomicUsize,
    }

    async fn serve(server: Arc<Server>) -> String {
        async fn file(State(s): State<Arc<Server>>, headers: HeaderMap) -> Reply<Body> {
            s.asked.fetch_add(1, Ordering::SeqCst);
            let from = headers
                .get("range")
                .and_then(|v| v.to_str().ok()?.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok());
            let from: usize = from.filter(|_| s.ranges).unwrap_or(0);
            let rest = s.file[from.min(s.file.len())..].to_vec();
            let head = Reply::builder().header("content-length", rest.len());
            let head = if from > 0 {
                head.status(206).header("content-range", format!("bytes {from}-{}/{}", s.file.len() - 1, s.file.len()))
            } else {
                head
            };
            let whole = rest.len() <= s.breath;
            let some = axum::body::Bytes::from(rest[..rest.len().min(s.breath)].to_vec());
            // A moment later, so that what came before is on its way.
            let cut = futures_util::stream::once(async {
                tokio::time::sleep(Duration::from_millis(120)).await;
                Err(std::io::Error::other("cut"))
            });
            let parts = futures_util::stream::iter([Ok(some)]).chain(cut).take(if whole { 1 } else { 2 });
            head.body(Body::from_stream(parts)).unwrap()
        }
        let app = axum::Router::new()
            .route("/file", get(file))
            .route(
                "/moved",
                get(async || Reply::builder().status(302).header("location", "/file").body(Body::empty()).unwrap()),
            )
            .route(
                "/away",
                get(async || {
                    Reply::builder()
                        .status(302)
                        .header("location", "http://example.com/file")
                        .body(Body::empty())
                        .unwrap()
                }),
            )
            .route("/locked", get(async || Reply::builder().status(401).body(Body::empty()).unwrap()))
            .with_state(server);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        address
    }

    fn sum(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn content(length: usize) -> Vec<u8> {
        (0..length).map(|n| (n * 7 % 251) as u8).collect()
    }

    #[tokio::test]
    async fn a_download_goes_on_where_it_was_cut() {
        for ranges in [true, false] {
            let file = content(5_000_000);
            // Without ranges it has to arrive in one go, so there the server breaks off only at the beginning.
            let breath = if ranges { 1_700_000 } else { 9_000_000 };
            let server = Arc::new(Server { file: file.clone(), breath, ranges, asked: AtomicUsize::new(0) });
            let address = serve(server.clone()).await;
            let folder = crate::sample::folder();
            let to = folder.join("deep").join("model.gguf");
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            // What an earlier run of the app has left.
            std::fs::write(part_of(&to), &file[..400_000]).unwrap();
            let piece = Piece {
                address: format!("{address}/moved"),
                size: file.len() as u64,
                sha256: sum(&file),
                ..Default::default()
            };
            let seen = AtomicU64::new(0);
            let told = |w: Word| match w {
                Word::There(n) => seen.store(n, Ordering::SeqCst),
                Word::Waits(why) => panic!("it goes on at once: {why}"),
            };
            let fetch = Fetch::new("test").unwrap().hasty();
            fetch.file(&piece, &to, &CancellationToken::new(), &told).await.unwrap();
            assert_eq!(std::fs::read(&to).unwrap(), file);
            assert_eq!(sum_of(&to).unwrap(), piece.sha256);
            assert_eq!(seen.load(Ordering::SeqCst), piece.size);
            assert!(!part_of(&to).exists());
            assert_eq!(server.asked.load(Ordering::SeqCst), if ranges { 3 } else { 1 });
            // The second time nothing is asked for.
            fetch.file(&piece, &to, &CancellationToken::new(), &told).await.unwrap();
            assert_eq!(server.asked.load(Ordering::SeqCst), if ranges { 3 } else { 1 });
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[tokio::test]
    async fn a_small_file_is_known_by_the_sum_of_git() {
        // What "git hash-object" says about a file with this one line.
        assert_eq!(git_sum(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
        let file = content(1_000);
        let server =
            Arc::new(Server { file: file.clone(), breath: usize::MAX, ranges: true, asked: AtomicUsize::new(0) });
        let address = format!("{}/moved", serve(server).await);
        let folder = crate::sample::folder();
        let (fetch, cancel) = (Fetch::new("test").unwrap().hasty(), CancellationToken::new());
        let right = Piece { address, size: 1_000, git: git_sum(&file), ..Default::default() };
        fetch.file(&right, &folder.join("a.json"), &cancel, &|_| {}).await.unwrap();
        assert_eq!(std::fs::read(folder.join("a.json")).unwrap(), file);
        for wrong in [
            Piece { git: git_sum(b"another"), ..right.clone() },
            // The better sum decides, if there is one.
            Piece { sha256: "0".repeat(64), ..right.clone() },
            Piece { git: String::new(), ..right.clone() },
        ] {
            assert!(fetch.file(&wrong, &folder.join("b.json"), &cancel, &|_| {}).await.is_err(), "{wrong:?}");
            assert!(!folder.join("b.json").exists());
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn a_wrong_file_gets_no_name() {
        let file = content(300_000);
        let server =
            Arc::new(Server { file: file.clone(), breath: usize::MAX, ranges: true, asked: AtomicUsize::new(0) });
        let address = serve(server).await;
        let folder = crate::sample::folder();
        let to = folder.join("model.gguf");
        let fetch = Fetch::new("test").unwrap().hasty();
        let get = async |path: &str, size: u64, sha256: String| {
            let piece = Piece { address: format!("{address}/{path}"), size, sha256, ..Default::default() };
            fetch.file(&piece, &to, &CancellationToken::new(), &|_| {}).await.unwrap_err().message
        };
        let size = file.len() as u64;
        assert!(get("file", size, sum(b"something else")).await.contains("damaged"));
        assert!(get("file", size + 1, sum(&file)).await.contains("another size"));
        assert!(get("locked", size, sum(&file)).await.contains("signed in"));
        assert!(get("away", size, sum(&file)).await.contains("not safe"));
        assert!(get("file", u64::MAX / 8, sum(&file)).await.contains("not enough room"));
        assert!(!to.exists(), "nothing of it counts as a model");
        let no = Piece { address: "http://example.com/x".into(), size: 5, sha256: String::new(), ..Default::default() };
        assert!(
            fetch
                .file(&no, &to, &CancellationToken::new(), &|_| {})
                .await
                .unwrap_err()
                .message
                .contains("not a safe one")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn a_lost_connection_is_said_while_it_is_tried_again() {
        let folder = crate::sample::folder();
        let piece =
            Piece { address: "http://127.0.0.1:1/file".into(), size: 10, sha256: String::new(), ..Default::default() };
        let heard = std::sync::Mutex::new(vec![]);
        let told = |w: Word| {
            if let Word::Waits(why) = w {
                heard.lock().unwrap().push(why.message.clone());
            }
        };
        let fetch = Fetch::new("test").unwrap().hasty();
        let end = fetch.file(&piece, &folder.join("x"), &CancellationToken::new(), &told).await.unwrap_err();
        assert!(end.message.contains("cannot be reached"), "{end}");
        assert_eq!(*heard.lock().unwrap(), [end.message.clone(), end.message], "not after the first time");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn stop_keeps_what_is_there() {
        let file = content(4_000_000);
        let server =
            Arc::new(Server { file: file.clone(), breath: usize::MAX, ranges: true, asked: AtomicUsize::new(0) });
        let address = serve(server).await;
        let folder = crate::sample::folder();
        let to = folder.join("model.gguf");
        let piece = Piece {
            address: format!("{address}/file"),
            size: file.len() as u64,
            sha256: sum(&file),
            ..Default::default()
        };
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        // As soon as the first piece is there.
        let told = move |w: Word| {
            if matches!(w, Word::There(1..)) {
                stop.cancel();
            }
        };
        let fetch = Fetch::new("test").unwrap().hasty();
        let end = fetch.file(&piece, &to, &cancel, &told).await.unwrap_err();
        assert_eq!(end.kind, FailureKind::Cancelled);
        assert!(!to.exists());
        let kept = std::fs::metadata(part_of(&to)).unwrap().len();
        assert!(kept > 0 && kept <= piece.size, "{kept}");
        fetch.file(&piece, &to, &CancellationToken::new(), &|_| {}).await.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), file);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
