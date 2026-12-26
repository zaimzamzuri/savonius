//! Runs FFmpeg, says how far it is, and makes a sentence out of what it writes when something goes wrong.

use crate::ffmpeg::{Args, progress};
use crate::time::Ms;
use local::server::Program;
use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;
use tools::process::{self, Launch, Started};
use tools::{Failure, FailureKind, Result};

const LAST_WORDS: usize = 20;

fn launch(program: &Program, args: Args, folder: &Path) -> Launch {
    let mut out = Launch::new(program.exe.clone(), &[], folder);
    out.args = program.before.iter().cloned().chain(args).collect();
    out.set = program.set.clone();
    out
}

/// Does what it is told. `hears`: how much of the result there is.
pub async fn run(
    program: &Program,
    args: Args,
    folder: &Path,
    cancel: &CancellationToken,
    hears: &(dyn Fn(Ms) + Send + Sync),
) -> Result<()> {
    let Started { mut child, job } = process::start(&launch(program, args, folder))?;
    let (says, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let errors = child.stderr.take();
    let reader = tokio::spawn(async move {
        let mut last = VecDeque::new();
        let mut lines = errors.map(|e| BufReader::new(e).lines());
        while let Some(Ok(Some(line))) = async { Some(lines.as_mut()?.next_line().await) }.await {
            if last.len() == LAST_WORDS {
                last.pop_front();
            }
            last.push_back(line);
        }
        Vec::from(last).join("\n")
    });
    if let Some(out) = child.stdout.take() {
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(t) = progress(&line) {
                    let _ = says.send(t);
                }
            }
        });
    }
    let end = loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                job.kill();
                let _ = child.wait().await;
                return Err(Failure::new(FailureKind::Cancelled, "Stopped."));
            }
            Some(t) = heard.recv() => hears(t),
            status = child.wait() => break status.map_err(|e| Failure::failed(e.to_string()))?,
        }
    };
    job.kill();
    if end.success() {
        return Ok(());
    }
    let said = tokio::time::timeout(Duration::from_secs(1), reader).await.ok().and_then(|r| r.ok()).unwrap_or_default();
    tracing::warn!("FFmpeg ended with {:?}: {said}", end.code());
    Err(Failure::failed(explain(&said)))
}

/// Asks something, and gives back what it answers.
pub async fn ask(program: &Program, args: Args, folder: &Path) -> Result<String> {
    let mut launch = launch(program, args, folder);
    launch.apart = true;
    let end = process::execute(&launch, &CancellationToken::new()).await?;
    if end.code == Some(0) { Ok(end.output) } else { Err(Failure::failed(explain(&end.errors))) }
}

fn explain(said: &str) -> String {
    let has = |word: &str| said.to_ascii_lowercase().contains(word);
    if has("no space left") || has("not enough space") {
        return "The drive is full. Make room on it, and try again.".into();
    }
    if has("no such file") {
        return "A file of the film is no longer where it was. Put it back, or add it anew.".into();
    }
    if has("permission denied") {
        return "The file cannot be opened. Look whether another program is using it, or whether you may read it."
            .into();
    }
    if ["invalid data found", "moov atom not found", "could not find codec", "not on whitelist"].iter().any(|w| has(w))
    {
        return "The file is damaged, or not a video, picture or sound that can be read.".into();
    }
    match said.lines().rev().find(|l| !l.trim().is_empty()) {
        Some(line) => format!(
            "FFmpeg ended without a result. Its last words: {}",
            line.trim().chars().take(300).collect::<String>()
        ),
        None => "FFmpeg ended without a word.".into(),
    }
}
