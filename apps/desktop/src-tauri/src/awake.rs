//! A computer that nobody touches falls asleep, also in the middle of work. A program can ask it not to.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
pub use mac::Awake;
#[cfg(windows)]
pub use windows::Awake;
