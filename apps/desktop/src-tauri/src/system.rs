//! What the app leaves in the user's own part of the system, and how it takes that away again: the start together with the
//! system, the command line in every terminal, and the keys. And how a new version takes the place of this one.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
use mac as here;
#[cfg(windows)]
use windows as here;

pub use here::{autostart, cannot_update, install, line_is_busy, start_again, terminal};
#[cfg(target_os = "macos")]
pub use here::{other_work, tidy};

use domain::brand::brand;

/// For somebody who removes the app. The conversations stay where they are.
pub fn clean_up(keys: bool) -> Result<(), String> {
    let done = [
        autostart(false, &api::app::usual_folder()).map_err(|e| e.to_string()),
        terminal(false).map_err(|e| e.to_string()),
        if keys { api::forget_keys(&brand().identifier).map(|_| ()).map_err(|e| e.to_string()) } else { Ok(()) },
    ];
    done.into_iter().collect()
}
