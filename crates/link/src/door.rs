//! Where a computer that helps is called. Only the user's own network gets to it, and only who was let in once gets through.

use crate::greet::receive;
use crate::key::{Identity, Key};
use crate::line::Line;
use crate::{Trouble, is_near};
use std::fmt;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

/// So many may be greeting at the same time. A computer that wants to keep this one busy gets no further than that.
const GREETING: usize = 32;

/// The code that lets the next computer in.
#[derive(Debug, Clone)]
pub struct Code {
    pub text: String,
    /// It was tried too often.
    pub lost: bool,
}

/// Knows who may come in. The door asks it, and tells it what happened.
pub trait Keeper: Send + Sync + 'static {
    fn knows(&self, key: &Key) -> bool;
    /// The code that is open now.
    fn code(&self) -> Option<Code>;
    /// Somebody came with another one.
    fn wrong(&self);
    /// Somebody had the right one. Returns what this computer is called, or nothing if the code does not count any more.
    fn paired(&self, code: &str, key: Key, name: &str) -> Option<String>;
}

/// Who is at the other end of a line, and what they said first.
#[derive(Clone)]
pub struct Caller {
    pub key: Key,
    pub first: Vec<u8>,
}

/// What was said first is a secret.
impl fmt::Debug for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.key.fmt(f)
    }
}

pub struct Door {
    lines: mpsc::Receiver<(Line, Caller)>,
    pub port: u16,
}

impl Door {
    /// Open until `stop`, and every line that came through it ends then too. Port 0 takes any that is free.
    pub async fn open(
        from: Ipv4Addr,
        port: u16,
        me: Arc<Identity>,
        keeper: Arc<dyn Keeper>,
        stop: CancellationToken,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((from, port)).await?;
        let port = listener.local_addr()?.port();
        let (out, lines) = mpsc::channel(8);
        tokio::spawn(async move {
            tokio::select! {
                () = accept(listener, me, keeper, out, &stop) => {}
                () = stop.cancelled() => {}
            }
        });
        Ok(Self { lines, port })
    }

    /// The next one who was let in. Nothing: the door is closed.
    pub async fn next(&mut self) -> Option<(Line, Caller)> {
        self.lines.recv().await
    }
}

async fn accept(
    listener: TcpListener,
    me: Arc<Identity>,
    keeper: Arc<dyn Keeper>,
    out: mpsc::Sender<(Line, Caller)>,
    stop: &CancellationToken,
) {
    let places = Arc::new(Semaphore::new(GREETING));
    loop {
        let (tcp, from) = match listener.accept().await {
            Ok(one) => one,
            Err(e) => {
                tracing::debug!("a call was lost: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        if !is_near(from.ip()) {
            continue;
        }
        let Ok(place) = places.clone().try_acquire_owned() else { continue };
        let (me, keeper, out, stop) = (me.clone(), keeper.clone(), out.clone(), stop.clone());
        tokio::spawn(async move {
            let _place = place;
            match receive(tcp, &me, &*keeper).await {
                Ok(Some((line, key, first))) => {
                    let _ = out.send((line.until(stop), Caller { key, first })).await;
                }
                Ok(None) => {}
                Err(why) => said_no(from, &why),
            }
        });
    }
}

fn said_no(to: SocketAddr, why: &Trouble) {
    tracing::debug!("{to} was not let in: {why}");
}
