//! Talks with a browser over two pipes that only this program and the browser hold. The usual way, a port on this
//! computer, would let every other program here steer the browser as well.

use crate::process::{Alone, Launch, Started};
use crate::{Failure, FailureKind, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// The longest message that is taken. A picture of a long page has some megabytes.
const LONGEST: usize = 96 * 1024 * 1024;

pub struct Event {
    /// The page it is about. Empty: the browser itself.
    pub session: String,
    pub name: String,
    pub data: Value,
}

type Answer = std::result::Result<Value, String>;
type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Answer>>>>;

pub struct Line {
    next: AtomicU64,
    out: std::sync::mpsc::Sender<Vec<u8>>,
    waiting: Waiting,
    /// The browser is no longer there.
    pub gone: CancellationToken,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Line {
    /// Two threads, because pipes of this kind can only be waited for by a thread. Both end with the browser.
    pub fn open(mut from: PipeReader, mut to: PipeWriter) -> (Self, mpsc::UnboundedReceiver<Event>) {
        let (out, orders) = std::sync::mpsc::channel::<Vec<u8>>();
        let (tell, events) = mpsc::unbounded_channel();
        let waiting: Waiting = Arc::default();
        let gone = CancellationToken::new();
        std::thread::spawn(move || {
            while let Ok(order) = orders.recv() {
                if to.write_all(&order).is_err() {
                    break;
                }
            }
        });
        let (answers, end) = (waiting.clone(), gone.clone());
        std::thread::spawn(move || {
            let mut buffer = vec![0u8; 256 * 1024];
            let mut rest: Vec<u8> = Vec::new();
            while let Ok(n @ 1..) = from.read(&mut buffer) {
                let mut news = &buffer[..n];
                while let Some(at) = news.iter().position(|b| *b == 0) {
                    rest.extend_from_slice(&news[..at]);
                    news = &news[at + 1..];
                    if let Some(message) = parse(&rest) {
                        sort(message, &answers, &tell);
                    }
                    rest.clear();
                }
                rest.extend_from_slice(news);
                if rest.len() > LONGEST {
                    break;
                }
            }
            end.cancel();
            // Nobody will answer these any more.
            held(&answers).clear();
        });
        (Self { next: AtomicU64::new(1), out, waiting, gone }, events)
    }

    fn write(&self, session: &str, method: &str, params: &Value) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut order = json!({ "id": id, "method": method, "params": params });
        if !session.is_empty() {
            order["sessionId"] = session.into();
        }
        let mut bytes = order.to_string().into_bytes();
        bytes.push(0);
        let _ = self.out.send(bytes);
        id
    }

    /// Without waiting for an answer.
    pub fn send(&self, session: &str, method: &str, params: Value) {
        self.write(session, method, &params);
    }

    pub async fn ask(&self, session: &str, method: &str, params: Value, wait: Duration) -> Result<Value> {
        let (id, coming) = self.put(session, method, &params);
        self.answer(id, coming, wait).await
    }

    fn put(&self, session: &str, method: &str, params: &Value) -> (u64, oneshot::Receiver<Answer>) {
        let (answer, coming) = oneshot::channel();
        // The answer must not be faster than the note about who waits for it.
        let mut waiting = held(&self.waiting);
        let id = self.write(session, method, params);
        waiting.insert(id, answer);
        (id, coming)
    }

    async fn answer(&self, id: u64, coming: oneshot::Receiver<Answer>, wait: Duration) -> Result<Value> {
        let lost = || Failure::failed("The browser is no longer there. Open the page again.");
        // An answer may have been the last thing it said. Only when the note is still there, none came.
        if self.gone.is_cancelled() && held(&self.waiting).remove(&id).is_some() {
            return Err(lost());
        }
        match tokio::time::timeout(wait, coming).await {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(why))) => Err(Failure::failed(why)),
            Ok(Err(_)) => Err(lost()),
            Err(_) => {
                held(&self.waiting).remove(&id);
                Err(Failure::new(FailureKind::Timeout, "The page does not answer."))
            }
        }
    }
}

fn sort(mut message: Value, waiting: &Waiting, tell: &mpsc::UnboundedSender<Event>) {
    if let Some(id) = message["id"].as_u64() {
        let Some(who) = held(waiting).remove(&id) else { return };
        let answer = match message.get("error") {
            Some(e) => Err(e["message"].as_str().unwrap_or("unknown error").to_string()),
            None => Ok(message["result"].take()),
        };
        let _ = who.send(answer);
    } else if let Some(name) = message["method"].as_str().map(str::to_string) {
        let session = message["sessionId"].as_str().unwrap_or("").to_string();
        let _ = tell.send(Event { session, name, data: message["params"].take() });
    }
}

/// Pages may contain halves of letters, which are not valid here. They become a question mark in a box.
fn parse(bytes: &[u8]) -> Option<Value> {
    if let Ok(message) = serde_json::from_slice(bytes) {
        return Some(message);
    }
    // A backslash that stands for itself is passed over, so that what follows it is not taken for a letter.
    static HALF: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(\\\\)|\\u[dD][89a-fA-F][0-9a-fA-F]{2}").expect("a valid pattern")
    });
    let text = String::from_utf8_lossy(bytes);
    let whole = HALF.replace_all(&text, |c: &regex::Captures| {
        c.get(1).map_or("\u{fffd}".to_string(), |slashes| slashes.as_str().to_string())
    });
    serde_json::from_str(&whole).ok()
}

/// Starts a browser that hears us through `from` and answers through `to`. It gets copies of its own of these two ends.
/// Ours are closed here, before any other program starts.
#[cfg(windows)]
pub fn start(alone: &Alone, mut launch: Launch, from: PipeReader, to: PipeWriter) -> Result<Started> {
    let broken = |e: std::io::Error| Failure::failed(format!("The browser could not be started: {e}"));
    let ends = (pass_on(&from).map_err(broken)?, pass_on(&to).map_err(broken)?);
    launch.args.push(format!("--remote-debugging-io-pipes={},{}", ends.0, ends.1).into());
    alone.start(&launch)
}
/// A browser looks for them under the numbers 3 and 4, and a new program only gets the numbers 0 to 2. So a shell moves them
/// and becomes the browser.
#[cfg(not(windows))]
pub fn start(alone: &Alone, launch: Launch, from: PipeReader, to: PipeWriter) -> Result<Started> {
    const MOVE: &str = r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null"#;
    let mut args = vec!["-c".into(), MOVE.into(), launch.program.into_os_string()];
    args.extend(launch.args);
    let launch = Launch { program: "/bin/sh".into(), args, ..launch };
    alone.start_between(&launch, from.into(), to.into())
}

/// Lets the next program that is started have this end of a pipe. Returns the number under which it finds it.
#[cfg(windows)]
#[allow(unsafe_code)]
fn pass_on(end: &impl std::os::windows::io::AsRawHandle) -> std::io::Result<u32> {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let handle = end.as_raw_handle();
    // SAFETY: the handle is open, because `end` owns it and lives until after this call.
    if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Windows promises that no handle needs more than 32 bits.
    Ok(handle as usize as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answers_find_their_question_and_halves_of_letters_do_no_harm() {
        let (theirs_in, ours_out) = std::io::pipe().unwrap();
        let (ours_in, mut theirs_out) = std::io::pipe().unwrap();
        let (line, mut events) = Line::open(ours_in, ours_out);
        std::thread::spawn(move || {
            let mut from = std::io::BufReader::new(theirs_in);
            let mut order = Vec::new();
            for n in 0..2 {
                order.clear();
                std::io::BufRead::read_until(&mut from, 0, &mut order).unwrap();
                let order: Value = serde_json::from_slice(&order[..order.len() - 1]).unwrap();
                let reply = if n == 0 {
                    format!(
                        r#"{{"method":"News","params":{{"a":1}},"sessionId":"s"}}{}{{"id":{},"result":{{"t":"x\ud83dy\\ud83d"}}}}"#,
                        '\0', order["id"]
                    )
                } else {
                    format!(
                        r#"{{"id":{},"error":{{"message":"no {}"}}}}"#,
                        order["id"],
                        order["method"].as_str().unwrap()
                    )
                };
                theirs_out.write_all(reply.as_bytes()).unwrap();
                theirs_out.write_all(&[0]).unwrap();
            }
        });
        let wait = Duration::from_secs(5);
        assert_eq!(line.ask("s", "First", json!({}), wait).await.unwrap()["t"], "x\u{fffd}y\\ud83d");
        let news = events.recv().await.unwrap();
        assert_eq!((news.session.as_str(), news.name.as_str(), news.data["a"].as_i64()), ("s", "News", Some(1)));
        // An answer counts, even if the other side has gone before anybody looks at it.
        let (id, coming) = line.put("", "Second", &json!({}));
        line.gone.cancelled().await;
        assert_eq!(line.answer(id, coming, wait).await.unwrap_err().message, "no Second");
        assert!(line.ask("", "Third", json!({}), wait).await.unwrap_err().message.contains("no longer there"));
        assert!(line.gone.is_cancelled());
    }
}
