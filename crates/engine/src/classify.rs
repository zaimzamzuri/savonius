//! Works out what a request is about and how hard it is, from its words alone. No model is asked for this.

use domain::chat::{ChatRequest, Part, Role};
use domain::task::{Complexity, TaskKind};
use domain::tokens::estimate_text;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Words {
    words: BTreeMap<TaskKind, Vec<String>>,
    hard: List,
    easy: List,
}

#[derive(Deserialize)]
struct List {
    words: Vec<String>,
}

static WORDS: LazyLock<Words> = LazyLock::new(|| {
    toml::from_str(include_str!("../../../config/classify.toml")).unwrap_or_else(|_| Words {
        words: BTreeMap::new(),
        hard: List { words: vec![] },
        easy: List { words: vec![] },
    })
});

/// The text in small letters with one space around every word, so that " api " only finds the word.
fn words_only(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for c in text.chars() {
        if c.is_alphanumeric() || matches!(c, '-' | ';' | '\'') {
            out.extend(c.to_lowercase());
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn count(text: &str, list: &[String]) -> usize {
    list.iter().filter(|w| text.contains(&format!(" {w} "))).count()
}

fn looks_like_code(text: &str) -> bool {
    text.contains("```")
        || text.lines().filter(|l| l.trim_end().ends_with([';', '{', '}']) || l.trim_start().starts_with("at ")).count()
            >= 3
}

fn names_a_source_file(text: &str) -> bool {
    const ENDS: [&str; 24] = [
        "rs", "py", "js", "ts", "tsx", "jsx", "php", "go", "java", "kt", "cs", "cpp", "c", "h", "rb", "swift", "sql",
        "css", "html", "vue", "toml", "yaml", "yml", "sh",
    ];
    text.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        w.rsplit_once('.').is_some_and(|(stem, end)| !stem.is_empty() && ENDS.contains(&end))
    })
}

pub fn classify(request: &ChatRequest) -> (TaskKind, Complexity) {
    let raw = request.last_user_text();
    let text = words_only(&raw);
    let tokens = estimate_text(&raw);
    let words = text.split_whitespace().count();
    let has_picture = request
        .messages
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .is_some_and(|m| m.parts.iter().any(|p| matches!(p, Part::Image { .. })));
    let hits = |kind: TaskKind| WORDS.words.get(&kind).map_or(0, |list| count(&text, list));
    let code = looks_like_code(&raw) || names_a_source_file(&raw);
    let coding = hits(TaskKind::Coding) + if code { 2 } else { 0 };
    let kind = if has_picture {
        TaskKind::Vision
    } else if hits(TaskKind::Review) > 0 {
        TaskKind::Review
    } else {
        // On a tie the earlier one wins: a request to summarize code is about the summary.
        let scores = [
            (TaskKind::Extraction, hits(TaskKind::Extraction) * 2),
            (TaskKind::Coding, coding),
            (TaskKind::Writing, hits(TaskKind::Writing)),
            (TaskKind::Reasoning, hits(TaskKind::Reasoning)),
        ];
        let best = scores.iter().map(|s| s.1).max().unwrap_or(0);
        scores.iter().find(|s| s.1 == best && best > 0).map_or(TaskKind::Chat, |s| s.0)
    };
    let items = raw
        .lines()
        .filter(|l| {
            l.trim_start().starts_with(['-', '*', '•'])
                || l.trim_start()
                    .split_once(['.', ')'])
                    .is_some_and(|(n, _)| !n.is_empty() && n.len() < 3 && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .count();
    let hard = count(&text, &WORDS.hard.words) * 2
        + (items >= 4) as usize
        + (items >= 9) as usize
        + (tokens > 700) as usize
        + (tokens > 2_500) as usize;
    let easy = words <= 6 && count(&text, &WORDS.easy.words) > 0;
    let complexity = if hard >= 2 && kind != TaskKind::Extraction {
        Complexity::High
    } else if easy
        || (matches!(kind, TaskKind::Chat | TaskKind::Extraction) && words <= 25 && hard == 0)
        || (kind == TaskKind::Extraction && hard < 2)
    {
        Complexity::Low
    } else {
        Complexity::Medium
    };
    (kind, complexity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::chat::Message;

    fn ask(text: &str) -> (TaskKind, Complexity) {
        classify(&ChatRequest {
            messages: vec![Message::system("You write code."), Message::user(text)],
            ..Default::default()
        })
    }

    #[test]
    fn tells_requests_apart() {
        use Complexity::*;
        use TaskKind::*;
        for (text, expected) in [
            ("Hi", (Chat, Low)),
            ("Translate \"good night\" to Japanese", (Extraction, Low)),
            ("Terjemahkan ayat ini ke Bahasa Inggeris", (Extraction, Low)),
            ("Fix the bug in src/cart.php where the total is wrong", (Coding, Medium)),
            ("Why is the sky blue and not violet?", (Reasoning, Medium)),
            ("Write a blog article about batik for a travel site", (Writing, Medium)),
            ("Review this function for security problems", (Review, Medium)),
            (
                "Build the entire shop from scratch with a production-ready architecture in Laravel, tests and docker",
                (Coding, High),
            ),
            ("What is the capital of Peru?", (Chat, Low)),
        ] {
            assert_eq!(ask(text), expected, "{text}");
        }
    }

    #[test]
    fn a_picture_needs_a_model_that_sees() {
        let mut m = Message::user("What is this?");
        m.parts.push(Part::Image { mime: "image/png".into(), data: "aa".into() });
        assert_eq!(classify(&ChatRequest { messages: vec![m], ..Default::default() }).0, TaskKind::Vision);
    }

    #[test]
    fn long_lists_of_wishes_are_hard() {
        let list =
            (1..12).map(|i| format!("{i}. The shop must do thing number {i} in code")).collect::<Vec<_>>().join("\n");
        assert_eq!(ask(&list).1, Complexity::High);
        assert_eq!(classify(&ChatRequest::default()), (TaskKind::Chat, Complexity::Low));
    }
}
