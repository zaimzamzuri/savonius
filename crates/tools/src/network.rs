//! Which addresses are out on the internet, seen from this computer. With IPv6 every device at home has an address that
//! looks like any other on the internet, and so does this computer itself. Only its own list tells them apart.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Reachable for everybody, going by the address alone.
pub fn is_public(ip: IpAddr) -> bool {
    match inner(ip) {
        IpAddr::V4(ip) => public4(ip),
        IpAddr::V6(ip) => {
            let s = ip.segments();
            // Only 2000::/3 is handed out for public use, and a few parts of it are not.
            (s[0] & 0xe000) == 0x2000 && !(s[0] == 0x2001 && (s[1] == 0xdb8 || s[1] < 0x200))
        }
    }
}

fn public4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (b == 18 || b == 19)))
}

/// Several kinds of IPv6 address carry an IPv4 one inside. Then that one counts.
fn inner(ip: IpAddr) -> IpAddr {
    let IpAddr::V6(v6) = ip else { return ip };
    let s = v6.segments();
    let of = |a: u16, b: u16| IpAddr::V4(Ipv4Addr::new((a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8));
    if let Some(v4) = v6.to_ipv4_mapped() {
        return v4.into();
    }
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return of(s[6], s[7]);
    }
    if s[0] == 0x2002 {
        return of(s[1], s[2]);
    }
    ip
}

/// The addresses of this computer, each with the number of bits that all addresses of its network have in common.
#[derive(Debug, Clone, Default, PartialEq)]
struct Own(Vec<(IpAddr, u8)>);

impl Own {
    fn has(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|(own, bits)| match (own, inner(ip)) {
            // Some connections say zero, which would be the whole internet.
            (IpAddr::V4(a), IpAddr::V4(b)) => same(&a.octets(), &b.octets(), if *bits < 8 { 32 } else { *bits }),
            // A home is given a block of networks, mostly 256: one for the guests, one for the devices, and so on.
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                same(&a.octets(), &b.octets(), if *bits < 32 { 56 } else { *bits }.min(56))
            }
            _ => false,
        })
    }
}

fn same(a: &[u8], b: &[u8], bits: u8) -> bool {
    let (whole, rest) = (bits as usize / 8, bits % 8);
    a[..whole] == b[..whole] && (rest == 0 || (a[whole] ^ b[whole]) >> (8 - rest) == 0)
}

/// Out on the internet: reachable for everybody, and neither this computer nor its network.
pub fn is_outside(ip: IpAddr) -> bool {
    is_public(ip) && own().is_some_and(|own| !own.has(ip))
}

#[cfg(test)]
pub fn own_addresses() -> Vec<IpAddr> {
    own().unwrap().0.into_iter().map(|(ip, _)| ip).collect()
}

/// None: the system does not say. Then nothing counts as outside.
fn own() -> Option<Own> {
    // A page opens dozens of connections, and a laptop changes its network a few times a day.
    static LAST: Mutex<Option<(Instant, Own)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((when, own)) = &*last
        && when.elapsed() < Duration::from_secs(3)
    {
        return Some(own.clone());
    }
    let own = Own(ask()?);
    *last = Some((Instant::now(), own.clone()));
    Some(own)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn ask() -> Option<Vec<(IpAddr, u8)>> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};
    let flags =
        GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_FRIENDLY_NAME;
    let mut size = 16 * 1024u32;
    for _ in 0..5 {
        // Eight bytes at a time, because the list has to begin at such a place.
        let mut room = vec![0u64; size as usize / 8 + 1];
        let first = room.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `first` points to `size` bytes that belong to `room`, which outlives everything read from it below.
        let answer = unsafe { GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), first, &mut size) };
        match answer {
            ERROR_SUCCESS => {}
            ERROR_NO_DATA => return Some(Vec::new()),
            ERROR_BUFFER_OVERFLOW => continue,
            _ => return None,
        }
        let mut out = Vec::new();
        let mut adapter = first.cast_const();
        // SAFETY: Windows has filled in a list whose links and addresses all lie in `room` and end with a null pointer.
        // The family says which of the two forms an address has.
        unsafe {
            while let Some(a) = adapter.as_ref() {
                let mut address = a.FirstUnicastAddress.cast_const();
                while let Some(one) = address.as_ref() {
                    let socket = one.Address.lpSockaddr;
                    if !socket.is_null() {
                        let ip = match (*socket).sa_family {
                            AF_INET => {
                                let v4 = socket.cast::<SOCKADDR_IN>().read_unaligned().sin_addr.S_un.S_addr;
                                Some(IpAddr::V4(Ipv4Addr::from(v4.to_ne_bytes())))
                            }
                            AF_INET6 => {
                                let v6 = socket.cast::<SOCKADDR_IN6>().read_unaligned().sin6_addr.u.Byte;
                                Some(IpAddr::V6(v6.into()))
                            }
                            _ => None,
                        };
                        out.extend(ip.map(|ip| (ip, one.OnLinkPrefixLength)));
                    }
                    address = one.Next;
                }
                adapter = a.Next;
            }
        }
        return Some(out);
    }
    None
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn ask() -> Option<Vec<(IpAddr, u8)>> {
    use libc::{AF_INET, AF_INET6, c_int, ifaddrs, sockaddr, sockaddr_in, sockaddr_in6};
    /// The address as bytes. The part that says how large a network is can be cut short: what is missing there is zero.
    ///
    /// # Safety
    /// `from` is null, or a whole address of the family that is given.
    unsafe fn bytes(from: *const sockaddr, family: c_int) -> Option<Vec<u8>> {
        let whole = if family == AF_INET { size_of::<sockaddr_in>() } else { size_of::<sockaddr_in6>() };
        if from.is_null() {
            return None;
        }
        #[cfg(target_os = "macos")]
        let there = whole.min(unsafe { (*from).sa_len } as usize);
        #[cfg(not(target_os = "macos"))]
        let there = whole;
        let mut room = [0u8; size_of::<sockaddr_in6>()];
        // SAFETY: the system has put this many bytes there, and `room` is as large as the largest of the two.
        unsafe { std::ptr::copy_nonoverlapping(from.cast::<u8>(), room.as_mut_ptr(), there) };
        let (at, length) = if family == AF_INET {
            (std::mem::offset_of!(sockaddr_in, sin_addr), 4)
        } else {
            (std::mem::offset_of!(sockaddr_in6, sin6_addr), 16)
        };
        Some(room[at..at + length].to_vec())
    }
    let mut first: *mut ifaddrs = std::ptr::null_mut();
    // SAFETY: the system puts a list there, which is given back below.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return None;
    }
    let mut out = Vec::new();
    let mut next = first.cast_const();
    // SAFETY: the links and the addresses of the list are null or lead to parts of it, until it is given back.
    while let Some(one) = unsafe { next.as_ref() } {
        next = one.ifa_next;
        let family = if one.ifa_addr.is_null() { continue } else { c_int::from(unsafe { (*one.ifa_addr).sa_family }) };
        if family != AF_INET && family != AF_INET6 {
            continue;
        }
        let (address, network) = unsafe { (bytes(one.ifa_addr, family), bytes(one.ifa_netmask, family)) };
        let ip = address.and_then(|a| match <[u8; 4]>::try_from(&a[..]) {
            Ok(v4) => Some(IpAddr::from(v4)),
            Err(_) => <[u8; 16]>::try_from(&a[..]).ok().map(IpAddr::from),
        });
        let whole = if family == AF_INET { 32 } else { 128 };
        let bits = network.map_or(whole, |n| n.iter().map(|b| b.count_ones() as u8).sum());
        out.extend(ip.map(|ip| (ip, bits)));
    }
    // SAFETY: it comes from the call above, and nothing of it is used any more.
    unsafe { libc::freeifaddrs(first) };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_addresses_are_known_in_every_spelling() {
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001:db8::1",
            "ff02::1",
            "::127.0.0.1",
        ] {
            assert!(!is_public(bad.parse().unwrap()), "{bad}");
        }
        for good in [
            "1.1.1.1",
            "93.184.216.34",
            "172.32.0.1",
            "100.128.0.1",
            "2606:4700::1111",
            "2a00:1450::1",
            "64:ff9b::101:101",
        ] {
            assert!(is_public(good.parse().unwrap()), "{good}");
        }
    }

    #[test]
    fn a_network_with_public_addresses_is_still_the_own_one() {
        let ip = |t: &str| t.parse::<IpAddr>().unwrap();
        let own = Own(vec![
            (ip("2a02:1210:5678:9a01::5"), 64),
            (ip("2a02:1210:5678:9a01:1:2:3:4"), 128),
            (ip("93.184.216.34"), 28),
        ]);
        for (address, here) in [
            ("2a02:1210:5678:9a01::5", true),
            ("2a02:1210:5678:9a01::1", true),
            // The network for guests.
            ("2a02:1210:5678:9aff::1", true),
            // The neighbours.
            ("2a02:1210:5678:9b00::1", false),
            ("2606:4700::1111", false),
            ("93.184.216.34", true),
            ("93.184.216.47", true),
            ("93.184.216.48", false),
            ("::ffff:93.184.216.33", true),
            ("64:ff9b::5db8:d821", true),
            ("2002:5db8:d821::1", true),
        ] {
            assert_eq!(own.has(ip(address)), here, "{address}");
        }
        // A connection that says its network has no end.
        let odd = Own(vec![(ip("93.184.216.34"), 0), (ip("2a02:1210:5678:9a01::5"), 0)]);
        assert!(odd.has(ip("93.184.216.34")) && !odd.has(ip("93.184.216.35")) && !odd.has(ip("2a02:1210::1")));
    }

    #[test]
    fn no_address_of_this_computer_is_outside() {
        let own = own().expect("the system tells its addresses");
        assert!(own.0.contains(&("127.0.0.1".parse().unwrap(), 8)), "{own:?}");
        for (ip, _) in own.0 {
            assert!(!is_outside(ip), "{ip}");
        }
        assert!(is_outside("1.1.1.1".parse().unwrap()));
    }
}
