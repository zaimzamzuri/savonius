//! Shows something outside the app: a folder in the file manager or a page in the browser.

use std::path::PathBuf;
use std::process::Command;

/// `what` is a folder that exists or a web address, never anything a model wrote.
pub fn show(what: &str, web: bool) -> std::io::Result<()> {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    let mut command = match (cfg!(windows), cfg!(target_os = "macos")) {
        (true, _) if web => {
            let mut c = Command::new(root.join("System32").join("rundll32.exe"));
            c.arg("url.dll,FileProtocolHandler");
            c
        }
        (true, _) => Command::new(root.join("explorer.exe")),
        (_, true) => Command::new("open"),
        _ => Command::new("xdg-open"),
    };
    command.arg(what).spawn().map(|_| ())
}
