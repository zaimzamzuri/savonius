//! Identifiers that sort by time: a prefix that says what it is, then 48 bits of time and 80 random bits.

use std::time::{SystemTime, UNIX_EPOCH};

const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

pub fn new_id(prefix: &str) -> String {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let mut random = [0u8; 10];
    getrandom::fill(&mut random).expect("the operating system provides random numbers");
    let mut value = (ms as u128) << 80;
    for (i, byte) in random.iter().enumerate() {
        value |= (*byte as u128) << (8 * (9 - i));
    }
    let mut out = String::with_capacity(prefix.len() + 27);
    out.push_str(prefix);
    out.push('_');
    for i in (0..26).rev() {
        out.push(ALPHABET[((value >> (i * 5)) & 31) as usize] as char);
    }
    out
}

/// Ids also become the names of files and folders. One that came with somebody else's data must not lead to another place.
pub fn is_plain(id: &str) -> bool {
    (3..=100).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// From 0 up to 1. Spreads out retries so that they do not all come at the same moment.
pub fn random_fraction() -> f64 {
    let mut random = [0u8; 4];
    getrandom::fill(&mut random).expect("the operating system provides random numbers");
    u32::from_le_bytes(random) as f64 / (u32::MAX as f64 + 1.0)
}

/// A random secret for local access keys, 256 bits in the same alphabet.
pub fn new_secret(prefix: &str) -> String {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).expect("the operating system provides random numbers");
    let mut out = String::from(prefix);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in random {
        buffer = (buffer << 8) | byte as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_sort_by_time() {
        let a = new_id("run");
        std::thread::sleep(std::time::Duration::from_millis(3));
        let b = new_id("run");
        assert!(a < b, "{a} should come before {b}");
        assert_eq!(a.len(), "run_".len() + 26);
        assert!(is_plain(&a));
        for bad in ["", "ab", "..", "../../x", "a\\b_c", "C:abc", "a.b.c", "run_é123", "run 1", &"a".repeat(101)] {
            assert!(!is_plain(bad), "{bad}");
        }
        let many: std::collections::HashSet<_> = (0..5000).map(|_| new_id("x")).collect();
        assert_eq!(many.len(), 5000);
    }

    #[test]
    fn secrets_are_long_and_different() {
        let (a, b) = (new_secret("sav-"), new_secret("sav-"));
        assert_ne!(a, b);
        assert!(a.len() >= 55 && a.starts_with("sav-"));
    }
}
