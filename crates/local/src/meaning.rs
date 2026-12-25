//! What texts mean, as numbers: texts that say something alike get numbers that are alike, whatever words and languages they
//! use. So a question finds a note that has none of its words.

use crate::small::Small;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::tokens::estimate_text;
use serde_json::{Value, json};
use std::time::Duration;
use tools::{Failure, Result};

/// In tokens, as the app guesses them. The model takes 2,048, and what a text is about stands in its first page.
const LONGEST: u32 = 1_400;

/// One byte for each of about a thousand numbers. That moves the closeness of two texts by less than 0.002 (tried with 1,700
/// pairs), and ten thousand notes need 10 MB instead of 40.
#[derive(Debug, Clone, PartialEq)]
pub struct Numbers(Vec<u8>);

impl Numbers {
    fn of(exact: &Value) -> Option<Self> {
        let all: Vec<f64> = exact.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
        let most = all.iter().fold(0.0, |most: f64, n| most.max(n.abs()));
        (most > 0.0).then(|| Self(all.iter().map(|n| ((n / most * 127.0).round() as i8) as u8).collect()))
    }
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
    /// For the way between two computers.
    pub fn to_text(&self) -> String {
        STANDARD.encode(&self.0)
    }
    pub fn from_text(text: &str) -> Option<Self> {
        STANDARD.decode(text).ok().filter(|b| !b.is_empty()).map(Self)
    }
    /// How alike two texts are: 1 is the same, 0 has nothing to do with each other. `other`: what `bytes` gave.
    pub fn closeness(&self, other: &[u8]) -> f64 {
        if self.0.len() != other.len() {
            return 0.0;
        }
        let (mut both, mut mine, mut theirs) = (0i32, 0i32, 0i32);
        for (a, b) in self.0.iter().zip(other) {
            let (a, b) = (i32::from(*a as i8), i32::from(*b as i8));
            both += a * b;
            mine += a * a;
            theirs += b * b;
        }
        let long = f64::from(mine).sqrt() * f64::from(theirs).sqrt();
        if long > 0.0 { f64::from(both) / long } else { 0.0 }
    }
}

/// A question in the form that the makers of Qwen3-Embedding want. What is looked for goes in as it is.
pub fn question(task: &str, text: &str) -> String {
    format!("Instruct: {task}\nQuery:{text}")
}

fn first(text: &str, tokens: u32) -> &str {
    let mut out = text;
    while estimate_text(out) > tokens {
        let half = out.len() / 4 * 3;
        out = &out[..out.floor_char_boundary(half)];
    }
    out
}

impl Small {
    /// The numbers of each of these texts, in the same order.
    pub async fn numbers(&self, texts: &[String]) -> Result<Vec<Numbers>> {
        let mut longest = LONGEST;
        loop {
            let input: Vec<&str> = texts.iter().map(|t| first(t, longest)).collect();
            match self.meaning(&input).await {
                // Some scripts have more tokens than the app guesses.
                Err(e) if longest > 200 && e.message.contains("context size") => longest /= 2,
                done => return done,
            }
        }
    }

    async fn meaning(&self, input: &[&str]) -> Result<Vec<Numbers>> {
        let ask = self.http.post(format!("{}/v1/embeddings", self.running.address)).bearer_auth(&self.running.key);
        let ask = ask.timeout(Duration::from_secs(120)).json(&json!({ "input": input }));
        let broke = || Failure::failed("The model that finds by meaning broke off. Try again.");
        let answer: Value = self.good(ask.send().await).await?.json().await.map_err(|_| broke())?;
        let mut out = vec![None; input.len()];
        for one in answer["data"].as_array().into_iter().flatten() {
            let at = one["index"].as_u64().and_then(|n| usize::try_from(n).ok());
            if let Some(place) = at.and_then(|at| out.get_mut(at)) {
                *place = Numbers::of(&one["embedding"]);
            }
        }
        out.into_iter().collect::<Option<_>>().ok_or_else(broke)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pretend;
    use crate::small::{Does, SmallModel};
    use std::path::Path;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn closeness_is_what_it_says() {
        let of = |n: Value| Numbers::of(&n).unwrap();
        let (a, b, c) = (of(json!([0.5, 0.25, 0.0])), of(json!([1.0, 0.5, 0.0])), of(json!([0.0, 0.0, -0.3])));
        assert!((a.closeness(b.bytes()) - 1.0).abs() < 0.001 && a.closeness(c.bytes()) == 0.0);
        assert!((a.closeness(of(json!([-0.5, -0.25, 0])).bytes()) + 1.0).abs() < 0.001);
        assert_eq!(a.closeness(of(json!([0.5, 0.25])).bytes()), 0.0, "of another model");
        assert_eq!(Numbers::from_text(&a.to_text()), Some(a));
        assert!(Numbers::from_text("?").is_none() && Numbers::from_text("").is_none());
        assert!(Numbers::of(&json!([0, 0])).is_none() && Numbers::of(&json!(["x"])).is_none());
    }

    #[test]
    fn a_long_text_is_cut_and_never_in_the_middle_of_a_letter() {
        assert_eq!(first("short", 10), "short");
        for text in ["word ".repeat(5_000), "\u{304a}\u{8336}".repeat(5_000)] {
            let cut = first(&text, LONGEST);
            assert!(estimate_text(cut) <= LONGEST && estimate_text(cut) > LONGEST / 2 && text.starts_with(cut));
        }
    }

    #[tokio::test]
    async fn texts_with_the_same_meaning_are_close() {
        let model = SmallModel::list().unwrap().into_iter().find(|m| m.does == Does::Find).unwrap();
        let program = pretend::program("pretend::tests::play", "good");
        let (patience, cancel) = (Duration::from_secs(20), CancellationToken::new());
        let small = Small::start(&program, &model, Path::new("models"), patience, &cancel).await.unwrap();
        let texts = ["The shop is in Ipoh.", "Where is the store?", "Tests run at night."].map(String::from);
        let all = small.numbers(&texts).await.unwrap();
        assert!(all[0].closeness(all[1].bytes()) > 0.5 && all[0].closeness(all[2].bytes()) < 0.3, "{all:?}");
        let asked = small.numbers(&[question("Find notes", "Where is the store?")]).await.unwrap();
        assert!(asked[0].closeness(all[0].bytes()) > 0.5, "the sentence before it says only what is looked for");
        // More tokens than the app guesses: the text is cut again until it fits.
        let long = format!("The shop is in Ipoh. {}", pretend::MANY_TOKENS.repeat(40));
        let cut = small.numbers(&[long, texts[1].clone()]).await.unwrap();
        assert!(cut[0].closeness(cut[1].bytes()) > 0.5);
        assert!(small.numbers(&[]).await.unwrap().is_empty());
        small.running.stop().await;
        assert!(small.numbers(&texts).await.unwrap_err().message.contains("does not answer"));
    }
}
