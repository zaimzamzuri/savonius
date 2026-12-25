//! A computer that helps, as if it were a program on this one: whoever connects to an address here comes out over there.
//! So everything that speaks HTTP can go on speaking HTTP, and only this file knows that there is a line in between.
//!
//! Other programs on this computer can connect to that address as well. What opens the other side is therefore not the
//! line alone but the secret that is said in it first: every request has to bring it again.

use crate::Trouble;
use crate::greet::call;
use crate::key::{Identity, Key};
use std::io;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::{CancellationToken, DropGuard};

/// Open as long as it is held.
pub struct Tunnel {
    pub port: u16,
    way: Arc<Way>,
    _open: DropGuard,
}

struct Way {
    me: Arc<Identity>,
    other: Key,
    first: Vec<u8>,
    /// Where the other one was last. Its address may change.
    at: Mutex<String>,
    trouble: Mutex<Option<Trouble>>,
    /// Ends what goes through it now.
    cut: Mutex<CancellationToken>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tunnel {
    pub async fn open(at: &str, me: Arc<Identity>, other: Key, first: Vec<u8>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let stop = CancellationToken::new();
        let cut = Mutex::new(stop.child_token());
        let way = Arc::new(Way { me, other, first, at: Mutex::new(at.into()), trouble: Mutex::default(), cut });
        tokio::spawn(accept(listener, way.clone(), stop.clone()));
        Ok(Self { port, way, _open: stop.drop_guard() })
    }

    /// The other one is somewhere else now. What is under way stays as it is.
    pub fn moved(&self, at: &str) {
        *lock(&self.way.at) = at.into();
    }

    /// Ends every line there is. The other one may be gone without a word, and whoever still waits for it has to know.
    pub fn cut(&self) {
        let mut now = lock(&self.way.cut);
        now.cancel();
        *now = CancellationToken::new();
    }

    /// Why the last try to make a line failed, or nothing if it did not.
    pub fn trouble(&self) -> Option<Trouble> {
        lock(&self.way.trouble).clone()
    }
}

async fn accept(listener: TcpListener, way: Arc<Way>, stop: CancellationToken) {
    loop {
        let tcp = tokio::select! {
            one = listener.accept() => one,
            () = stop.cancelled() => return,
        };
        let Ok((mut tcp, _)) = tcp else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (way, stop, cut) = (way.clone(), stop.clone(), lock(&way.cut).clone());
        tokio::spawn(async move {
            let whole = tokio::select! {
                whole = pass_on(&mut tcp, &way) => whole,
                () = stop.cancelled() => false,
                () = cut.cancelled() => false,
            };
            if !whole {
                // Whoever reads has to see that this was not the end.
                let _ = socket2::SockRef::from(&tcp).set_linger(Some(Duration::ZERO));
            }
        });
    }
}

/// False: it broke, or there was no line at all.
async fn pass_on(tcp: &mut TcpStream, way: &Way) -> bool {
    let at = lock(&way.at).clone();
    let _ = tcp.set_nodelay(true);
    let line = call(&at, &way.me, &way.other, &way.first).await;
    *lock(&way.trouble) = line.as_ref().err().cloned();
    let result = match line {
        Ok(mut line) => copy_bidirectional(tcp, &mut line).await.map_err(|e| Trouble::Broken(e.to_string())),
        Err(why) => Err(why),
    };
    if let Err(why) = &result {
        tracing::debug!("the line to {at}: {why}");
    }
    result.is_ok()
}
