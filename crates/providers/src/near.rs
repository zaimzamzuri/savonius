//! Which addresses belong to the user: this computer, and the network it is in. It goes by the address alone and looks
//! nothing up, so that the answer is the same every time.

use std::net::{IpAddr, Ipv4Addr};

/// Names that only a network at home or a private tunnel knows.
const ENDS: [&str; 7] = [".local", ".lan", ".home", ".home.arpa", ".internal", ".localdomain", ".ts.net"];

fn host(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']).trim_end_matches('.').to_lowercase();
    Some(host).filter(|h| !h.is_empty())
}

fn near(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The ranges that are never handed out on the internet. The last one is what tunnels such as Tailscale use.
fn private(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || (a == 100 && (64..128).contains(&b))
}

/// Whether an address is on this computer.
pub fn is_near(url: &str) -> bool {
    host(url).is_some_and(|h| near(&h))
}

/// Whether an address is on this computer or in the user's own network.
pub fn is_home(url: &str) -> bool {
    let Some(host) = host(url) else { return false };
    if near(&host) {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => private(ip),
        Ok(IpAddr::V6(ip)) => ip.to_ipv4_mapped().map_or(ip.is_unique_local() || ip.is_unicast_link_local(), private),
        // "http://bedroom-pc:8080": a name without a dot can only be a computer nearby.
        Err(_) => !host.contains('.') || ENDS.iter().any(|end| host.ends_with(end)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_at_home_is_told_from_one_on_the_internet() {
        for (url, home) in [
            ("http://127.0.0.1:8080/v1", true),
            ("http://localhost:11434", true),
            ("http://192.168.1.20:1234/v1", true),
            ("http://10.0.0.5/", true),
            ("http://172.31.0.1/", true),
            ("http://172.32.0.1/", false),
            ("http://169.254.3.4/", true),
            ("http://100.101.102.103:8080/", true),
            ("http://100.128.0.1/", false),
            ("http://[fd7a:115c:a1e0::1]:8080/v1", true),
            ("http://[fe80::1]/", true),
            ("http://[::ffff:192.168.1.4]/", true),
            ("http://[::ffff:8.8.8.8]/", false),
            ("http://[2606:4700::1111]/", false),
            ("http://bedroom-pc:8080/v1", true),
            ("http://mini.local:1234/", true),
            ("http://nas.home.arpa/", true),
            ("http://pc.tail1234.ts.net/", true),
            ("https://api.example.com/v1", false),
            ("http://192.168.1.20.example.com/", false),
            ("http://local.example.com/", false),
            ("http://8.8.8.8/", false),
            ("http://0.0.0.0/", false),
            ("not an address", false),
        ] {
            assert_eq!(is_home(url), home, "{url}");
        }
    }
}
