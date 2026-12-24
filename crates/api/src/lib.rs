//! Starts the engine and opens its doors: one on this computer for the window, and one for other programs, which speaks
//! the protocol of OpenAI. Both programs around it, the desktop app and the command line, use exactly this.

pub mod app;
mod door;
mod events;
mod keys;
pub mod log;
mod oops;
pub mod outside;
mod playground;
pub mod prove;
pub mod update;
mod v1;
mod window;

pub use app::{App, Shell, Start, StartError};
pub use door::{Asset, Pages, open};
pub use engine::backup;
pub use store::forget_system_secrets as forget_keys;
pub use tools::admin::help_if_asked;
