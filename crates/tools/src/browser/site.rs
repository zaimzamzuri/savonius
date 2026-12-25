//! Shows the pages of a project as they lie in its folder. There is no server and no port that anybody else could reach:
//! the browsers of this app get them through the gate, under a name such as "tea-shop.localhost".

use super::held;
use crate::path::{Workspace, is_for_secrets, may_hold_secrets};
use http_body_util::Full;
use hyper::body::{Body, Bytes};
use hyper::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_RANGE, CONTENT_TYPE, HOST, LOCATION, RANGE};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use reqwest::Url;
use std::collections::HashMap;
use std::convert::Infallible;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tokio::io::DuplexStream;

const ENDING: &str = ".localhost";
/// Folders in which the finished pages of a project usually lie. Each is a site of its own, because its pages count their
/// addresses from there.
const FOLDERS: [&str; 12] =
    ["public", "dist", "build", "out", "_site", "docs", "site", "www", "web", "htdocs", "static", "html"];
/// The most of a file that is sent in one piece. A film is asked for in pieces anyway.
const PIECE: u64 = 8 * 1024 * 1024;
const MOST: u64 = 64 * 1024 * 1024;

type Stamp = Option<(SystemTime, u64)>;

pub struct Site {
    folder: Workspace,
    name: String,
    /// What the page that is shown is made of, each file with its last change. None: it was not there.
    asked: Mutex<HashMap<PathBuf, Stamp>>,
}

fn stamp(path: &Path) -> Stamp {
    let about = std::fs::metadata(path).ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// "Tea Shop!" becomes "tea-shop".
fn plain_name(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "project".into() } else { out.into() }
}

/// Its page is only the frame of a program that has to be built first. As it lies there, a browser shows nothing.
fn needs_a_server(page: &Path) -> bool {
    let text = std::fs::read_to_string(page).unwrap_or_default();
    let source = regex::Regex::new(r#"(?i)<script[^>]+src\s*=\s*["'][^"']+\.(tsx?|jsx|vue|svelte)["'?]"#);
    source.is_ok_and(|r| r.is_match(&text))
}

impl Site {
    pub fn new(folder: Workspace, title: &str) -> Self {
        Self { folder, name: plain_name(title), asked: Mutex::default() }
    }

    fn address(&self, folder: &str) -> String {
        let dot = if folder.is_empty() { "" } else { "." };
        format!("http://{folder}{dot}{}{ENDING}/", self.name)
    }

    /// Where its folder begins.
    pub fn home(&self) -> String {
        self.address("")
    }

    /// The address of a page of the project that is given by its place, such as "about.html" or the whole path on this
    /// computer.
    pub fn address_of(&self, place: &str) -> Option<Url> {
        let place = place.strip_prefix("file:///").unwrap_or(place);
        let inside = place.trim_start_matches(['/', '\\']);
        if inside.is_empty() {
            return None;
        }
        let there = |text: &str| self.folder.existing(text).ok().map(|p| self.folder.show(&p));
        let found = there(place).or_else(|| there(inside));
        let found = found.or_else(|| FOLDERS.iter().find_map(|f| there(&format!("{f}/{inside}"))))?;
        // Pages in a folder of finished ones count their addresses from there.
        let (folder, rest) = match found.split_once('/') {
            Some((f, rest)) if FOLDERS.contains(&f) && there(&format!("{f}/index.html")).is_some() => (f, rest),
            _ => ("", found.as_str()),
        };
        let mut url = Url::parse(&self.address(folder)).ok()?;
        url.path_segments_mut().ok()?.clear().extend(rest.split('/').filter(|p| *p != "."));
        Some(url)
    }

    /// The pages this project has, the best one to begin with first.
    pub fn starts(&self) -> Vec<String> {
        let page = |folder: &str| {
            let text = format!("{folder}/index.html");
            let page = self.folder.existing(text.trim_start_matches('/')).ok()?;
            (page.is_file() && !needs_a_server(&page)).then(|| self.address(folder))
        };
        let mut out: Vec<String> = std::iter::once("").chain(FOLDERS).filter_map(page).collect();
        if out.is_empty() {
            // One page alone may have any name.
            let files = std::fs::read_dir(self.folder.root()).into_iter().flatten().flatten().map(|e| e.file_name());
            let mut pages: Vec<String> = files.filter_map(|n| n.into_string().ok()).collect();
            let is_page = |n: &String| [".html", ".htm"].iter().any(|e| n.to_ascii_lowercase().ends_with(e));
            pages.retain(|n| is_page(n) && !needs_a_server(&self.folder.root().join(n)));
            pages.sort();
            let first = Url::parse(&self.address("")).ok().zip(pages.first()).and_then(|(u, n)| u.join(n).ok());
            out.extend(first.map(String::from));
        }
        out
    }

    /// The part of the project a host stands for. None: it is none of this one's.
    fn folder_of(&self, host: &str) -> Option<String> {
        let rest = host.strip_suffix(ENDING)?.strip_suffix(self.name.as_str())?;
        if rest.is_empty() {
            return Some(String::new());
        }
        rest.strip_suffix('.').filter(|f| FOLDERS.contains(f)).map(str::to_string)
    }

    pub fn has(&self, host: &str) -> bool {
        self.folder_of(host).is_some()
    }

    /// Whether this address is a page of the project.
    pub fn holds(&self, url: &Url) -> bool {
        url.scheme() == "http" && url.port().is_none() && url.host_str().is_some_and(|h| self.has(h))
    }

    /// The file behind an address of the project, for somebody who wants to change it.
    pub fn file_of(&self, url: &Url) -> Option<String> {
        let folder = self.folder_of(url.host_str()?).filter(|_| self.holds(url))?;
        let text = [folder.as_str(), decoded(url.path())?.trim_matches('/')].join("/");
        let text = text.trim_matches('/');
        let found = [text.to_string(), format!("{text}/index.html"), format!("{text}.html")];
        let found =
            found.iter().filter_map(|t| self.folder.existing(t.trim_start_matches('/')).ok()).find(|p| p.is_file());
        found.map(|p| self.folder.show(&p))
    }

    /// Whether a file of the page that is shown is different now. True once for each change.
    pub fn changed(&self) -> bool {
        let mut different = false;
        for (path, was) in held(&self.asked).iter_mut() {
            let now = stamp(path);
            different |= now != *was;
            *was = now;
        }
        different
    }

    /// One connection of a browser. It ends when the browser lets go of it.
    pub(super) fn connect(self: &Arc<Self>) -> DuplexStream {
        let (theirs, ours) = tokio::io::duplex(256 * 1024);
        let site = self.clone();
        tokio::spawn(async move {
            let answer = service_fn(move |r| {
                let site = site.clone();
                async move { Ok::<_, Infallible>(site.answer(r).await) }
            });
            let _ = http1::Builder::new().serve_connection(TokioIo::new(ours), answer).await;
        });
        theirs
    }

    async fn answer<B: Body>(self: Arc<Self>, r: Request<B>) -> Response<Full<Bytes>> {
        if !matches!(*r.method(), Method::GET | Method::HEAD) {
            return words(
                StatusCode::METHOD_NOT_ALLOWED,
                "Nothing can be sent here. This is the folder of the project and not a server.",
            );
        }
        let head = |name| r.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        // A page, and not something in it: what belonged to the page before it no longer counts.
        if r.headers().get("sec-fetch-dest").is_some_and(|d| d == "document") {
            held(&self.asked).clear();
        }
        let (host, path, range) = (head(HOST), r.uri().path().to_string(), head(RANGE));
        let work = tokio::task::spawn_blocking(move || self.file(&host, &path, &range));
        work.await.unwrap_or_else(|_| words(StatusCode::INTERNAL_SERVER_ERROR, "The file could not be read."))
    }

    fn file(&self, host: &str, path: &str, range: &str) -> Response<Full<Bytes>> {
        let missing = |name: &str| words(StatusCode::NOT_FOUND, &format!("There is no \"{name}\" in this project."));
        let host = host.split(':').next().unwrap_or("").to_ascii_lowercase();
        let (Some(folder), Some(name)) = (self.folder_of(&host), decoded(path)) else { return missing(path) };
        // Hidden files are not for a page, and neither is anything that may hold a password: what a page can read, it can
        // send away.
        let parts = || name.split('/').filter(|p| !p.is_empty());
        if parts().any(|p| p.starts_with('.') || p.contains('\\')) {
            return words(StatusCode::FORBIDDEN, "Hidden files are not shown to a page.");
        }
        let text = std::iter::once(folder.as_str()).filter(|f| !f.is_empty()).chain(parts()).collect::<Vec<_>>();
        let text = text.join("/");
        let mut found = self.folder.existing(&text).ok();
        if found.as_ref().is_some_and(|p| p.is_dir()) {
            if !path.ends_with('/') {
                let mut to = Response::new(Full::default());
                *to.status_mut() = StatusCode::FOUND;
                if let Ok(place) = format!("{path}/").parse() {
                    to.headers_mut().insert(LOCATION, place);
                }
                return to;
            }
            found = found.map(|p| p.join("index.html"));
        } else if found.is_none() {
            // "/about" for the file "about.html", as most hosts do it.
            found = self.folder.existing(&format!("{text}.html")).ok();
        }
        let Some(file) = found.and_then(|p| self.folder.existing(&self.folder.show(&p)).ok()) else {
            // It may still come: then the page is loaded again.
            if let Ok(place) = self.folder.target(&text) {
                held(&self.asked).insert(place, None);
            }
            return missing(&text);
        };
        // Once more with its real name: Windows knows ".env" by a second one.
        let hidden = self.folder.show(&file).split('/').any(|p| p.starts_with('.'));
        if hidden || may_hold_secrets(&file) || file.parent().is_some_and(is_for_secrets) {
            return words(StatusCode::FORBIDDEN, "This file may hold a password, so no page gets it.");
        }
        held(&self.asked).insert(file.clone(), stamp(&file));
        send(&file, range).unwrap_or_else(|_| words(StatusCode::INTERNAL_SERVER_ERROR, "The file could not be read."))
    }
}

/// "%20" and the like. None: it is no text, or it leads out of the folder.
fn decoded(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let number = path.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())?;
            out.push(number);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let out = String::from_utf8(out).ok()?;
    (!out.split('/').any(|p| p == "..")).then_some(out)
}

fn words(status: StatusCode, text: &str) -> Response<Full<Bytes>> {
    let mut out = Response::new(Full::new(Bytes::from(text.to_string())));
    *out.status_mut() = status;
    out.headers_mut().insert(CONTENT_TYPE, "text/plain; charset=utf-8".parse().expect("a plain header"));
    out
}

fn send(file: &Path, range: &str) -> std::io::Result<Response<Full<Bytes>>> {
    let mut open = std::fs::File::open(file)?;
    let size = open.metadata()?.len();
    let asked = part(range, size);
    let (from, to) = asked.unwrap_or((0, size));
    if asked.is_none() && size > MOST {
        return Ok(words(StatusCode::PAYLOAD_TOO_LARGE, "This file is too large to be shown in one piece."));
    }
    open.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    open.take(to - from).read_to_end(&mut bytes)?;
    let end = from + bytes.len() as u64;
    let mut out = Response::new(Full::new(Bytes::from(bytes)));
    let mut set = |name, value: String| {
        if let Ok(value) = value.parse() {
            out.headers_mut().insert(name, value);
        }
    };
    set(CONTENT_TYPE, kind(file).into());
    set(ACCEPT_RANGES, "bytes".into());
    // Always as it is now.
    set(CACHE_CONTROL, "no-store".into());
    if asked.is_some() {
        set(CONTENT_RANGE, format!("bytes {from}-{}/{size}", end.saturating_sub(1)));
        *out.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    Ok(out)
}

/// The piece of a file that "bytes=100-" asks for. None: all of it.
fn part(range: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.trim().parse::<u64>(), to.trim().parse::<u64>()) {
        (Ok(from), Ok(to)) => (from, to.saturating_add(1)),
        (Ok(from), Err(_)) => (from, size),
        // The last so many.
        (Err(_), Ok(last)) => (size.saturating_sub(last), size),
        _ => return None,
    };
    (from < size && from < to).then(|| (from, to.min(size).min(from + PIECE)))
}

fn kind(file: &Path) -> &'static str {
    let end = file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    match end.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" | "apng" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "xml" => "application/xml",
        "txt" | "md" | "csv" | "vtt" | "srt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Folder;
    use http_body_util::BodyExt;

    async fn ask(site: &Arc<Site>, url: &str, more: &[(&str, &str)]) -> (u16, String, String) {
        let url = Url::parse(url).unwrap();
        assert!(site.holds(&url), "{url}");
        let mut r = Request::builder().uri(url.path()).header("host", url.host_str().unwrap());
        for (name, value) in more {
            r = r.header(*name, *value);
        }
        let answer = site.clone().answer(r.body(Full::<Bytes>::default()).unwrap()).await;
        let (head, body) = answer.into_parts();
        let kind = head.headers.get(CONTENT_TYPE).map_or("", |v| v.to_str().unwrap()).to_string();
        let to =
            head.headers.get(LOCATION).or(head.headers.get(CONTENT_RANGE)).map(|v| v.to_str().unwrap().to_string());
        let text = String::from_utf8_lossy(&body.collect().await.unwrap().to_bytes()).into_owned();
        (head.status.as_u16(), kind, to.unwrap_or(text))
    }

    #[tokio::test]
    async fn the_folder_is_a_site_and_its_secrets_stay_in_it() {
        let f = Folder::new(&[
            ("index.html", "<h1>Home</h1>"),
            ("about.html", "About"),
            ("blog/index.html", "Blog"),
            ("a b/ö.css", "p{}"),
            ("dist/index.html", "Built"),
            ("dist/assets/x.js", "1"),
            (".env", "KEY=1"),
            (".git/config", "x"),
            ("keys/id_rsa", "x"),
            ("film.mp4", "0123456789"),
        ]);
        let site = Arc::new(Site::new(f.workspace.clone(), "Tea Shop!"));
        let home = "http://tea-shop.localhost";
        assert_eq!(site.starts(), [format!("{home}/"), "http://dist.tea-shop.localhost/".into()]);
        let html = "text/html; charset=utf-8".to_string();
        assert_eq!(ask(&site, home, &[]).await, (200, html.clone(), "<h1>Home</h1>".into()));
        assert_eq!(ask(&site, &format!("{home}/about"), &[]).await.2, "About");
        assert_eq!(ask(&site, &format!("{home}/blog"), &[]).await.2, "/blog/");
        assert_eq!(ask(&site, &format!("{home}/blog/"), &[]).await.2, "Blog");
        assert_eq!(ask(&site, &format!("{home}/a%20b/%C3%B6.css"), &[]).await.1, "text/css; charset=utf-8");
        // The folder with the finished pages counts its addresses from there.
        assert_eq!(ask(&site, "http://dist.tea-shop.localhost/assets/x.js", &[]).await.2, "1");
        assert_eq!(ask(&site, &format!("{home}/assets/x.js"), &[]).await.0, 404);
        for (path, status) in [
            ("/.env", 403),
            ("/.git/config", 403),
            ("/keys/id_rsa", 403),
            ("/%2e%2e/x", 404),
            ("/%2Eenv", 403),
            ("/no", 404),
        ] {
            assert_eq!(ask(&site, &format!("{home}{path}"), &[]).await.0, status, "{path}");
        }
        let film = format!("{home}/film.mp4");
        assert_eq!(ask(&site, &film, &[("range", "bytes=4-")]).await, (206, "video/mp4".into(), "bytes 4-9/10".into()));
        assert_eq!(ask(&site, &film, &[("range", "bytes=-3")]).await.2, "bytes 7-9/10");
        assert_eq!(ask(&site, &film, &[("range", "bytes=40-")]).await.0, 200);
        for other in [
            "http://shop.localhost/",
            "http://etc.tea-shop.localhost/",
            "http://tea-shop.localhost:81/",
            "https://tea-shop.localhost/",
        ] {
            assert!(!site.holds(&Url::parse(other).unwrap()), "{other}");
        }
    }

    #[tokio::test]
    async fn a_change_of_what_is_shown_is_noticed_once() {
        let f = Folder::new(&[("index.html", "a"), ("other.html", "b")]);
        let site = Arc::new(Site::new(f.workspace.clone(), "x"));
        let page = [("sec-fetch-dest", "document")];
        ask(&site, "http://x.localhost/", &page).await;
        assert_eq!(ask(&site, "http://x.localhost/style.css", &[]).await.0, 404);
        assert!(!site.changed());
        std::fs::write(f.workspace.root().join("other.html"), "nobody looks at it").unwrap();
        assert!(!site.changed());
        std::fs::write(f.workspace.root().join("index.html"), "different").unwrap();
        assert!(site.changed() && !site.changed());
        // What was missing is there now.
        std::fs::write(f.workspace.root().join("style.css"), "p{}").unwrap();
        assert!(site.changed() && !site.changed());
        // Another page: the first one no longer counts.
        ask(&site, "http://x.localhost/other", &page).await;
        std::fs::write(f.workspace.root().join("index.html"), "once more").unwrap();
        assert!(!site.changed());
    }

    #[test]
    fn a_page_is_found_by_its_place_and_the_other_way_round() {
        let f = Folder::new(&[
            ("about us.html", ""),
            ("public/index.html", ""),
            ("public/shop/index.html", ""),
            ("public/team.html", ""),
            ("notes/a.html", ""),
        ]);
        let site = Site::new(f.workspace.clone(), "Tea");
        let find = |place: &str| site.address_of(place).map(String::from);
        let whole = f.workspace.root().join("notes").join("a.html");
        for (place, address, file) in [
            ("about us.html", "http://tea.localhost/about%20us.html", "about us.html"),
            ("/team.html", "http://public.tea.localhost/team.html", "public/team.html"),
            ("public/shop/index.html", "http://public.tea.localhost/shop/index.html", "public/shop/index.html"),
            (whole.to_str().unwrap(), "http://tea.localhost/notes/a.html", "notes/a.html"),
        ] {
            assert_eq!(find(place).as_deref(), Some(address));
            assert_eq!(site.file_of(&Url::parse(address).unwrap()).as_deref(), Some(file));
        }
        for nothing in ["", "/", "nobody.html", "../x.html", "C:\\Windows\\win.ini", "/etc/hosts"] {
            assert_eq!(find(nothing), None, "{nothing}");
        }
        let file = |address: &str| site.file_of(&Url::parse(address).unwrap());
        assert_eq!(file("http://public.tea.localhost/shop/").as_deref(), Some("public/shop/index.html"));
        assert_eq!(file("http://public.tea.localhost/team").as_deref(), Some("public/team.html"));
        assert_eq!((file("http://tea.localhost:81/team"), file("http://other.localhost/")), (None, None));
    }

    #[test]
    fn a_page_that_has_to_be_built_is_not_offered() {
        let f =
            Folder::new(&[("index.html", r#"<div id=root></div><script type="module" src="/src/main.tsx"></script>"#)]);
        assert_eq!(Site::new(f.workspace.clone(), "x").starts(), Vec::<String>::new());
        let f = Folder::new(&[("notes.txt", ""), ("snake.html", "<canvas>")]);
        assert_eq!(Site::new(f.workspace.clone(), "日本").starts(), ["http://project.localhost/snake.html"]);
    }
}
