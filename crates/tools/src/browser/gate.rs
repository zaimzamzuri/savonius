//! The only way out for a browser: every connection it makes goes through here, by name. The name is looked up here, and
//! only addresses out on the internet are connected, plus hosts the user listed. So a page cannot send the browser to
//! the router or to another program on this computer, whatever its scripts try.
//!
//! It speaks SOCKS 5, because that is nothing but "connect me with this host", whatever is said afterwards.

use super::site::Site;
use crate::network::is_outside;
use crate::web::{is_local, listed};
use reqwest::Url;
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const PATIENCE: Duration = Duration::from_secs(12);
/// More names than any page needs.
const MOST_NAMES: usize = 5_000;

#[derive(Default)]
pub struct Rules {
    /// Nothing gets through before this is set: until then no page was asked for, so it is the browser that wants something.
    pub open: bool,
    /// Hosts the user listed in Settings.
    pub hosts: Vec<String>,
    /// The page that is shown is on this computer or its network. Only such a page reaches others there. The list alone is
    /// not enough, or every page of the internet could use the programs on it.
    pub inside: bool,
    /// The page belongs to the user, who opened it themselves. If it is on this computer, it reaches the other programs here
    /// as in any browser, such as the server behind a page that is being made. The network at home stays closed.
    pub near: bool,
    /// The project whose pages are shown from its folder.
    pub site: Option<Arc<Site>>,
    /// Where each name led at first. It stays that way as long as the browser is open: a name that suddenly leads somewhere
    /// else would let the scripts of a page read what is there as if it were their own site.
    known: HashMap<String, Vec<IpAddr>>,
    /// Why a host could not be reached, in words for the model and the user.
    pub refused: HashMap<String, String>,
    /// Every host that somebody in the browser wanted.
    #[cfg(test)]
    pub asked: std::collections::BTreeSet<String>,
}

impl Rules {
    /// Which host stood in the way of this page, and why: its own, or else the one it led on to.
    pub fn reason(&self, address: &str) -> Option<(String, String)> {
        let host = Url::parse(address).ok().and_then(|u| u.host_str().map(str::to_lowercase)).unwrap_or_default();
        let found = self.refused.get_key_value(&host).or_else(|| self.refused.iter().next());
        found.map(|(host, why)| (host.clone(), why.clone()))
    }
}

pub type Shared = Arc<Mutex<Rules>>;

/// Opens the way out until `end`. Returns the port.
pub async fn open(rules: Shared, end: CancellationToken) -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        loop {
            let guest = tokio::select! {
                _ = end.cancelled() => return,
                guest = listener.accept() => guest,
            };
            let Ok((guest, _)) = guest else { continue };
            let (rules, end) = (rules.clone(), end.clone());
            tokio::spawn(async move {
                tokio::select! {
                    _ = end.cancelled() => {}
                    _ = serve(guest, &rules) => {}
                }
            });
        }
    });
    Ok(port)
}

async fn serve(mut guest: TcpStream, rules: &Shared) -> io::Result<()> {
    let (host, port) = tokio::time::timeout(PATIENCE, wanted(&mut guest)).await??;
    #[cfg(test)]
    rules.lock().unwrap().asked.insert(host.to_lowercase());
    match connect(&host, port, rules).await {
        Ok(mut there) => {
            guest.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            let _ = guest.set_nodelay(true);
            tokio::io::copy_bidirectional(&mut guest, &mut there).await?;
        }
        Err((code, why)) => {
            {
                let mut rules = rules.lock().unwrap_or_else(|e| e.into_inner());
                if rules.refused.len() < 200 {
                    rules.refused.insert(host.to_lowercase(), why);
                }
            }
            guest.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        }
    }
    Ok(())
}

/// Reads which host is asked for.
async fn wanted(guest: &mut TcpStream) -> io::Result<(String, u16)> {
    let wrong = || io::Error::new(io::ErrorKind::InvalidData, "not SOCKS 5");
    if guest.read_u8().await? != 5 {
        return Err(wrong());
    }
    let ways = guest.read_u8().await? as usize;
    let mut offered = vec![0u8; ways];
    guest.read_exact(&mut offered).await?;
    if !offered.contains(&0) {
        guest.write_all(&[5, 0xff]).await?;
        return Err(wrong());
    }
    guest.write_all(&[5, 0]).await?;
    let mut head = [0u8; 4];
    guest.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Err(wrong());
    }
    let host = match head[3] {
        1 => {
            let mut ip = [0u8; 4];
            guest.read_exact(&mut ip).await?;
            Ipv4Addr::from(ip).to_string()
        }
        3 => {
            let mut name = vec![0u8; guest.read_u8().await? as usize];
            guest.read_exact(&mut name).await?;
            String::from_utf8(name).map_err(|_| wrong())?
        }
        4 => {
            let mut ip = [0u8; 16];
            guest.read_exact(&mut ip).await?;
            Ipv6Addr::from(ip).to_string()
        }
        _ => return Err(wrong()),
    };
    let port = guest.read_u16().await?;
    // 1: connect. Nothing else is done here.
    if head[1] != 1 {
        guest.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(wrong());
    }
    Ok((host, port))
}

/// Names that lead to a test's own server, as if it were out on the internet.
#[cfg(test)]
pub static STAND_INS: Mutex<std::collections::BTreeMap<String, std::net::SocketAddr>> =
    Mutex::new(std::collections::BTreeMap::new());

/// What a connection leads to: another program, or the folder of the project.
trait Way: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Way for T {}

async fn connect(host: &str, port: u16, rules: &Shared) -> Result<Box<dyn Way>, (u8, String)> {
    let bare = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_lowercase();
    let bare = bare.as_str();
    let shown = if bare.contains(':') { format!("[{bare}]") } else { bare.to_string() };
    let url = Url::parse(&format!("http://{shown}:{port}/")).map_err(|_| (2, format!("\"{host}\" is not a host.")))?;
    let inside = is_local(&url);
    let (first, on_list) = {
        let rules = rules.lock().unwrap_or_else(|e| e.into_inner());
        if !rules.open {
            return Err((2, format!("No page asked for \"{shown}\".")));
        }
        let on_list = listed(&url, &rules.hosts);
        let site = rules.site.as_ref().filter(|s| port == 80 && s.has(bare));
        if inside && !on_list && !rules.near && site.is_none() {
            return Err((
                2,
                format!(
                    "\"{shown}:{port}\" is on this computer or its network. The user can allow it by adding it to the list of hosts in Settings."
                ),
            ));
        }
        if inside && !rules.inside {
            let why = "is on this computer or its network. Only a page that is there itself can reach it.";
            return Err((2, format!("\"{shown}:{port}\" {why}")));
        }
        if let Some(site) = site {
            return Ok(Box::new(site.connect()));
        }
        let first = rules.known.get(bare).cloned();
        if first.is_none() && rules.known.len() >= MOST_NAMES {
            return Err((2, format!("\"{shown}\" is one name too many for one page.")));
        }
        (first, on_list)
    };
    #[cfg(test)]
    let stand_in = STAND_INS.lock().unwrap().get(bare).copied();
    #[cfg(test)]
    if let Some(there) = stand_in {
        let there = TcpStream::connect(there).await.map_err(|e| (5, e.to_string()))?;
        return Ok(Box::new(there));
    }
    let found: Vec<IpAddr> = match first {
        Some(first) => first,
        // The end of these names is there for names that lead nowhere.
        None if bare.ends_with(".invalid") => return Err((4, format!("There is no address for \"{shown}\"."))),
        None => match tokio::time::timeout(PATIENCE, tokio::net::lookup_host((bare, port))).await {
            Ok(Ok(all)) => all.map(|a| a.ip()).collect(),
            _ => return Err((4, format!("There is no address for \"{shown}\"."))),
        },
    };
    let may = |ip: &IpAddr| if inside { on_list || ip.to_canonical().is_loopback() } else { is_outside(*ip) };
    let allowed: Vec<IpAddr> = found.into_iter().filter(may).collect();
    if allowed.is_empty() && inside {
        let why =
            "is another computer in this network. The user can allow it by adding it to the list of hosts in Settings.";
        return Err((2, format!("\"{shown}:{port}\" {why}")));
    }
    if allowed.is_empty() {
        return Err((
            2,
            format!("\"{shown}\" leads to this computer or its network, although its name does not say so."),
        ));
    }
    // Side by side with a short lead, because Windows takes two seconds to notice that nobody listens on this computer.
    let mut tries = JoinSet::new();
    for (n, ip) in allowed.iter().copied().take(4).enumerate() {
        tries.spawn(async move {
            tokio::time::sleep(Duration::from_millis(100 * n as u64)).await;
            let slow = |_| Err(io::Error::other("it does not answer"));
            tokio::time::timeout(PATIENCE, TcpStream::connect((ip, port))).await.unwrap_or_else(slow)
        });
    }
    let mut why = String::new();
    while let Some(done) = tries.join_next().await {
        match done {
            Ok(Ok(there)) => {
                let mut rules = rules.lock().unwrap_or_else(|e| e.into_inner());
                rules.known.entry(bare.to_string()).or_insert(allowed);
                let _ = there.set_nodelay(true);
                return Ok(Box::new(there));
            }
            Ok(Err(e)) => why = e.to_string(),
            Err(e) => why = e.to_string(),
        }
    }
    Err((5, format!("\"{shown}:{port}\" cannot be reached: {why}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn ask(gate: u16, host: &str, port: u16) -> (u8, TcpStream) {
        let mut s = TcpStream::connect(("127.0.0.1", gate)).await.unwrap();
        s.write_all(&[5, 1, 0]).await.unwrap();
        let mut hello = [0u8; 2];
        s.read_exact(&mut hello).await.unwrap();
        assert_eq!(hello, [5, 0]);
        let mut order = vec![5, 1, 0, 3, host.len() as u8];
        order.extend_from_slice(host.as_bytes());
        order.extend_from_slice(&port.to_be_bytes());
        s.write_all(&order).await.unwrap();
        let mut reply = [0u8; 10];
        s.read_exact(&mut reply).await.unwrap();
        (reply[1], s)
    }

    #[test]
    fn a_page_is_missing_because_of_its_own_host() {
        let mut rules = Rules::default();
        assert_eq!(rules.reason("http://localhost:3000/a"), None);
        for n in 0..20 {
            rules.refused.insert(format!("{n}.example.com"), "not this one".into());
        }
        rules.refused.insert("localhost".into(), "Nobody is there.".into());
        let both = |host: &str, why: &str| Some((host.to_string(), why.to_string()));
        assert_eq!(rules.reason("http://LocalHost:3000/a"), both("localhost", "Nobody is there."));
        // It led on to one of the others, and nothing says to which.
        let (host, why) = rules.reason("https://leads.on/").unwrap();
        assert_eq!(rules.refused.get(&host), Some(&why));
    }

    #[tokio::test]
    async fn only_what_everybody_can_reach_or_the_user_listed() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = server.accept().await {
                let _ = s.write_all(b"hello").await;
            }
        });
        let rules = Shared::default();
        let end = CancellationToken::new();
        let gate = open(rules.clone(), end.clone()).await.unwrap();
        // Not even the internet, as long as nobody has asked for a page.
        assert_eq!(ask(gate, "1.1.1.1", 443).await.0, 2);
        rules.lock().unwrap().open = true;
        for host in ["127.0.0.1", "localhost", "[::1]", "::1", "10.0.0.1", "169.254.169.254", "router", "2130706433"] {
            assert_eq!(ask(gate, host, port).await.0, 2, "{host}");
        }
        let said = rules.lock().unwrap().refused["127.0.0.1"].clone();
        assert!(said.contains("adding it to the list"), "{said}");
        // On the list, but the page that is open comes from the internet.
        rules.lock().unwrap().hosts = vec![format!("127.0.0.1:{port}")];
        assert_eq!(ask(gate, "127.0.0.1", port).await.0, 2);
        let said = rules.lock().unwrap().refused["127.0.0.1"].clone();
        assert!(said.contains("Only a page that is there itself"), "{said}");
        rules.lock().unwrap().inside = true;
        let (code, mut there) = ask(gate, "127.0.0.1", port).await;
        let mut words = [0u8; 5];
        there.read_exact(&mut words).await.unwrap();
        assert_eq!((code, &words), (0, b"hello"));
        // Listed with its port, so no other port of the same host.
        assert_eq!(ask(gate, "127.0.0.1", port.wrapping_add(1)).await.0, 2);
        // A browser that thinks this is a web server learns nothing.
        let mut other = TcpStream::connect(("127.0.0.1", gate)).await.unwrap();
        other.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
        let mut nothing = Vec::new();
        let _ = other.read_to_end(&mut nothing).await;
        assert!(nothing.is_empty());
        end.cancel();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(TcpStream::connect(("127.0.0.1", gate)).await.is_err());
    }

    #[tokio::test]
    async fn a_name_keeps_the_addresses_it_had_at_first() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move { while server.accept().await.is_ok() {} });
        let hosts = vec!["localhost".to_string(), "moved.localhost".to_string()];
        let rules = Shared::default();
        *rules.lock().unwrap() = Rules { open: true, inside: true, hosts, ..Default::default() };
        let end = CancellationToken::new();
        let _guard = end.clone().drop_guard();
        let gate = open(rules.clone(), end).await.unwrap();
        assert_eq!(ask(gate, "LocalHost.", port).await.0, 0);
        let first = rules.lock().unwrap().known["localhost"].clone();
        assert!(first.contains(&IpAddr::from([127, 0, 0, 1])), "{first:?}");
        // Nobody would find this name. It is not looked up again, so it still leads where it did.
        rules.lock().unwrap().known.insert("moved.localhost".into(), vec![IpAddr::from([127, 0, 0, 1])]);
        assert_eq!(ask(gate, "moved.localhost", port).await.0, 0);
        // And what was fine at first is looked at again, because this computer can be in another network by now.
        rules.lock().unwrap().known.insert("moved.example".into(), vec![IpAddr::from([127, 0, 0, 1])]);
        assert_eq!(ask(gate, "moved.example", port).await.0, 2);
        assert_eq!(ask(gate, "nobody.invalid", port).await.0, 4);
    }

    #[tokio::test]
    async fn a_page_of_the_user_reaches_the_programs_here_and_the_folder_of_the_project() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move { while server.accept().await.is_ok() {} });
        let f = crate::testkit::Folder::new(&[("index.html", "Hello")]);
        let site = Arc::new(Site::new(f.workspace.clone(), "shop"));
        let rules = Shared::default();
        *rules.lock().unwrap() = Rules { open: true, inside: true, near: true, site: Some(site), ..Default::default() };
        let end = CancellationToken::new();
        let _guard = end.clone().drop_guard();
        let gate = open(rules.clone(), end).await.unwrap();
        // Nothing is on the list.
        assert_eq!(ask(gate, "127.0.0.1", port).await.0, 0);
        for host in ["10.0.0.1", "192.168.1.1", "169.254.169.254"] {
            assert_eq!(ask(gate, host, port).await.0, 2, "{host}");
        }
        let (code, mut there) = ask(gate, "shop.localhost", 80).await;
        assert_eq!(code, 0);
        there.write_all(b"GET / HTTP/1.1\r\nhost: shop.localhost\r\nconnection: close\r\n\r\n").await.unwrap();
        let mut text = String::new();
        there.read_to_string(&mut text).await.unwrap();
        assert!(text.starts_with("HTTP/1.1 200") && text.ends_with("Hello"), "{text}");
        // A page of the internet gets to neither of them.
        rules.lock().unwrap().inside = false;
        assert_eq!(ask(gate, "127.0.0.1", port).await.0, 2);
        assert_eq!(ask(gate, "shop.localhost", 80).await.0, 2);
    }

    /// With IPv6 this computer has addresses like any server on the internet, and its own programs listen there as well.
    #[tokio::test]
    async fn the_own_public_addresses_are_not_the_internet() {
        let Ok(server) = TcpListener::bind("[::]:0").await else { return };
        let port = server.local_addr().unwrap().port();
        let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = reached.clone();
        tokio::spawn(async move {
            while server.accept().await.is_ok() {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        let rules = Shared::default();
        *rules.lock().unwrap() = Rules { open: true, inside: true, ..Default::default() };
        let end = CancellationToken::new();
        let _guard = end.clone().drop_guard();
        let gate = open(rules.clone(), end).await.unwrap();
        for ip in crate::network::own_addresses() {
            assert_eq!(ask(gate, &ip.to_string(), port).await.0, 2, "{ip}");
        }
        assert_eq!(reached.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
}
