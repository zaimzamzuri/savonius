//! Measures how fast a running model works, with work like that of an agent: it reads code that it has not seen, writes
//! something new, and writes code again with small changes. The numbers are the server's own.

use crate::fetch::stopped;
use crate::server::Running;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind, Result};

/// Real code to read: two files of this program.
const CODE: &str = concat!(include_str!("gguf.rs"), include_str!("fetch.rs"));

/// What is written new, and what is written again with another name in it.
struct Round {
    new: &'static str,
    /// Where the piece of code begins.
    from: &'static str,
    name: &'static str,
    other: &'static str,
}

/// Nothing comes twice: with some settings llama.cpp remembers what it wrote for earlier questions, and the same words
/// would come far faster the second time than they ever do in real work.
const ROUNDS: [Round; 2] = [
    Round {
        new: "Write a Python class that keeps the most recently used values in memory, with a limit for their number, and a test for each of its functions. Write only the code.",
        from: "    fn value(",
        name: "kind",
        other: "sort",
    },
    Round {
        new: "Write a web page with a form for a name, an email address and a date. Check all three before it is sent, and show what is wrong beside each field. Write only the code.",
        from: "    fn restart(",
        name: "file",
        other: "target",
    },
];
/// How much of the code belongs to the piece that is written again.
const PIECE: usize = 2_400;
/// Seconds that each part should take about, so that a slow computer is not asked for too much.
const SECONDS: f64 = 4.0;
/// Code has about so many letters for each token. Only used to choose how much is read.
const LETTERS: f64 = 3.2;

/// One step of an agent, as this measurement sees it: so many tokens to read, to write new, and to write again.
const STEP: (f64, f64, f64) = (2_000.0, 200.0, 200.0);

/// In tokens per second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speed {
    pub reading: f64,
    pub writing: f64,
    pub rewriting: f64,
}

impl Speed {
    /// Seconds for one step of an agent.
    pub fn step(&self) -> f64 {
        STEP.0 / self.reading + STEP.1 / self.writing + STEP.2 / self.rewriting
    }
    fn mean(a: Self, b: Self) -> Self {
        // Of two speeds over the same way, the one that takes as long as both together.
        let mean = |a: f64, b: f64| 2.0 / (1.0 / a + 1.0 / b);
        Self {
            reading: mean(a.reading, b.reading),
            writing: mean(a.writing, b.writing),
            rewriting: mean(a.rewriting, b.rewriting),
        }
    }
}

/// How much is read and written each time. It stays the same for all measurements that are compared.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Work {
    pub letters: usize,
    pub tokens: u32,
}

impl Round {
    fn again(&self) -> String {
        let piece = cut(&CODE[CODE.find(self.from).unwrap_or(0)..], PIECE);
        let (name, other) = (self.name, self.other);
        format!(
            "Write this code again without leaving anything out, but call `{name}` everywhere `{other}` instead. Write only the code.\n\n{piece}"
        )
    }
}

fn cut(text: &str, letters: usize) -> &str {
    let mut end = letters.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// One question. Gives back how fast it read and wrote.
async fn ask(server: &Running, text: &str, tokens: u32, cancel: &CancellationToken) -> Result<(f64, f64)> {
    let http = Client::builder().no_proxy().timeout(Duration::from_secs(600)).build();
    let http = http.map_err(|e| Failure::failed(e.to_string()))?;
    let body = json!({
        "messages": [{ "role": "user", "content": text }], "max_tokens": tokens, "temperature": 0, "seed": 1, "stream": false,
        // Every time the same length, nothing from memory, and no thinking first.
        "ignore_eos": true, "cache_prompt": false, "reasoning_effort": "none",
    });
    let send = async {
        let url = format!("{}/v1/chat/completions", server.address);
        let answer = http
            .post(url)
            .bearer_auth(&server.key)
            .json(&body)
            .send()
            .await
            .map_err(|e| Failure::failed(e.to_string()))?;
        let status = answer.status();
        let value: Value = answer.json().await.unwrap_or_default();
        if !status.is_success() {
            let why =
                value["error"]["message"].as_str().unwrap_or("it gave no reason").chars().take(200).collect::<String>();
            return Err(Failure::failed(format!("The model did not answer the test: {why}")));
        }
        let speed = |name: &str| value["timings"][name].as_f64().filter(|n| n.is_finite() && *n > 0.0);
        // Of a single token it names no speed. Then only the reading was of interest.
        let writing = speed("predicted_per_second").or((tokens == 1).then_some(0.0));
        speed("prompt_per_second")
            .zip(writing)
            .ok_or_else(|| Failure::failed("The model answered, but did not say how long it took."))
    };
    tokio::select! {
        out = send => out,
        _ = cancel.cancelled() => Err(stopped()),
        why = server.end() => Err(Failure::new(FailureKind::Failed, why.unwrap_or_else(|| "The model was stopped.".into()))),
    }
}

/// A first short look at how fast this computer is.
pub async fn work_for(server: &Running, cancel: &CancellationToken) -> Result<Work> {
    let (reading, writing) = ask(server, cut(CODE, 1_800), 24, cancel).await?;
    // Half of what it remembers stays free for the answer and for texts with more tokens than expected.
    let room = f64::from(server.abilities.context) * LETTERS / 2.0;
    let letters = (reading * SECONDS * LETTERS).clamp(3_000.0, room.max(3_000.0)) as usize;
    Ok(Work { letters: letters.min(CODE.len()), tokens: (writing * SECONDS).clamp(32.0, 256.0) as u32 })
}

/// Two rounds, and how far they lie apart: 0.03 means 3 in 100.
pub async fn measure(server: &Running, work: Work, cancel: &CancellationToken) -> Result<(Speed, f64)> {
    // The first question after a start also pays for what happens only once.
    ask(server, "Count from one to ten.", 8, cancel).await?;
    let mut rounds = Vec::new();
    for (at, round) in ROUNDS.iter().enumerate() {
        // Another beginning each time, so that nothing at all can be used again.
        let read = format!("Part {at}. Say in one word what this code does.\n\n{}", cut(CODE, work.letters));
        let (reading, _) = ask(server, &read, 1, cancel).await?;
        let (_, writing) = ask(server, round.new, work.tokens, cancel).await?;
        let (_, rewriting) = ask(server, &round.again(), work.tokens, cancel).await?;
        rounds.push(Speed { reading, writing, rewriting });
    }
    let (a, b) = (rounds[0], rounds[1]);
    Ok((Speed::mean(a, b), (a.step() - b.step()).abs() / a.step().max(b.step())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend;

    const PLAY: &str = "pretend::tests::play";

    #[tokio::test]
    async fn the_speed_of_a_running_model() {
        let command = |port: u16| Ok(vec!["--port".into(), port.to_string().into()]);
        let cancel = CancellationToken::new();
        let model = crate::server::start(&pretend::program(PLAY, "good"), &command, Duration::from_secs(20), &cancel)
            .await
            .unwrap();
        let work = work_for(&model, &cancel).await.unwrap();
        assert_eq!(work, Work { letters: 12_800, tokens: 160 });
        let (speed, apart) = measure(&model, work, &cancel).await.unwrap();
        assert_eq!((speed.reading, speed.writing, apart), (1_000.0, 40.0, 0.0));
        assert_eq!(speed.step(), 2.0 + 5.0 + 5.0);
        cancel.cancel();
        assert_eq!(measure(&model, work, &cancel).await.unwrap_err().kind, FailureKind::Cancelled);
        model.stop().await;
        assert!(measure(&model, work, &CancellationToken::new()).await.is_err());
    }

    #[test]
    fn two_rounds_together() {
        let (a, b) = (
            Speed { reading: 100.0, writing: 10.0, rewriting: 30.0 },
            Speed { reading: 100.0, writing: 30.0, rewriting: 30.0 },
        );
        assert_eq!(Speed::mean(a, b).writing.round(), 15.0, "a slow round takes more of the time");
        assert_eq!(cut("aé", 2), "a");
        assert!(CODE.len() > 30_000);
    }

    #[test]
    fn the_name_to_change_is_really_there() {
        for round in &ROUNDS {
            let ask = round.again();
            let (words, piece) = ask.split_once("\n\n").unwrap();
            assert!(piece.starts_with(round.from) && words.contains(round.name) && words.contains(round.other));
            // About as much as is written during the test.
            let is_name = |c: char| c.is_alphanumeric() || c == '_';
            let times = cut(piece, 800).split(|c| !is_name(c)).filter(|w| *w == round.name).count();
            assert!((3..15).contains(&times), "{}: {times} times", round.name);
        }
        assert!(ROUNDS[0].new != ROUNDS[1].new && ROUNDS[0].from != ROUNDS[1].from);
    }
}
