//! A folder that a test works in.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Duration;

/// It is removed when the test is over.
pub struct Folder(PathBuf);

impl Folder {
    /// `name`: a word for the kind of test, "_", and an id.
    pub fn new(name: &str) -> Self {
        static SWEPT: Once = Once::new();
        let place = std::env::temp_dir();
        let kind = &name[..=name.find('_').expect("a word, \"_\" and an id")];
        SWEPT.call_once(|| sweep(&place, kind));
        let folder = place.join(name);
        std::fs::create_dir_all(&folder).expect("a folder for the test");
        Self(folder)
    }
}

/// The very last test of a run has no time left to clean up. The next run does it.
fn sweep(place: &Path, kind: &str) {
    for one in std::fs::read_dir(place).into_iter().flatten().flatten() {
        let age = one.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let old = age.is_some_and(|a| a > Duration::from_secs(3_600));
        if old && one.file_name().to_string_lossy().starts_with(kind) {
            let _ = std::fs::remove_dir_all(one.path());
        }
    }
}

impl Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let folder = std::mem::take(&mut self.0);
        let gone = move || std::fs::remove_dir_all(&folder).is_ok() || !folder.exists();
        if gone() {
            return;
        }
        // Windows removes nothing that is still open, and the last parts of an app or of a tool server end only after
        // the test.
        std::thread::spawn(move || {
            for _ in 0..200 {
                std::thread::sleep(Duration::from_millis(50));
                if gone() {
                    return;
                }
            }
        });
    }
}
