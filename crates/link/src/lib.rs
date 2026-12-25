//! An encrypted line between the user's own computers, without an account and with nobody in between.
//!
//! Each computer has a key of its own whose secret half never leaves it. Two of them get to know each other once, with a
//! code that one of them shows and that the user types in at the other. From then on each accepts only the other one. The
//! messages for that are those of the Noise protocol (docs/decisions/0028-the-users-other-pcs.md).
//!
//! What goes through the line is none of its business.

mod door;
mod greet;
mod key;
mod line;
mod look;
mod tunnel;

pub use door::{Caller, Code, Door, Keeper};
pub use greet::{call, pair};
pub use key::{Identity, Key};
pub use line::Line;
pub use look::{Found, Sign, addresses, answer, look};
pub use tunnel::Tunnel;

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

/// Where a computer that helps can be reached, unless the user chose another port. Whoever looks for one always asks here.
pub const PORT: u16 = 47_643;

/// So long may it take until two computers have a line. At home it is a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(8);

/// Why there is no line. The words for the user are found by whoever wanted one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Trouble {
    #[error("nobody answers there ({0})")]
    Nobody(String),
    #[error("something else answers there")]
    NotOurs,
    #[error("it speaks another version of this")]
    OtherVersion,
    #[error("it is another computer than the one that was called")]
    Other,
    #[error("it does not know this computer")]
    Stranger,
    #[error("it shows no code")]
    NoCode,
    #[error("this is not its code")]
    WrongCode,
    #[error("its code was tried too often")]
    TooOften,
    #[error("this computer called itself")]
    Ourselves,
    #[error("the line broke ({0})")]
    Broken(String),
}

/// Whether an address can only be nearby: in the user's own network, or in a private tunnel such as Tailscale. Nobody
/// else is answered at all, not even with a no.
fn is_near(ip: IpAddr) -> bool {
    let near = |ip: Ipv4Addr| {
        let [a, b, ..] = ip.octets();
        ip.is_loopback() || ip.is_private() || ip.is_link_local() || (a == 100 && (64..128).contains(&b))
    };
    match ip {
        IpAddr::V4(ip) => near(ip),
        IpAddr::V6(ip) => ip.to_ipv4_mapped().is_some_and(near) || ip.is_loopback(),
    }
}

/// The name of a computer, fit to be shown, wherever it came from.
pub fn tidy(name: &str) -> String {
    let words: Vec<&str> =
        name.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().take(60).collect()
}

#[cfg(test)]
mod tests;
