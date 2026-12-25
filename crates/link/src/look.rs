//! Finding the user's other computers without typing an address.
//!
//! One calls into the network, "who helps?", and those that do say what they are called. None of that is proven, and it does
//! not have to be: a name is there to be chosen from a list. Who really is there shows when a line is made.

use crate::{PORT, is_near, tidy};
use if_addrs::{IfAddr, get_if_addrs};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout_at};
use tokio_util::sync::CancellationToken;

const QUESTION: &[u8; 5] = b"pcs1?";
const ANSWER: &[u8; 5] = b"pcs1!";
/// A question is at least as long as its answer. So nobody can use this computer to send somebody else more than they
/// send themselves.
const SIZE: usize = 512;
/// The question has a number, and an answer to another question does not count.
const NUMBER: usize = 8;
/// More networks than this no computer at home has, not even with virtual ones.
const NETWORKS: usize = 16;

/// What a computer that helps says about itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sign {
    pub name: String,
    pub port: u16,
    /// See `Key::mark`.
    pub mark: String,
    /// It shows a code right now, so it can be paired.
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub at: SocketAddr,
    pub mark: String,
    pub open: bool,
}

/// Answers whoever asks, until `stop`.
pub async fn answer(
    from: Ipv4Addr,
    port: u16,
    sign: Arc<dyn Fn() -> Sign + Send + Sync>,
    stop: CancellationToken,
) -> io::Result<u16> {
    let socket = UdpSocket::bind((from, port)).await?;
    let port = socket.local_addr()?.port();
    tokio::spawn(async move {
        tokio::select! {
            () = keep_answering(&socket, &*sign) => {}
            () = stop.cancelled() => {}
        }
    });
    Ok(port)
}

async fn keep_answering(socket: &UdpSocket, sign: &(dyn Fn() -> Sign + Send + Sync)) {
    let mut question = [0; SIZE];
    loop {
        // Windows reports here that an earlier answer reached nobody. That is no reason to stop.
        let Ok((size, from)) = socket.recv_from(&mut question).await else {
            sleep(Duration::from_millis(50)).await;
            continue;
        };
        if size < SIZE || !question.starts_with(QUESTION) || !is_near(from.ip()) {
            continue;
        }
        let number = &question[QUESTION.len()..QUESTION.len() + NUMBER];
        let Ok(inside) = serde_json::to_vec(&sign()) else { continue };
        let answer = [ANSWER, number, &inside].concat();
        if answer.len() <= SIZE {
            let _ = socket.send_to(&answer, from).await;
        }
    }
}

/// Where to call: from each address of this computer into the network that belongs to it.
fn everywhere(port: u16) -> Vec<(Ipv4Addr, SocketAddr)> {
    let all = get_if_addrs().unwrap_or_default().into_iter().filter_map(|i| match i.addr {
        // A tunnel to a single computer has nobody else in it.
        IfAddr::V4(a) if !a.ip.is_loopback() && a.prefixlen < 31 => Some((a.ip, a.broadcast?)),
        _ => None,
    });
    all.filter(|(ip, _)| is_near((*ip).into())).take(NETWORKS).map(|(ip, all)| (ip, (all, port).into())).collect()
}

/// Where the user's other computers can reach this one. First the address in the network that leads to the internet.
pub fn addresses() -> Vec<Ipv4Addr> {
    // Nothing is sent by this. The system only finds out which way a message would take.
    let usual = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|s| {
        s.connect((Ipv4Addr::new(192, 0, 2, 1), PORT))?;
        s.local_addr()
    });
    let usual = usual.ok().map(|at| at.ip());
    let all = get_if_addrs().unwrap_or_default().into_iter().filter_map(|i| match i.addr {
        IfAddr::V4(a) if !a.ip.is_loopback() && !a.ip.is_link_local() && is_near(a.ip.into()) => Some(a.ip),
        _ => None,
    });
    let mut all: Vec<Ipv4Addr> = all.collect();
    all.sort_by_key(|ip| usual != Some((*ip).into()));
    all
}

/// Everybody who answers within `wait`, each once. `places` is for tests; nothing means the whole network.
pub async fn look(places: Option<Vec<(Ipv4Addr, SocketAddr)>>, wait: Duration) -> Vec<Found> {
    let until = Instant::now() + wait;
    let mut asked = JoinSet::new();
    for (from, to) in places.unwrap_or_else(|| everywhere(PORT)) {
        asked.spawn(async move { ask(from, to, until).await.unwrap_or_default() });
    }
    let mut found: HashMap<String, Found> = HashMap::new();
    while let Some(some) = asked.join_next().await {
        for one in some.unwrap_or_default() {
            found.entry(one.mark.clone()).or_insert(one);
        }
    }
    let mut found: Vec<Found> = found.into_values().collect();
    found.sort_by(|a, b| a.name.cmp(&b.name).then(a.mark.cmp(&b.mark)));
    found
}

async fn ask(from: Ipv4Addr, to: SocketAddr, until: Instant) -> io::Result<Vec<Found>> {
    let socket = UdpSocket::bind((from, 0)).await?;
    socket.set_broadcast(true)?;
    let mut question = vec![0; SIZE];
    question[..QUESTION.len()].copy_from_slice(QUESTION);
    let number = domain::ids::new_secret("").into_bytes()[..NUMBER].to_vec();
    question[QUESTION.len()..QUESTION.len() + NUMBER].copy_from_slice(&number);
    let expected = [ANSWER, &number[..]].concat();
    let mut found = Vec::new();
    let mut answer = [0; SIZE];
    let mut again = Instant::now();
    loop {
        // Messages of this kind may get lost, above all over a wireless network. So it is asked more than once.
        if Instant::now() >= again {
            let _ = socket.send_to(&question, to).await;
            again = Instant::now() + Duration::from_millis(300);
        }
        let (size, from) = match timeout_at(until.min(again), socket.recv_from(&mut answer)).await {
            Ok(Ok(one)) => one,
            Ok(Err(_)) => {
                sleep(Duration::from_millis(50)).await;
                (0, to)
            }
            Err(_) => (0, to),
        };
        if Instant::now() >= until {
            return Ok(found);
        }
        let Some(inside) = answer[..size].strip_prefix(&expected[..]).filter(|_| is_near(from.ip())) else { continue };
        if let Ok(sign) = serde_json::from_slice::<Sign>(inside) {
            let one = Found {
                name: tidy(&sign.name),
                at: SocketAddr::new(from.ip(), sign.port),
                mark: tidy(&sign.mark),
                open: sign.open,
            };
            if !found.contains(&one) {
                found.push(one);
            }
        }
    }
}
