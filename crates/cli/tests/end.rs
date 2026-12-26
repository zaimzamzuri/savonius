//! How the app ends when it is told to from outside.
#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Somebody closes the window of the terminal, signs out or uses `kill`. That is not a fault: the app puts everything in
/// order first, as after Ctrl+C.
#[test]
fn a_closed_terminal_ends_it_in_good_order() {
    for how in ["-HUP", "-TERM", "-INT"] {
        let data = std::env::temp_dir().join(domain::ids::new_id("end"));
        let mut app = Command::new(env!("CARGO_BIN_EXE_cli"))
            .args(["serve", "--data"])
            .arg(&data)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let note = data.join("open.json");
        let until = |is: &mut dyn FnMut() -> bool| {
            (0..600).any(|_| {
                std::thread::sleep(Duration::from_millis(50));
                is()
            })
        };
        assert!(until(&mut || note.exists()), "it did not open");
        // The note is written a moment before it listens for the end.
        std::thread::sleep(Duration::from_millis(300));
        assert!(Command::new("/bin/kill").args([how, &app.id().to_string()]).status().unwrap().success());
        let mut end = None;
        let ended = until(&mut || {
            end = app.try_wait().unwrap();
            end.is_some()
        });
        if !ended {
            app.kill().unwrap();
        }
        let end = end.unwrap_or_else(|| panic!("{how} did not end it"));
        assert_eq!((end.code(), end.signal(), note.exists()), (Some(0), None, false), "after {how}");
        std::fs::remove_dir_all(&data).unwrap();
    }
}
