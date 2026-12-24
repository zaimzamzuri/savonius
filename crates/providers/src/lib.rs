//! Talks to the providers: one adapter per protocol, one data file per provider.

pub mod catalogue;
pub mod client;
pub mod errors;
pub mod gemini;
pub mod headers;
pub mod openai;
pub mod profile;
pub mod sse;
pub mod think;

pub use client::{AccountState, Call, ChatStream, Client, Endpoint, Timeouts, body, is_near};
pub use profile::Profile;
