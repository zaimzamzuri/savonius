use super::*;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream, UdpSocket};
use tokio::time::timeout;
use tokio_util::sync::{CancellationToken, DropGuard};

const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;
const CODE: &str = "7k3m-xw9q-hd2t";

/// Who may come in, as the app would keep it.
#[derive(Default)]
struct Book {
    known: Mutex<Vec<(Key, String)>>,
    code: Mutex<Option<String>>,
    wrong: AtomicU32,
}
impl Keeper for Book {
    fn knows(&self, key: &Key) -> bool {
        self.known.lock().unwrap().iter().any(|(k, _)| k == key)
    }
    fn code(&self) -> Option<Code> {
        let lost = self.wrong.load(Ordering::SeqCst) >= 5;
        self.code.lock().unwrap().clone().map(|text| Code { text, lost })
    }
    fn wrong(&self) {
        self.wrong.fetch_add(1, Ordering::SeqCst);
    }
    fn paired(&self, code: &str, key: Key, name: &str) -> Option<String> {
        self.code.lock().unwrap().take_if(|c| c == code)?;
        self.known.lock().unwrap().push((key, name.into()));
        Some("BEDROOM-PC".into())
    }
}

/// A computer that helps.
struct Helper {
    me: Arc<Identity>,
    book: Arc<Book>,
    door: Door,
    at: String,
    _open: DropGuard,
}
async fn helper() -> Helper {
    let (me, book, stop) = (Arc::new(Identity::new().unwrap()), Arc::new(Book::default()), CancellationToken::new());
    let door = Door::open(HERE, 0, me.clone(), book.clone(), stop.clone()).await.unwrap();
    let at = format!("127.0.0.1:{}", door.port);
    Helper { me, book, door, at, _open: stop.drop_guard() }
}
impl Helper {
    fn shows(&self, code: &str) {
        *self.book.code.lock().unwrap() = Some(code.into());
    }
    fn lets_in(&self, who: &Identity) {
        self.book.known.lock().unwrap().push((who.key, "MAIN".into()));
    }
    async fn nobody_came(&mut self) -> bool {
        timeout(Duration::from_millis(200), self.door.next()).await.is_err()
    }
}

/// Everything that is written into a line comes back out of it.
async fn echo(mut line: Line) {
    let mut some = vec![0; 100_000];
    while let Ok(n) = line.read(&mut some).await {
        if n == 0 {
            let _ = line.shutdown().await;
            return;
        }
        line.write_all(&some[..n]).await.unwrap();
        line.flush().await.unwrap();
    }
}

/// Stands between two computers. `change` sees what the caller sends, and where each piece begins.
async fn between(
    to: String,
    change: impl Fn(usize, &mut Vec<u8>) -> bool + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<u8>>>) {
    let listener = TcpListener::bind((HERE, 0)).await.unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let all = seen.clone();
    tokio::spawn(async move {
        while let Ok((near, _)) = listener.accept().await {
            let far = TcpStream::connect(&to).await.unwrap();
            let ((mut from_near, mut to_near), (mut from_far, mut to_far)) = (near.into_split(), far.into_split());
            let (mut so_far, mut some) = (0, vec![0; 100_000]);
            let back = tokio::spawn(async move { tokio::io::copy(&mut from_far, &mut to_near).await });
            while let Ok(n @ 1..) = from_near.read(&mut some).await {
                let mut piece = some[..n].to_vec();
                all.lock().unwrap().extend(&piece);
                if !change(so_far, &mut piece) {
                    break;
                }
                so_far += n;
                to_far.write_all(&piece).await.unwrap();
            }
            back.abort();
        }
    });
    (at, seen)
}

#[tokio::test]
async fn two_computers_get_to_know_each_other_once_and_talk_from_then_on() {
    let mut helper = helper().await;
    let main = Identity::new().unwrap();
    assert_eq!(pair(&helper.at, &main, CODE, "MAIN").await.unwrap_err(), Trouble::NoCode, "it shows none");
    assert_eq!(call(&helper.at, &main, &helper.me.key, b"").await.err(), Some(Trouble::Stranger));

    helper.shows(CODE);
    // It may be typed in any way.
    let (key, name) = pair(&helper.at, &main, " 7K3MXW9Q HD2T", "The\n PC\u{7} in  the study").await.unwrap();
    assert_eq!((key, name.as_str()), (helper.me.key, "BEDROOM-PC"));
    assert_eq!(*helper.book.known.lock().unwrap(), [(main.key, "The PC in the study".to_string())]);
    assert!(helper.nobody_came().await, "getting to know each other is not talking yet");

    let mut line = call(&helper.at, &main, &key, b"the word").await.unwrap();
    let (there, caller) = helper.door.next().await.unwrap();
    assert_eq!((caller.key, caller.first.as_slice()), (main.key, &b"the word"[..]));
    tokio::spawn(echo(there));
    // More than fits into one message, and it arrives whole.
    let long: Vec<u8> = (0..3_000_000_u32).map(|i| (i * 7 % 251) as u8).collect();
    let (mut from, mut to) = tokio::io::split(&mut line);
    let writing = async {
        to.write_all(&long).await.unwrap();
        to.shutdown().await.unwrap();
    };
    let mut back = Vec::new();
    let ((), read) = tokio::join!(writing, from.read_to_end(&mut back));
    assert_eq!(read.unwrap(), long.len());
    assert!(back == long);
}

#[tokio::test]
async fn nobody_pairs_with_themselves() {
    let helper = helper().await;
    helper.shows(CODE);
    assert_eq!(pair(&helper.at, &helper.me, CODE, "MAIN").await.unwrap_err(), Trouble::Ourselves);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(helper.book.known.lock().unwrap().is_empty() && helper.book.code.lock().unwrap().is_some());
    assert_eq!(helper.book.wrong.load(Ordering::SeqCst), 0, "it was no wrong code");
}

#[tokio::test]
async fn a_code_lets_in_one_and_cannot_be_guessed() {
    let mut helper = helper().await;
    let (main, other) = (Identity::new().unwrap(), Identity::new().unwrap());
    helper.shows(CODE);
    for _ in 0..4 {
        assert_eq!(pair(&helper.at, &other, "7k3m-xw9q-hd2v", "X").await.unwrap_err(), Trouble::WrongCode);
    }
    assert!(helper.book.known.lock().unwrap().is_empty());
    pair(&helper.at, &main, CODE, "MAIN").await.unwrap();
    assert_eq!(pair(&helper.at, &other, CODE, "X").await.unwrap_err(), Trouble::NoCode, "it was used");

    helper.shows(CODE);
    assert_eq!(pair(&helper.at, &other, "", "X").await.unwrap_err(), Trouble::WrongCode);
    assert_eq!(pair(&helper.at, &other, CODE, "X").await.unwrap_err(), Trouble::TooOften, "even the right one");
    assert!(!helper.book.knows(&other.key));
    assert!(helper.nobody_came().await);
}

/// Two with the right code at the same moment: one of them is let in, and the other one is told so.
#[tokio::test]
async fn of_two_with_the_same_code_one_gets_in() {
    let helper = helper().await;
    helper.shows(CODE);
    let (a, b) = (Identity::new().unwrap(), Identity::new().unwrap());
    let (one, two) = tokio::join!(pair(&helper.at, &a, CODE, "A"), pair(&helper.at, &b, CODE, "B"));
    assert_eq!([&one, &two].iter().filter(|r| r.is_ok()).count(), 1, "{one:?} {two:?}");
    assert_eq!(helper.book.known.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn only_the_computer_that_was_meant_takes_the_call() {
    let (mut one, mut two) = (helper().await, helper().await);
    let main = Identity::new().unwrap();
    one.lets_in(&main);
    two.lets_in(&main);
    // The other one has its address now.
    assert_eq!(call(&two.at, &main, &one.me.key, b"").await.err(), Some(Trouble::Other));
    assert_eq!(call(&one.at, &Identity::new().unwrap(), &one.me.key, b"").await.err(), Some(Trouble::Stranger));
    assert!(one.nobody_came().await && two.nobody_came().await);
    assert!(call(&one.at, &main, &one.me.key, b"").await.is_ok());
}

#[tokio::test]
async fn whoever_listens_in_between_sees_nothing_and_changes_nothing() {
    let mut helper = helper().await;
    let main = Identity::new().unwrap();
    helper.lets_in(&main);
    let (at, seen) = between(helper.at.clone(), |_, _| true).await;
    let mut line = call(&at, &main, &helper.me.key, b"a word that opens").await.unwrap();
    let (mut there, _) = helper.door.next().await.unwrap();
    line.write_all(b"a question about something private").await.unwrap();
    line.flush().await.unwrap();
    let mut got = [0; 34];
    there.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"a question about something private");
    let all = seen.lock().unwrap().clone();
    let shows = |what: &[u8]| all.windows(what.len()).any(|w| w == what);
    assert!(!shows(b"private") && !shows(b"opens") && !shows(&main.key.0), "not even who is calling");

    // The same call played again by somebody who wrote it down.
    let mut again = TcpStream::connect(&helper.at).await.unwrap();
    again.write_all(&all).await.unwrap();
    assert!(helper.nobody_came().await);

    // One letter of what is said is changed on the way.
    let now = Arc::new(AtomicU32::new(0));
    let meddle = now.clone();
    let (at, _) = between(helper.at.clone(), move |_, piece| {
        *piece.last_mut().unwrap() ^= meddle.load(Ordering::SeqCst) as u8;
        true
    })
    .await;
    let mut line = call(&at, &main, &helper.me.key, b"").await.unwrap();
    let (mut there, _) = helper.door.next().await.unwrap();
    now.store(1, Ordering::SeqCst);
    line.write_all(b"yes").await.unwrap();
    line.flush().await.unwrap();
    assert_eq!(there.read(&mut got).await.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
}

#[tokio::test]
async fn a_line_that_is_cut_does_not_look_like_the_end() {
    let mut helper = helper().await;
    let main = Identity::new().unwrap();
    helper.lets_in(&main);
    let (at, _) = between(helper.at.clone(), |at, _| at < 50_000).await;
    let mut line = call(&at, &main, &helper.me.key, b"").await.unwrap();
    let (mut there, _) = helper.door.next().await.unwrap();
    tokio::spawn(async move {
        let _ = line.write_all(&vec![7; 200_000]).await;
        let _ = line.shutdown().await;
    });
    let mut all = Vec::new();
    let why = there.read_to_end(&mut all).await.unwrap_err();
    assert!(matches!(why.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset), "{why:?}");
    assert!(all.len() < 200_000);
}

#[tokio::test]
async fn something_else_at_that_address_is_told_apart() {
    let listener = TcpListener::bind((HERE, 0)).await.unwrap();
    let at = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let _ = tcp.read(&mut [0; 500]).await;
            let _ = tcp.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        }
    });
    let (me, other) = (Identity::new().unwrap(), Identity::new().unwrap());
    assert_eq!(call(&at, &me, &other.key, b"").await.err(), Some(Trouble::NotOurs));
    assert_eq!(pair(&at, &me, CODE, "").await.err(), Some(Trouble::NotOurs));

    // A later version of all this, and a program that means something else, at our door.
    let helper = helper().await;
    for (says, hears) in [(&b"pcs2t\0\0"[..], b'v'), (b"GET / HTTP/1.1\r\n\r\n", b'?')] {
        let mut tcp = TcpStream::connect(&helper.at).await.unwrap();
        tcp.write_all(says).await.unwrap();
        assert_eq!(tcp.read_u8().await.unwrap(), hears);
    }
    // Nobody listens at this port, and it stays taken, so that no other test gets it in the meantime.
    let nobody = TcpSocket::new_v4().unwrap();
    nobody.bind(SocketAddr::from((HERE, 0))).unwrap();
    let gone = nobody.local_addr().unwrap().to_string();
    assert!(matches!(call(&gone, &me, &other.key, b"").await, Err(Trouble::Nobody(_))));
    // Not even tried: this is somebody on the internet.
    assert!(
        matches!(call("8.8.8.8", &me, &other.key, b"").await, Err(Trouble::Nobody(why)) if why.contains("internet"))
    );
}

#[tokio::test]
async fn a_tunnel_makes_the_other_computer_a_program_here() {
    let mut there = helper().await;
    let main = Arc::new(Identity::new().unwrap());
    there.lets_in(&main);
    let tunnel = Tunnel::open("127.0.0.1:1", main, there.me.key, b"open".to_vec()).await.unwrap();
    let mut tcp = TcpStream::connect((HERE, tunnel.port)).await.unwrap();
    assert!(tcp.read(&mut [0; 9]).await.is_err(), "there is nobody");
    assert!(matches!(tunnel.trouble(), Some(Trouble::Nobody(_))));

    tunnel.moved(&there.at);
    let mut tcp = TcpStream::connect((HERE, tunnel.port)).await.unwrap();
    tcp.write_all(b"hello").await.unwrap();
    let (line, caller) = there.door.next().await.unwrap();
    assert_eq!(caller.first, b"open");
    assert_eq!(tunnel.trouble(), None);
    tokio::spawn(echo(line));
    let mut back = [0; 5];
    tcp.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"hello");
    tcp.shutdown().await.unwrap();
    assert_eq!(tcp.read(&mut back).await.unwrap(), 0, "a proper end is one here as well");

    // The other one goes away in the middle of it.
    let mut tcp = TcpStream::connect((HERE, tunnel.port)).await.unwrap();
    drop(there.door.next().await.unwrap());
    assert!(tcp.read(&mut back).await.is_err());

    // It says nothing any more, and whoever notices that ends what still waits for it.
    let mut tcp = TcpStream::connect((HERE, tunnel.port)).await.unwrap();
    let silent = there.door.next().await.unwrap();
    tunnel.cut();
    assert!(tcp.read(&mut back).await.is_err());
    drop(silent);
    let _new = TcpStream::connect((HERE, tunnel.port)).await.unwrap();
    assert_eq!(there.door.next().await.unwrap().1.first, b"open", "a new line can be made");

    let port = tunnel.port;
    drop(tunnel);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(TcpStream::connect((HERE, port)).await.is_err());
}

#[tokio::test]
async fn whoever_helps_is_found_in_the_network() {
    let stop = CancellationToken::new();
    let open = Arc::new(Mutex::new(false));
    let shown = open.clone();
    let says = move || Sign {
        name: "BEDROOM\u{1b}[31m PC".into(),
        port: 4711,
        mark: "ab12".into(),
        open: *shown.lock().unwrap(),
    };
    let port = answer(HERE, 0, Arc::new(says), stop.clone()).await.unwrap();
    let place = || Some(vec![(HERE, SocketAddr::from((HERE, port))), (HERE, SocketAddr::from((HERE, port)))]);
    let wait = Duration::from_millis(400);
    let one = Found { name: "BEDROOM [31m PC".into(), at: (HERE, 4711).into(), mark: "ab12".into(), open: false };
    assert_eq!(look(place(), wait).await, std::slice::from_ref(&one), "once, however often it answers");
    *open.lock().unwrap() = true;
    assert_eq!(look(place(), wait).await, [Found { open: true, ..one }]);

    // A question that is shorter than its answer gets none, and neither does anything else.
    let socket = UdpSocket::bind((HERE, 0)).await.unwrap();
    for question in [&b"pcs1?12345678"[..], &[0; 512]] {
        socket.send_to(question, (HERE, port)).await.unwrap();
    }
    assert!(timeout(Duration::from_millis(200), socket.recv_from(&mut [0; 512])).await.is_err());
    stop.cancel();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(look(place(), Duration::from_millis(200)).await.is_empty());
}

#[test]
fn only_the_users_own_network_is_near() {
    for near in [
        "127.0.0.1",
        "192.168.1.20",
        "10.0.0.7",
        "172.16.3.4",
        "169.254.7.7",
        "100.101.102.103",
        "::1",
        "::ffff:192.168.1.2",
    ] {
        assert!(is_near(near.parse().unwrap()), "{near}");
    }
    for far in ["8.8.8.8", "172.32.0.1", "100.63.0.1", "100.128.0.1", "2001:db8::1", "::ffff:8.8.8.8", "0.0.0.0"] {
        assert!(!is_near(far.parse().unwrap()), "{far}");
    }
}

#[test]
fn a_key_is_kept_as_text_and_never_shown() {
    let me = Identity::new().unwrap();
    let again = Identity::read(&me.text()).unwrap();
    assert_eq!((again.key, again.secret), (me.key, me.secret));
    assert_eq!(Key::read(&me.key.text()), Some(me.key));
    assert_eq!(me.key.mark().len(), 16);
    assert!(!format!("{:?}", me.key).contains(&me.key.text()));
    for wrong in ["", "zz", &me.key.text()[1..], &format!("{}é", &me.key.text()[2..])] {
        assert!(Key::read(wrong).is_none() && Identity::read(wrong).is_none(), "{wrong}");
    }
}

#[tokio::test]
async fn what_came_through_a_door_ends_when_it_is_closed() {
    let mut helper = helper().await;
    let main = Identity::new().unwrap();
    helper.lets_in(&main);
    let mut line = call(&helper.at, &main, &helper.me.key, b"").await.unwrap();
    let (mut there, _) = helper.door.next().await.unwrap();
    // It waits for something to come, and it has something to say as well.
    let waits = tokio::spawn(async move {
        let end = there.read(&mut [0; 9]).await;
        (end, there.write(b"late").await)
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waits.is_finished());
    let Helper { door, _open, .. } = helper;
    drop(_open);
    let (read, written) = timeout(Duration::from_secs(5), waits).await.expect("it is told").unwrap();
    assert!(read.is_err() && written.is_err());
    assert!(line.read(&mut [0; 9]).await.is_err(), "and the other side sees that it was cut");
    drop(door);
}
