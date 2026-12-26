//! Starts the engine and opens its doors: one on this computer for the window, one for other programs, which speaks the
//! protocols of OpenAI and Anthropic and takes jobs over MCP, one for the window on the user's other devices, and one for
//! another computer of the user that this one runs models for. Both programs around it, the desktop app and the command
//! line, use exactly this.

mod answers;
pub mod app;
mod devices;
mod door;
mod events;
mod helping;
mod jobs;
mod keys;
pub mod log;
mod oops;
pub mod outside;
mod playground;
pub mod prove;
mod tailnet;
pub mod update;
mod v1;
mod window;

pub use app::{App, Shell, Start, StartError};
pub use door::{Asset, Pages, open};
pub use engine::backup;
pub use store::{
    forget_system_secrets as forget_keys, keys_to_hand_over, system_will_ask as will_ask_for_keys, take_over_keys,
};
pub use tools::admin::help_if_asked;
