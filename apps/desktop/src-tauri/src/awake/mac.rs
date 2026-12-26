//! A Mac that nobody touches falls asleep, and long before that it slows down every app that nobody sees. An app can say that
//! it is at work. `pmset -g assertions` lists who keeps a Mac awake, with the words that are given here.

#![allow(unsafe_code)]

use domain::brand::brand;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

/// Holds for as long as it lives. When this program ends, also after a crash, macOS forgets it.
pub struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: nobody looks into it. It is only handed back to macOS, which takes it from any thread.
unsafe impl Send for Awake {}

impl Awake {
    /// The computer does not fall asleep by itself. The screen may still go dark, and whoever closes the lid or chooses sleep
    /// in the menu gets it.
    pub fn new() -> std::io::Result<Self> {
        Ok(Self::with(NSActivityOptions::UserInitiated))
    }

    /// The app stays as fast as it is when its window is closed or behind others. There is work that nobody watches then, and
    /// other programs that wait for an answer. The computer may still fall asleep.
    pub fn at_full_speed() -> Self {
        Self::with(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep)
    }

    fn with(kind: NSActivityOptions) -> Self {
        autoreleasepool(|_| {
            let why = NSString::from_str(&format!("{} is at work", brand().name));
            Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(kind, &why))
        })
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: it is what `with` got from the same place.
        autoreleasepool(|_| unsafe { NSProcessInfo::processInfo().endActivity(&self.0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn macos_knows_who_keeps_it_awake() {
        let listed = || {
            let out = Command::new("/usr/bin/pmset").args(["-g", "assertions"]).output().unwrap();
            let own = format!("pid {}(", std::process::id());
            let out = String::from_utf8_lossy(&out.stdout).into_owned();
            out.lines().any(|l| {
                l.contains(&own)
                    && l.contains("PreventUserIdleSystemSleep")
                    && l.contains(&format!("{} is at work", brand().name))
            })
        };
        let fast = Awake::at_full_speed();
        assert!(!listed(), "it may still fall asleep");
        let awake = Awake::new().unwrap();
        assert!(listed());
        // Somebody else may still hold on to it, such as macOS itself.
        let _held = awake.0.clone();
        // From another thread than the one that began it.
        std::thread::spawn(move || drop(awake)).join().unwrap();
        assert!(!listed(), "it could never fall asleep again");
        drop(fast);
    }
}
