//! The helper for administrator rights as it really is: this program started once more, and the pipe between the two. Only
//! the question of Windows is left out, so here it has no more rights than the test.
#![cfg(windows)]

use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use tools::process::{Launch, find_program};

const PROGRAM: &str = env!("CARGO_BIN_EXE_cli");

fn launch(args: &[&str]) -> Launch {
    Launch::new(find_program("cmd").unwrap(), args, &std::env::temp_dir())
}

/// Tries to be faster than the helper, as another program on this computer could.
fn stranger(until: Instant) -> Option<String> {
    while Instant::now() < until {
        for pipe in std::fs::read_dir(r"\\.\pipe\").ok()?.flatten() {
            let name = pipe.file_name().to_string_lossy().into_owned();
            if !name.starts_with(&format!("{}-", domain::brand::brand().slug)) {
                continue;
            }
            if let Ok(mut pipe) = std::fs::File::options().read(true).write(true).open(format!(r"\\.\pipe\{name}")) {
                // It says what a helper says, and hopes for an order.
                let hello = br#"{"Here":{"rights":true}}"#;
                let _ = pipe.write_all(&[&(hello.len() as u32).to_le_bytes()[..], hello].concat());
                let mut heard = Vec::new();
                let _ = pipe.read_to_end(&mut heard);
                return Some(String::from_utf8_lossy(&heard).into_owned());
            }
        }
    }
    None
}

#[tokio::test(flavor = "multi_thread")]
async fn the_program_is_its_own_helper_and_listens_to_nobody_else() {
    let thief = std::thread::spawn(|| stranger(Instant::now() + Duration::from_secs(5)));
    let helper = tools::admin::start_without_rights(Path::new(PROGRAM)).await.unwrap();
    let cancel = CancellationToken::new();
    let done = helper.run(&launch(&["/c", "echo", "from-the-helper"]), &cancel).await.unwrap();
    assert_eq!((done.code, done.output.trim()), (Some(0), "from-the-helper"));
    let slow = launch(&["/c", "ping", "-n", "60", "127.0.0.1"]);
    let (stopped, _) = tokio::join!(helper.run(&slow, &cancel), async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        cancel.cancel();
    });
    assert!(stopped.is_err());
    helper.end();
    assert!(helper.wait(Duration::from_secs(5)), "it is still there, so its file could not be replaced");
    // Whether somebody else was in time or not: they never heard anything.
    assert_eq!(thief.join().unwrap().unwrap_or_default(), "");

    // Started by anybody else it finds no app, and looks for none on another computer.
    for pipe in [r"\\.\pipe\nothing-is-here", r"\\127.0.0.1\pipe\nothing-is-here", r"\\.\pipe\..\x", ""] {
        let begun = Instant::now();
        let end = Command::new(PROGRAM).args(["--admin-helper", pipe, "4"]).status().unwrap();
        assert!(!end.success() && begun.elapsed() < Duration::from_secs(5), "{pipe}");
    }
    assert_eq!(Command::new(PROGRAM).arg("--admin-helper").status().unwrap().code(), Some(2));
}
