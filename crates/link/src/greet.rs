//! How two computers greet each other. Two ways: once with a code, when they do not know each other yet, and from then on
//! by their keys.
//!
//! A caller first says in the open which version it speaks and what it wants. The answer to that, one letter in front of
//! each message, is in the open as well. Somebody in between could change it, and then there would be no line. More than
//! that nobody can do: both sides mix the greeting into what follows, and one that was changed fits no key.

use crate::door::{Code, Keeper};
use crate::key::{Identity, Key};
use crate::line::Line;
use crate::{PATIENCE, Trouble, tidy};
use serde::{Deserialize, Serialize};
use snow::params::NoiseParams;
use snow::{Builder, HandshakeState};
use std::io;
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, lookup_host};

/// For two that know each other: the caller's key is only seen by the one it is meant for.
pub(crate) const TALK: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
/// For the first time. The code is mixed into the last message, so only who has it can read or write that one.
pub(crate) const PAIR: &str = "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s";

/// "pcs", and the version of all this.
const HELLO: [u8; 4] = *b"pcs1";
const TO_TALK: u8 = b't';
const TO_PAIR: u8 = b'p';

const GO_ON: u8 = b'+';
/// What is in the messages of a greeting is short.
const MOST: usize = 1_024;

/// The letter a no is told with.
fn letter(no: &Trouble) -> u8 {
    match no {
        Trouble::OtherVersion => b'v',
        Trouble::Other => b'o',
        Trouble::Stranger => b's',
        Trouble::NoCode => b'n',
        Trouble::WrongCode => b'w',
        Trouble::TooOften => b'x',
        _ => b'?',
    }
}

fn meaning(letter: u8) -> Trouble {
    match letter {
        b'v' => Trouble::OtherVersion,
        b'o' => Trouble::Other,
        b's' => Trouble::Stranger,
        b'n' => Trouble::NoCode,
        b'w' => Trouble::WrongCode,
        b'x' => Trouble::TooOften,
        _ => Trouble::NotOurs,
    }
}

pub(crate) fn pattern(name: &str) -> NoiseParams {
    name.parse().expect("the pattern is written correctly")
}

fn cut(e: io::Error) -> Trouble {
    match e.kind() {
        // It takes the call and says nothing: a program that means something else by this port.
        io::ErrorKind::UnexpectedEof => Trouble::NotOurs,
        _ => Trouble::Broken(e.to_string()),
    }
}
fn unreadable(e: snow::Error) -> Trouble {
    Trouble::Broken(e.to_string())
}

async fn send(tcp: &mut TcpStream, first: &[u8], message: &[u8]) -> Result<(), Trouble> {
    let mut out = first.to_vec();
    out.extend((message.len() as u16).to_be_bytes());
    out.extend(message);
    tcp.write_all(&out).await.map_err(cut)
}

async fn take(tcp: &mut TcpStream) -> Result<Vec<u8>, Trouble> {
    let size = usize::from(tcp.read_u16().await.map_err(cut)?);
    if size > MOST {
        return Err(Trouble::NotOurs);
    }
    let mut out = vec![0; size];
    tcp.read_exact(&mut out).await.map_err(cut)?;
    Ok(out)
}

/// The answer of the other side: its next message, or why there is none.
async fn answer(tcp: &mut TcpStream) -> Result<Vec<u8>, Trouble> {
    match tcp.read_u8().await.map_err(cut)? {
        GO_ON => take(tcp).await,
        no => Err(meaning(no)),
    }
}

fn write(noise: &mut HandshakeState, inside: &[u8]) -> Result<Vec<u8>, Trouble> {
    let mut out = vec![0; MOST];
    let size = noise.write_message(inside, &mut out).map_err(unreadable)?;
    out.truncate(size);
    Ok(out)
}
fn read(noise: &mut HandshakeState, message: &[u8]) -> Result<Vec<u8>, snow::Error> {
    let mut out = vec![0; MOST];
    let size = noise.read_message(message, &mut out)?;
    out.truncate(size);
    Ok(out)
}

/// The code as the key that both mix in. How it was typed does not matter, and letters that look like a digit are one.
pub(crate) fn mixed(code: &str) -> [u8; 32] {
    let typed = code.chars().filter(char::is_ascii_alphanumeric).map(|c| match c.to_ascii_lowercase() {
        'o' => b'0',
        'i' | 'l' => b'1',
        c => c as u8,
    });
    let mut out = [0; 32];
    out.iter_mut().zip(typed).for_each(|(to, from)| *to = from);
    out
}

/// "192.168.1.20", "bedroom-pc" or either of them with a port.
fn place(at: &str) -> String {
    let at = at.trim();
    if at.contains(':') { at.to_string() } else { format!("{at}:{}", crate::PORT) }
}

/// Every place it could be. Only the older kind of address: that is where the other one listens.
async fn connect(at: &str) -> Result<TcpStream, Trouble> {
    let nobody = |e: io::Error| Trouble::Nobody(e.to_string());
    let all: Vec<SocketAddr> = lookup_host(place(at)).await.map_err(nobody)?.filter(SocketAddr::is_ipv4).collect();
    if let Some(far) = all.iter().find(|a| !crate::is_near(a.ip())) {
        return Err(Trouble::Nobody(format!("{} is on the internet and not in your network", far.ip())));
    }
    let tcp = TcpStream::connect(all.as_slice()).await.map_err(nobody)?;
    // Each word of an answer goes out at once.
    tcp.set_nodelay(true).map_err(nobody)?;
    Ok(tcp)
}

async fn in_time<T>(work: impl Future<Output = Result<T, Trouble>>) -> Result<T, Trouble> {
    let late = Err(Trouble::Nobody("it takes too long".into()));
    tokio::time::timeout(PATIENCE, work).await.unwrap_or(late)
}

/// Calls a computer that this one knows. `first`: what it hears before anything else, and only it.
pub async fn call(at: &str, me: &Identity, other: &Key, first: &[u8]) -> Result<Line, Trouble> {
    in_time(async {
        let mut tcp = connect(at).await?;
        let hello = [&HELLO[..], &[TO_TALK]].concat();
        let noise =
            Builder::new(pattern(TALK)).local_private_key(&me.secret).and_then(|b| b.remote_public_key(&other.0));
        let mut noise =
            noise.and_then(|b| b.prologue(&hello)).and_then(Builder::build_initiator).map_err(unreadable)?;
        let message = write(&mut noise, &[])?;
        send(&mut tcp, &hello, &message).await?;
        let message = answer(&mut tcp).await?;
        read(&mut noise, &message).map_err(unreadable)?;
        let mut line = Line::new(tcp, noise.into_transport_mode().map_err(unreadable)?);
        // The other side only believes that this is not an old call played again when it can read something new.
        line.write_u16(first.len() as u16).await.map_err(cut)?;
        line.write_all(first).await.map_err(cut)?;
        line.flush().await.map_err(cut)?;
        Ok(line)
    })
    .await
}

/// What the two tell each other when the code was right.
#[derive(Serialize, Deserialize)]
struct Name {
    name: String,
}
fn name_in(bytes: &[u8]) -> String {
    serde_json::from_slice(bytes).map_or_else(|_| String::new(), |n: Name| tidy(&n.name))
}
fn named(name: &str) -> Vec<u8> {
    serde_json::to_vec(&Name { name: tidy(name) }).unwrap_or_default()
}

/// Gets to know a computer that shows a code. Returns its key and what it is called.
pub async fn pair(at: &str, me: &Identity, code: &str, name: &str) -> Result<(Key, String), Trouble> {
    in_time(async {
        let mut tcp = connect(at).await?;
        let hello = [&HELLO[..], &[TO_PAIR]].concat();
        let code = mixed(code);
        let noise = Builder::new(pattern(PAIR)).local_private_key(&me.secret).and_then(|b| b.psk(3, &code));
        let mut noise =
            noise.and_then(|b| b.prologue(&hello)).and_then(Builder::build_initiator).map_err(unreadable)?;
        let message = write(&mut noise, &[])?;
        send(&mut tcp, &hello, &message).await?;
        let message = answer(&mut tcp).await?;
        read(&mut noise, &message).map_err(unreadable)?;
        let key = noise.get_remote_static().and_then(|k| <[u8; 32]>::try_from(k).ok()).map(Key);
        let key = key.ok_or_else(|| Trouble::Broken("no key came".into()))?;
        if key == me.key {
            return Err(Trouble::Ourselves);
        }
        let message = write(&mut noise, &named(name))?;
        send(&mut tcp, &[], &message).await?;
        // Only somebody with the code can have written this. Until it is here nothing is certain.
        let message = answer(&mut tcp).await?;
        let mut noise = noise.into_transport_mode().map_err(unreadable)?;
        let mut inside = vec![0; MOST];
        let size = noise.read_message(&message, &mut inside).map_err(unreadable)?;
        Ok((key, name_in(&inside[..size])))
    })
    .await
}

/// Greets whoever calls. A line comes back when it is somebody who may talk to us, with the first words they said.
pub(crate) async fn receive(
    mut tcp: TcpStream,
    me: &Identity,
    keeper: &dyn Keeper,
) -> Result<Option<(Line, Key, Vec<u8>)>, Trouble> {
    in_time(async {
        tcp.set_nodelay(true).map_err(cut)?;
        let result = greet(&mut tcp, me, keeper).await;
        match result {
            Ok(None) => Ok(None),
            Ok(Some((noise, key))) => {
                let mut line = Line::new(tcp, noise.into_transport_mode().map_err(unreadable)?);
                let size = usize::from(line.read_u16().await.map_err(cut)?);
                if size > MOST {
                    return Err(Trouble::NotOurs);
                }
                let mut first = vec![0; size];
                line.read_exact(&mut first).await.map_err(cut)?;
                Ok(Some((line, key, first)))
            }
            Err(no) => {
                let _ = tcp.write_all(&[letter(&no)]).await;
                let _ = tcp.shutdown().await;
                Err(no)
            }
        }
    })
    .await
}

async fn greet(
    tcp: &mut TcpStream,
    me: &Identity,
    keeper: &dyn Keeper,
) -> Result<Option<(HandshakeState, Key)>, Trouble> {
    let mut hello = [0; 5];
    tcp.read_exact(&mut hello).await.map_err(cut)?;
    if hello[..3] != HELLO[..3] {
        return Err(Trouble::NotOurs);
    }
    if hello[3] != HELLO[3] {
        return Err(Trouble::OtherVersion);
    }
    let first = take(tcp).await?;
    let builder =
        |name: &str| Builder::new(pattern(name)).local_private_key(&me.secret).and_then(|b| b.prologue(&hello));
    match hello[4] {
        TO_TALK => {
            let mut noise = builder(TALK).and_then(Builder::build_responder).map_err(unreadable)?;
            // It cannot be read: it was meant for another computer, one that had this address before.
            read(&mut noise, &first).map_err(|_| Trouble::Other)?;
            let key = noise.get_remote_static().and_then(|k| <[u8; 32]>::try_from(k).ok()).map(Key);
            let key = key.filter(|k| keeper.knows(k)).ok_or(Trouble::Stranger)?;
            let message = write(&mut noise, &[])?;
            send(tcp, &[GO_ON], &message).await?;
            Ok(Some((noise, key)))
        }
        TO_PAIR => {
            let Code { text, lost } = keeper.code().ok_or(Trouble::NoCode)?;
            if lost {
                return Err(Trouble::TooOften);
            }
            let code = mixed(&text);
            let noise = builder(PAIR).and_then(|b| b.psk(3, &code)).and_then(Builder::build_responder);
            let mut noise = noise.map_err(unreadable)?;
            read(&mut noise, &first).map_err(unreadable)?;
            let message = write(&mut noise, &[])?;
            send(tcp, &[GO_ON], &message).await?;
            let last = take(tcp).await?;
            let Ok(inside) = read(&mut noise, &last) else {
                keeper.wrong();
                return Err(Trouble::WrongCode);
            };
            let key = noise.get_remote_static().and_then(|k| <[u8; 32]>::try_from(k).ok()).map(Key);
            let key = key.ok_or_else(|| Trouble::Broken("no key came".into()))?;
            // A code lets in one. Somebody else may have been faster.
            let name = keeper.paired(&text, key, &name_in(&inside)).ok_or(Trouble::NoCode)?;
            let mut noise = noise.into_transport_mode().map_err(unreadable)?;
            let mut out = vec![0; MOST];
            let size = noise.write_message(&named(&name), &mut out).map_err(unreadable)?;
            send(tcp, &[GO_ON], &out[..size]).await?;
            let _ = tcp.shutdown().await;
            Ok(None)
        }
        _ => Err(Trouble::OtherVersion),
    }
}
