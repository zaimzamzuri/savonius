//! Programs with administrator rights, in one conversation and only as long as the user wants.
//!
//! The app itself never has these rights. Windows starts a second copy of its program with them, after asking the user in a
//! box of its own. That copy, the helper, does nothing but run what the app names to it, one program at a time, and hand
//! back what it wrote. When the pipe between the two closes, because the user switched the rights off or the app has ended,
//! the helper stops what still runs and ends too.

#[cfg(windows)]
mod windows;

use crate::process::{Finished, Launch, execute};
use crate::{Failure, FailureKind, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::{CancellationToken, DropGuard};

/// The tool that needs all this.
pub const NAME: &str = "run_as_admin";
/// The first word on the helper's command line.
#[cfg_attr(not(windows), allow(dead_code))]
const WORD: &str = "--admin-helper";
/// No order and no answer is longer than this many bytes.
const LONGEST: u32 = 16 * 1024 * 1024;
/// How long the helper may take to start and to say that it is there. The user's answer to Windows does not count.
const PATIENCE: Duration = Duration::from_secs(30);
/// What a program gets on top of its time until nobody waits for its end any more.
const GRACE: Duration = Duration::from_secs(20);

pub type Getting<'a> = Pin<Box<dyn Future<Output = Result<Arc<Helper>>> + Send + 'a>>;

/// Gives the helper. Who may have one and for how long is decided outside.
pub trait Rights: Send + Sync {
    /// Whether they are switched on already, so that Windows does not ask any more.
    fn are_on(&self) -> bool;
    /// Lets Windows ask the user when they are not.
    fn get(&self) -> Getting<'_>;
}

/// Whether this program itself runs with administrator rights.
pub fn has_rights() -> bool {
    #[cfg(windows)]
    return windows::has_rights();
    #[cfg(not(windows))]
    false
}

/// Whether Windows can be asked for them here.
pub fn can_ask() -> bool {
    cfg!(windows) && !has_rights()
}

/// Lets Windows ask the user, and comes back when the helper is there.
pub async fn start() -> Result<Helper> {
    #[cfg(windows)]
    return windows::start(None).await;
    #[cfg(not(windows))]
    Err(Failure::refused("Administrator rights for one chat only exist on Windows."))
}

/// The same with another program, without asking Windows and so without the rights. Only tests start it like this.
#[cfg(windows)]
#[doc(hidden)]
pub async fn start_without_rights(program: &std::path::Path) -> Result<Helper> {
    windows::start(Some(program.into())).await
}

/// For the first line of every program that carries the engine: when it was started as the helper it does its work here,
/// and this is what it ends with. None: it was not.
pub fn help_if_asked() -> Option<u8> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != WORD {
        return None;
    }
    #[cfg(windows)]
    let done = args.next().zip(args.next()).map_or(2, |(pipe, app)| windows::help(&pipe, &app));
    #[cfg(not(windows))]
    let done = 2;
    Some(done)
}

// What the two say to each other -----------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct Work {
    program: OsString,
    args: Vec<OsString>,
    folder: OsString,
    seconds: u64,
    allow: Vec<String>,
}

#[derive(Serialize, Deserialize)]
enum Order {
    Run(Work),
    Stop,
}

#[derive(Serialize, Deserialize)]
enum Word {
    /// The first thing it says, and whether it really has the rights.
    Here {
        rights: bool,
    },
    Done {
        code: Option<i32>,
        output: String,
        millis: u64,
    },
    Failed(Failure),
}

async fn say(to: &mut (impl AsyncWrite + Unpin), what: &impl Serialize) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(what)?;
    to.write_u32_le(bytes.len() as u32).await?;
    to.write_all(&bytes).await?;
    to.flush().await
}

/// Hands on what the other side says, one whole message after the other. It ends with the pipe, and with anything that is
/// not one of our messages. Whoever drops it closes this half of the pipe.
fn listen<T: DeserializeOwned + Send + 'static>(
    mut from: impl AsyncRead + Unpin + Send + 'static,
) -> mpsc::Receiver<T> {
    let (hand_on, messages) = mpsc::channel(4);
    let left = hand_on.clone();
    tokio::spawn(async move {
        let hear = async {
            while let Ok(length) = from.read_u32_le().await {
                if length > LONGEST {
                    return;
                }
                let mut bytes = vec![0; length as usize];
                if from.read_exact(&mut bytes).await.is_err() {
                    return;
                }
                let Ok(message) = serde_json::from_slice(&bytes) else { return };
                if hand_on.send(message).await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            _ = hear => {}
            _ = left.closed() => {}
        }
    });
    messages
}

// The helper -------------------------------------------------------------------------------------

impl Work {
    async fn doing(self, cancel: &CancellationToken) -> Word {
        let folder = PathBuf::from(self.folder);
        if !folder.is_dir() {
            return Word::Failed(Failure::failed(format!(
                "With administrator rights Windows does not find the folder {}. A network drive is only there for programs without them.",
                folder.display()
            )));
        }
        let launch = Launch {
            args: self.args,
            timeout: Duration::from_secs(self.seconds),
            allow: self.allow,
            ..Launch::new(self.program.into(), &[], &folder)
        };
        match execute(&launch, cancel).await {
            Ok(f) => Word::Done { code: f.code, output: f.output, millis: f.took.as_millis() as u64 },
            Err(e) => Word::Failed(e),
        }
    }
}

/// All the helper does, until the other end of the pipe is closed.
pub async fn serve(pipe: impl AsyncRead + AsyncWrite + Send + 'static, rights: bool) {
    let (from, mut to) = tokio::io::split(pipe);
    let mut orders = listen::<Order>(from);
    let mut word = Word::Here { rights };
    while say(&mut to, &word).await.is_ok() {
        let work = loop {
            match orders.recv().await {
                Some(Order::Run(work)) => break work,
                // It crossed the word that the program has ended.
                Some(Order::Stop) => {}
                None => return,
            }
        };
        let cancel = CancellationToken::new();
        let doing = work.doing(&cancel);
        tokio::pin!(doing);
        word = loop {
            tokio::select! {
                done = &mut doing => break done,
                next = orders.recv(), if !cancel.is_cancelled() => match next {
                    // Two at the same time are never asked for, so this is not the app any more.
                    Some(Order::Run(_)) => return,
                    Some(Order::Stop) | None => cancel.cancel(),
                },
            }
        };
    }
}

// The app's side ---------------------------------------------------------------------------------

struct Request {
    work: Work,
    seconds: u64,
    cancel: CancellationToken,
    answer: oneshot::Sender<Result<Finished>>,
}

/// Waits this long for the end of its process. True: it is gone.
type Waits = Box<dyn Fn(Duration) -> bool + Send + Sync>;

/// A helper that is there. It ends when this is dropped, or as soon as somebody says so.
pub struct Helper {
    requests: mpsc::Sender<Request>,
    end: CancellationToken,
    over: CancellationToken,
    busy: Arc<AtomicBool>,
    process: Option<Waits>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.end();
    }
}

fn is_gone() -> Failure {
    Failure::failed("The administrator rights of this chat have ended. Nothing was run.")
}

impl Helper {
    /// Takes the app's end of a pipe. `process`: how to wait for the end of the program at the other one.
    pub async fn over(pipe: impl AsyncRead + AsyncWrite + Send + 'static, process: Option<Waits>) -> Result<Self> {
        Self::meet(pipe, process, true).await
    }

    async fn meet(
        pipe: impl AsyncRead + AsyncWrite + Send + 'static,
        process: Option<Waits>,
        needs_rights: bool,
    ) -> Result<Self> {
        let (from, to) = tokio::io::split(pipe);
        let mut words = listen::<Word>(from);
        match tokio::time::timeout(PATIENCE, words.recv()).await {
            Ok(Some(Word::Here { rights })) if rights || !needs_rights => {}
            Ok(Some(Word::Here { .. })) => {
                return Err(Failure::refused(
                    "Windows gave no administrator rights. The account may not have any, or User Account Control is switched off.",
                ));
            }
            _ => return Err(Failure::failed("The helper with administrator rights did not answer.")),
        }
        let (requests, wanted) = mpsc::channel(1);
        let (end, over, busy) = (CancellationToken::new(), CancellationToken::new(), Arc::<AtomicBool>::default());
        tokio::spawn(lead(to, words, wanted, end.clone(), busy.clone(), over.clone().drop_guard()));
        Ok(Self { requests, end, over, busy, process })
    }

    /// Runs a program with administrator rights to its end. Another one waits until it is done.
    pub async fn run(&self, launch: &Launch, cancel: &CancellationToken) -> Result<Finished> {
        let (answer, done) = oneshot::channel();
        let work = Work {
            program: launch.program.clone().into(),
            args: launch.args.clone(),
            folder: launch.folder.clone().into(),
            seconds: launch.timeout.as_secs(),
            allow: launch.allow.clone(),
        };
        let request = Request { seconds: work.seconds, work, cancel: cancel.clone(), answer };
        self.requests.send(request).await.map_err(|_| is_gone())?;
        done.await.unwrap_or_else(|_| Err(is_gone()))
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed)
    }

    /// Stops what runs and ends the helper.
    pub fn end(&self) {
        self.end.cancel();
    }

    /// Comes back when it has ended, for whatever reason. It does not keep the helper alive.
    pub fn until_ended(&self) -> impl Future<Output = ()> + Send + use<> {
        self.over.clone().cancelled_owned()
    }

    pub fn has_ended(&self) -> bool {
        self.over.is_cancelled()
    }

    /// Waits until its process is gone, but no longer than this. Its file is the app's own, and an installer needs that.
    pub fn wait(&self, most: Duration) -> bool {
        self.process.as_ref().is_none_or(|gone| gone(most))
    }
}

/// Leads the talk with one helper, so that it goes on in good order also when whoever asked has left.
async fn lead(
    mut to: impl AsyncWrite + Unpin,
    mut words: mpsc::Receiver<Word>,
    mut wanted: mpsc::Receiver<Request>,
    end: CancellationToken,
    busy: Arc<AtomicBool>,
    _over: DropGuard,
) {
    loop {
        busy.store(false, Ordering::Relaxed);
        let Request { work, seconds, cancel, mut answer } = tokio::select! {
            _ = end.cancelled() => return,
            // It has nothing to say now. So this is its end.
            _ = words.recv() => return,
            next = wanted.recv() => match next {
                Some(request) => request,
                None => return,
            },
        };
        if answer.is_closed() {
            continue;
        }
        if cancel.is_cancelled() {
            let _ = answer.send(Err(Failure::new(FailureKind::Cancelled, "Stopped.")));
            continue;
        }
        busy.store(true, Ordering::Relaxed);
        let mut lost = say(&mut to, &Order::Run(work)).await.is_err();
        let too_long = tokio::time::sleep(Duration::from_secs(seconds) + GRACE);
        tokio::pin!(too_long);
        let mut stopped = false;
        let word = loop {
            if lost {
                break None;
            }
            let nobody_waits = async {
                tokio::select! {
                    _ = cancel.cancelled() => {}
                    _ = answer.closed() => {}
                }
            };
            tokio::select! {
                _ = end.cancelled() => break None,
                _ = &mut too_long => break None,
                word = words.recv() => break word,
                _ = nobody_waits, if !stopped => {
                    stopped = true;
                    lost = say(&mut to, &Order::Stop).await.is_err();
                }
            }
        };
        let result = match word {
            Some(Word::Done { code, output, millis }) => {
                Ok(Finished { code, output, errors: String::new(), raw: None, took: Duration::from_millis(millis) })
            }
            Some(Word::Failed(why)) => Err(why),
            // It was started, and nobody saw its end.
            _ => {
                let why = if end.is_cancelled() {
                    "The user switched the administrator rights off, so it was stopped."
                } else {
                    "The helper with administrator rights has ended, and the program with it."
                };
                let why = format!("{why} Nobody can say how far it came. Look at the state before you try again.");
                let _ = answer.send(Err(Failure::new(FailureKind::OutcomeUnknown, why)));
                return;
            }
        };
        let _ = answer.send(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::Instant;

    /// A helper in this program itself, without any rights.
    async fn helper(rights: bool) -> (Result<Helper>, tokio::task::JoinHandle<()>) {
        let (ours, theirs) = tokio::io::duplex(1024);
        let work = tokio::spawn(serve(theirs, rights));
        (Helper::over(ours, None).await, work)
    }

    fn launch(line: &[&str]) -> Launch {
        let program = crate::process::find_program(line[0]).unwrap();
        Launch::new(program, &line[1..], &std::env::temp_dir())
    }

    /// Something that prints a word and then takes a minute.
    fn slow() -> Launch {
        slow_with(if cfg!(windows) { "nul" } else { "/dev/null" })
    }

    /// It says that it has begun, leaves a sign of it in its folder, and then takes its time. Not with PowerShell: on the
    /// computers of GitHub it reads hundreds of modules first, and that alone can take a minute.
    fn slow_with(sign: &str) -> Launch {
        if cfg!(windows) {
            launch(&["cmd", "/c", &format!("echo begun& echo x> {sign}& ping -n 60 127.0.0.1 > nul")])
        } else {
            launch(&["sh", "-c", &format!("echo begun; echo x > {sign}; sleep 60")])
        }
    }

    fn quick(word: &str) -> Launch {
        if cfg!(windows) { launch(&["cmd", "/c", "echo", word]) } else { launch(&["echo", word]) }
    }

    #[tokio::test]
    async fn it_runs_one_program_after_the_other() {
        let (helper, work) = helper(true).await;
        let helper = helper.unwrap();
        let cancel = CancellationToken::new();
        let done = helper.run(&quick("one"), &cancel).await.unwrap();
        assert_eq!((done.code, done.output.trim()), (Some(0), "one"));
        // Two at once wait for each other.
        let (two, three) = (quick("two"), quick("three"));
        let (a, b) = tokio::join!(helper.run(&two, &cancel), helper.run(&three, &cancel));
        assert_eq!((a.unwrap().output.trim(), b.unwrap().output.trim()), ("two", "three"));
        // What cannot be started says why, and the next one still can.
        let missing = Launch::new("no-such-program-here".into(), &[], &std::env::temp_dir());
        assert_eq!(helper.run(&missing, &cancel).await.err().unwrap().kind, FailureKind::Failed);
        let nowhere = Launch::new(quick("x").program, &[], Path::new("no-such-folder-here"));
        assert!(helper.run(&nowhere, &cancel).await.err().unwrap().message.contains("does not find the folder"));
        assert_eq!(helper.run(&quick("four"), &cancel).await.unwrap().output.trim(), "four");
        assert!(!helper.is_busy() && !helper.has_ended());
        drop(helper);
        work.await.unwrap();
    }

    #[tokio::test]
    async fn without_the_rights_it_is_not_used() {
        let (helper, work) = helper(false).await;
        assert_eq!(helper.err().unwrap().kind, FailureKind::Refused);
        work.await.unwrap();
        // Something that is not the helper, or nothing at all.
        let (ours, mut theirs) = tokio::io::duplex(1024);
        theirs.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        assert_eq!(Helper::over(ours, None).await.err().unwrap().kind, FailureKind::Failed);
    }

    #[tokio::test]
    async fn stop_reaches_the_program_and_the_helper_stays() {
        let (helper, _work) = helper(true).await;
        let helper = Arc::new(helper.unwrap());
        let cancel = CancellationToken::new();
        let name = format!("begun-{}", std::process::id());
        let sign = std::env::temp_dir().join(&name);
        let _ = std::fs::remove_file(&sign);
        let program = slow_with(&name);
        let (done, stopped) = tokio::join!(helper.run(&program, &cancel), async {
            for _ in 0..600 {
                if sign.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(helper.is_busy());
            cancel.cancel();
            Instant::now()
        });
        let _ = std::fs::remove_file(&sign);
        let failure = done.err().unwrap();
        assert_eq!(failure.kind, FailureKind::Cancelled);
        assert!(failure.message.contains("begun"), "{}", failure.message);
        // Whoever waited may also just be gone.
        let calm = CancellationToken::new();
        let left = tokio::time::timeout(Duration::from_millis(300), helper.run(&program, &calm));
        assert!(left.await.is_err());
        let next = helper.run(&quick("next"), &calm).await.unwrap();
        assert_eq!(next.output.trim(), "next");
        // An order that was taken back before its turn is never run.
        let already = CancellationToken::new();
        already.cancel();
        assert_eq!(helper.run(&quick("never"), &already).await.err().unwrap().kind, FailureKind::Cancelled);
        assert!(stopped.elapsed() < Duration::from_secs(20));
    }

    #[tokio::test]
    async fn switching_them_off_ends_the_program_and_the_helper() {
        let (helper, work) = helper(true).await;
        let helper = helper.unwrap();
        let program = slow();
        let cancel = CancellationToken::new();
        let (done, _) = tokio::join!(helper.run(&program, &cancel), async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            helper.end();
        });
        let failure = done.err().unwrap();
        assert!(failure.kind == FailureKind::OutcomeUnknown && failure.message.contains("switched"), "{failure}");
        tokio::time::timeout(Duration::from_secs(10), work).await.expect("the helper goes on").unwrap();
        helper.until_ended().await;
        assert!(helper.has_ended() && helper.wait(Duration::ZERO));
        let after = helper.run(&quick("never"), &cancel).await.err().unwrap();
        assert!(after.message.contains("Nothing was run"), "{after}");
    }

    #[tokio::test]
    async fn the_end_of_the_helper_is_noticed() {
        let (helper, work) = helper(true).await;
        let helper = helper.unwrap();
        let program = slow();
        let cancel = CancellationToken::new();
        let (done, _) = tokio::join!(helper.run(&program, &cancel), async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            work.abort();
        });
        assert_eq!(done.err().unwrap().kind, FailureKind::OutcomeUnknown);
        // And while it has nothing to do.
        let (helper, work) = self::helper(true).await;
        let helper = helper.unwrap();
        work.abort();
        tokio::time::timeout(Duration::from_secs(5), helper.until_ended()).await.expect("nobody noticed");
    }

    #[tokio::test]
    async fn a_message_that_is_too_long_ends_the_talk() {
        let (ours, mut theirs) = tokio::io::duplex(1024);
        let mut words = listen::<Word>(ours);
        theirs.write_u32_le(LONGEST + 1).await.unwrap();
        assert!(words.recv().await.is_none());
    }
}
