//! A server that is a program on this computer: one JSON message in each line, in through its input and out through its output.

use crate::{Fault, LONGEST, Message, Result, answer_to, read_message};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tools::process::{Launch, Started, start};

const LOG: usize = 8 * 1024;

struct Inner {
    name: String,
    /// None ends the input of the program, which is how a server is told to finish.
    out: mpsc::UnboundedSender<Option<String>>,
    waiting: Mutex<HashMap<i64, oneshot::Sender<Result<Value>>>>,
    log: Mutex<String>,
    changed: AtomicBool,
    ended: CancellationToken,
    stop: CancellationToken,
    next: AtomicI64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn note(&self, text: &str) {
        let mut log = lock(&self.log);
        log.push_str(text);
        let mut cut = log.len().saturating_sub(LOG);
        while !log.is_char_boundary(cut) {
            cut += 1;
        }
        log.drain(..cut);
    }

    fn down(&self) -> Fault {
        let log = lock(&self.log);
        let last: Vec<&str> = log.trim().lines().rev().take(6).collect();
        let last: Vec<&str> = last.into_iter().rev().collect();
        let mut why = format!("{} has ended.", self.name);
        if !last.is_empty() {
            why.push_str(&format!(" The last it said was:\n{}", last.join("\n")));
        }
        Fault::Down(why)
    }

    fn hear(&self, line: &[u8]) {
        let text = String::from_utf8_lossy(line);
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // Some programs also write notes for people to their output. They do no harm, even when such a note has no end of
        // its own and the first message sticks to it.
        let (said, message) = text.split_at(text.find("{\"").unwrap_or(0));
        let read = serde_json::from_str::<Value>(text).map(|v| ("", v));
        let Ok((said, v)) = read.or_else(|_| serde_json::from_str::<Value>(message).map(|v| (said, v))) else {
            return self.note(&format!("{text}\n"));
        };
        if !said.is_empty() {
            self.note(&format!("{said}\n"));
        }
        let all = if let Value::Array(all) = v { all } else { vec![v] };
        for one in all {
            match read_message(one) {
                Message::Answer { id, result } => {
                    if let Some(who) = lock(&self.waiting).remove(&id) {
                        let _ = who.send(result);
                    }
                }
                Message::Question { id, method } => {
                    let _ = self.out.send(Some(answer_to(&id, &method).to_string()));
                }
                Message::News { method, params } => match method.as_str() {
                    "notifications/tools/list_changed" => self.changed.store(true, Ordering::Relaxed),
                    "notifications/message" => self.note(&format!("{}\n", params["data"])),
                    _ => {}
                },
                Message::Unknown => {}
            }
        }
    }
}

pub struct Pipe(Arc<Inner>);

impl Drop for Pipe {
    fn drop(&mut self) {
        self.0.stop.cancel();
    }
}

/// Takes the question back when nobody waits for its answer any more.
struct Open<'a> {
    inner: &'a Inner,
    id: i64,
    method: &'a str,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        let was_open = lock(&self.inner.waiting).remove(&self.id).is_some();
        // The handshake must never be taken back.
        if was_open && !matches!(self.method, "initialize" | "server/discover") {
            let note =
                json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": self.id } });
            let _ = self.inner.out.send(Some(note.to_string()));
        }
    }
}

impl Pipe {
    pub fn start(launch: &Launch) -> Result<Self> {
        let Started { mut child, job } = start(launch).map_err(|e| Fault::Down(e.message))?;
        let (out, mut lines) = mpsc::unbounded_channel::<Option<String>>();
        let name = launch.program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let inner = Arc::new(Inner {
            name,
            out,
            waiting: Mutex::default(),
            log: Mutex::default(),
            changed: AtomicBool::new(false),
            ended: CancellationToken::new(),
            stop: CancellationToken::new(),
            next: AtomicI64::new(1),
        });
        let (Some(mut input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(Fault::Down("The program has no input or output.".into()));
        };
        tokio::spawn(async move {
            while let Some(Some(line)) = lines.recv().await {
                let sent = async {
                    input.write_all(line.as_bytes()).await?;
                    input.write_all(b"\n").await?;
                    input.flush().await
                };
                if sent.await.is_err() {
                    break;
                }
            }
        });
        let log = inner.clone();
        tokio::spawn(
            async move { listen(errors, |line| log.note(&format!("{}\n", String::from_utf8_lossy(line)))).await },
        );
        let me = inner.clone();
        tokio::spawn(async move {
            let hearing = me.clone();
            tokio::select! {
                _ = listen(output, |line| hearing.hear(line)) => {
                    // The reason is often in the last lines of the other pipe.
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
                _ = me.stop.cancelled() => {
                    let _ = me.out.send(None);
                    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                }
            }
            job.kill();
            let _ = child.wait().await;
            for (_, who) in lock(&me.waiting).drain() {
                let _ = who.send(Err(me.down()));
            }
            me.ended.cancel();
        });
        Ok(Self(inner))
    }

    pub fn alive(&self) -> bool {
        !self.0.ended.is_cancelled() && !self.0.stop.is_cancelled()
    }
    pub fn changed(&self) -> bool {
        self.0.changed.load(Ordering::Relaxed)
    }
    pub fn log(&self) -> String {
        lock(&self.0.log).clone()
    }

    pub fn tell(&self, method: &str, params: Value) {
        let _ = self.0.out.send(Some(json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string()));
    }

    pub async fn ask(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.0.waiting).insert(id, tx);
        let _open = Open { inner: &self.0, id, method };
        if self.0.ended.is_cancelled() {
            return Err(self.0.down());
        }
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
        let _ = self.0.out.send(Some(line));
        rx.await.unwrap_or_else(|_| Err(self.0.down()))
    }

    pub async fn close(&self) {
        self.0.stop.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.0.ended.cancelled()).await;
    }
}

/// Calls `hear` for each line. Ends when the pipe ends or somebody sends a line without an end.
async fn listen(mut from: impl AsyncRead + Unpin, mut hear: impl FnMut(&[u8])) {
    let mut held = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    while let Ok(n @ 1..) = from.read(&mut buffer).await {
        let mut rest = &buffer[..n];
        while let Some(end) = rest.iter().position(|b| *b == b'\n') {
            held.extend_from_slice(&rest[..end]);
            hear(&held);
            held.clear();
            rest = &rest[end + 1..];
        }
        held.extend_from_slice(rest);
        if held.len() > LONGEST {
            return;
        }
    }
    if !held.is_empty() {
        hear(&held);
    }
}
