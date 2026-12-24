//! The window's files. They are built by apps/desktop and carried inside the program, so nothing has to be installed next
//! to it.

use api::{Asset, Pages};
use std::path::PathBuf;

include!(concat!(env!("OUT_DIR"), "/files.rs"));

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>Not built yet</title><body style=\"font:16px/1.6 system-ui;max-width:34rem;margin:15vh auto;padding:0 1rem\"><h1>The window is not built yet</h1><p>This program was made without its window. The engine and the command line work.</p><p>To build it: <code>cd apps/desktop &amp;&amp; npm ci &amp;&amp; npm run build</code>, then build the program again.</p>";

fn mime(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "json" | "webmanifest" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn asset(name: &str, bytes: std::borrow::Cow<'static, [u8]>) -> Asset {
    // The build puts a mark of the content into the name of everything in this folder.
    Asset { mime: mime(name), bytes, forever: name.starts_with("assets/") }
}

/// The files this program was built with.
pub struct Carried;

impl Pages for Carried {
    fn find(&self, path: &str) -> Option<Asset> {
        let path = if path.is_empty() { "index.html" } else { path };
        if FILES.is_empty() && path == "index.html" {
            return Some(asset(path, NOT_BUILT.as_bytes().into()));
        }
        let (name, bytes) = FILES.iter().find(|f| f.0 == path)?;
        Some(asset(name, (*bytes).into()))
    }
}

/// Reads them from a folder every time, for somebody who is working on the window.
pub struct Folder(pub PathBuf);

impl Pages for Folder {
    fn find(&self, path: &str) -> Option<Asset> {
        let path = if path.is_empty() { "index.html" } else { path };
        let plain = |part: &str| {
            !part.starts_with('.') && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        if !path.split('/').all(|part| !part.is_empty() && plain(part)) {
            return None;
        }
        Some(asset(path, std::fs::read(self.0.join(path)).ok()?.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_always_a_first_page_and_a_folder_shows_only_what_is_in_it() {
        assert!(Carried.find("").unwrap().mime.starts_with("text/html"));
        assert!(Carried.find("nothing.js").is_none());
        let folder = std::env::temp_dir().join(format!("savpages{}", std::process::id()));
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("index.html"), "x").unwrap();
        std::fs::write(folder.join("assets/a-1.js"), "1").unwrap();
        std::fs::write(folder.with_extension("txt"), "secret").unwrap();
        let pages = Folder(folder.clone());
        assert_eq!(&*pages.find("").unwrap().bytes, b"x");
        assert!(pages.find("assets/a-1.js").unwrap().forever);
        let outside = format!("../{}.txt", folder.file_name().unwrap().to_string_lossy());
        for path in [outside.as_str(), "..\\x", "C:/x", "/x", ".hidden", "assets//a-1.js"] {
            assert!(pages.find(path).is_none(), "{path}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::remove_file(folder.with_extension("txt")).unwrap();
    }
}
