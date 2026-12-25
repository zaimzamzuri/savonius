//! Who is who.

use crate::Trouble;
use std::fmt;

const SIZE: usize = 32;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Option<[u8; SIZE]> {
    let mut out = [0; SIZE];
    if text.len() != 2 * SIZE || !text.is_ascii() {
        return None;
    }
    for (byte, at) in out.iter_mut().zip((0..).step_by(2)) {
        *byte = u8::from_str_radix(&text[at..at + 2], 16).ok()?;
    }
    Some(out)
}

/// The public half of a computer's key. It says which computer it is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(pub(crate) [u8; SIZE]);

impl Key {
    pub fn text(&self) -> String {
        hex(&self.0)
    }
    pub fn read(text: &str) -> Option<Self> {
        from_hex(text).map(Self)
    }
    /// By this a computer is found again in the network when its address is another one. It proves nothing.
    pub fn mark(&self) -> String {
        hex(&self.0[..8])
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({}…)", self.mark())
    }
}

/// This computer: both halves of its key.
pub struct Identity {
    pub(crate) secret: [u8; SIZE],
    pub key: Key,
}

impl Identity {
    pub fn new() -> Result<Self, Trouble> {
        let broken = |e: snow::Error| Trouble::Broken(e.to_string());
        let pair = snow::Builder::new(crate::greet::pattern(crate::greet::TALK)).generate_keypair().map_err(broken)?;
        let sized =
            |half: Vec<u8>| <[u8; SIZE]>::try_from(half).map_err(|_| Trouble::Broken("a key of another size".into()));
        Ok(Self { secret: sized(pair.private)?, key: Key(sized(pair.public)?) })
    }

    /// As it is kept. Whoever has this text is this computer, so it goes to the system's credential manager and nowhere else.
    pub fn text(&self) -> String {
        format!("{}{}", hex(&self.secret), self.key.text())
    }

    pub fn read(text: &str) -> Option<Self> {
        let (secret, public) = text.trim().split_at_checked(2 * SIZE)?;
        Some(Self { secret: from_hex(secret)?, key: Key::read(public)? })
    }
}
