//! The line itself: bytes go in on one side and come out on the other, encrypted on the way.
//!
//! On the wire it is one message after the other, each with its length in front. An empty one is the end. Without it the
//! line was cut, and whoever reads gets an error and not the impression that this was all.

use snow::TransportState;
use socket2::{SockRef, TcpKeepalive};
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

/// The longest message of the protocol, and what each of them has besides its content.
const LONGEST: usize = 65_535;
const TAG: usize = 16;
/// So much goes into one message. A piece of this size is encrypted in a moment, and few bytes are lost to the lengths.
const PIECE: usize = 32 * 1024;

pub struct Line {
    tcp: TcpStream,
    noise: TransportState,
    /// The message that is coming in, with its length in front.
    coming: Vec<u8>,
    have: usize,
    /// What came out of the last one, and how much of it was taken.
    open: Vec<u8>,
    taken: usize,
    ended: bool,
    /// The message that is going out.
    going: Vec<u8>,
    gone: usize,
    said_end: bool,
    /// Ready when the door is closed through which it came.
    over: Option<Pin<Box<WaitForCancellationFutureOwned>>>,
}

fn broken(why: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

impl Line {
    pub(crate) fn new(tcp: TcpStream, noise: TransportState) -> Self {
        // A computer that is switched off says nothing. The system asks now and then whether the other one is still there.
        let ask = TcpKeepalive::new().with_time(Duration::from_secs(20)).with_interval(Duration::from_secs(5));
        let _ = SockRef::from(&tcp).set_tcp_keepalive(&ask);
        Self {
            tcp,
            noise,
            coming: vec![0; 2 + LONGEST],
            have: 0,
            open: Vec::new(),
            taken: 0,
            ended: false,
            going: Vec::new(),
            gone: 0,
            said_end: false,
            over: None,
        }
    }

    /// It ends at the latest with this.
    pub(crate) fn until(self, stop: CancellationToken) -> Self {
        Self { over: Some(Box::pin(stop.cancelled_owned())), ..self }
    }

    fn check(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        let over = self.over.as_mut().is_some_and(|over| over.as_mut().poll(cx).is_ready());
        if over { Err(io::ErrorKind::ConnectionAborted.into()) } else { Ok(()) }
    }

    fn seal(&mut self, piece: &[u8]) -> io::Result<()> {
        self.going.resize(2 + piece.len() + TAG, 0);
        let size = self.noise.write_message(piece, &mut self.going[2..]).map_err(broken)?;
        self.going[..2].copy_from_slice(&(size as u16).to_be_bytes());
        self.going.truncate(2 + size);
        self.gone = 0;
        Ok(())
    }

    /// Ready when the last message is on its way.
    fn poll_out(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.gone < self.going.len() {
            let n = ready!(Pin::new(&mut self.tcp).poll_write(cx, &self.going[self.gone..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.gone += n;
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncRead for Line {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        me.check(cx)?;
        loop {
            if me.taken < me.open.len() {
                let n = buf.remaining().min(me.open.len() - me.taken);
                buf.put_slice(&me.open[me.taken..me.taken + n]);
                me.taken += n;
                return Poll::Ready(Ok(()));
            }
            if me.ended || buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            let whole = match me.have {
                0 | 1 => 2,
                _ => 2 + usize::from(u16::from_be_bytes([me.coming[0], me.coming[1]])),
            };
            if me.have == whole {
                me.open.resize(whole - 2, 0);
                let size = me.noise.read_message(&me.coming[2..whole], &mut me.open).map_err(broken)?;
                me.open.truncate(size);
                (me.taken, me.have) = (0, 0);
                me.ended = size == 0;
                continue;
            }
            let mut rest = ReadBuf::new(&mut me.coming[me.have..whole]);
            ready!(Pin::new(&mut me.tcp).poll_read(cx, &mut rest))?;
            match rest.filled().len() {
                0 => return Poll::Ready(Err(io::ErrorKind::UnexpectedEof.into())),
                n => me.have += n,
            }
        }
    }
}

impl AsyncWrite for Line {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        let me = self.get_mut();
        me.check(cx)?;
        // Only one message waits here at a time. So whoever writes is as fast as the other side reads.
        ready!(me.poll_out(cx))?;
        if data.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let piece = &data[..data.len().min(PIECE)];
        me.seal(piece)?;
        // As much as goes right now. The rest goes with the next piece, or when somebody wants to be sure.
        if let Poll::Ready(Err(e)) = me.poll_out(cx) {
            return Poll::Ready(Err(e));
        }
        Poll::Ready(Ok(piece.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        ready!(me.poll_out(cx))?;
        Pin::new(&mut me.tcp).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        ready!(me.poll_out(cx))?;
        if !me.said_end {
            me.said_end = true;
            me.seal(&[])?;
            ready!(me.poll_out(cx))?;
        }
        Pin::new(&mut me.tcp).poll_shutdown(cx)
    }
}
