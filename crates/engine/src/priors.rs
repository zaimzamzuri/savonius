//! What is known about a model before anything was measured here: the starting guesses in config/priors.toml.

use domain::task::TaskKind;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Deserialize)]
pub struct Prior {
    is: String,
    all: f64,
    #[serde(default)]
    speed: Option<f64>,
    /// Strong and rationed: the last part of its allowance is kept for hard tasks.
    #[serde(default)]
    pub scarce: bool,
    #[serde(flatten)]
    kinds: BTreeMap<String, f64>,
}

impl Prior {
    pub fn at(&self, kind: TaskKind) -> f64 {
        self.kinds.get(kind.as_str()).copied().unwrap_or(self.all)
    }
    pub fn speed(&self) -> f64 {
        self.speed.unwrap_or(0.5)
    }
}

#[derive(Default, Deserialize)]
struct File {
    rewrites: Vec<String>,
    family: Vec<Prior>,
}

static PRIORS: LazyLock<File> = LazyLock::new(|| {
    let mut read: File = toml::from_str(include_str!("../../../config/priors.toml")).unwrap_or_default();
    read.family.push(Prior { is: "*".into(), all: 0.5, speed: None, scarce: false, kinds: BTreeMap::new() });
    read
});

/// "glm-4*v-*" against "glm-4.6v-flash".
fn fits(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = text.strip_prefix(parts.next().unwrap_or("")) else { return false };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    true
}

pub fn prior(family: &str) -> &'static Prior {
    // The list always ends with a line for everything else.
    let all = &PRIORS.family;
    all.iter().find(|p| fits(&p.is, family)).unwrap_or(&all[0])
}

/// Whether its chat format writes the steps of a finished turn differently as soon as the next question comes.
pub fn rewrites(family: &str) -> bool {
    PRIORS.rewrites.iter().any(|p| fits(p, family))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_reads_and_every_name_finds_its_line() {
        assert!(
            PRIORS.family.len() > 30,
            "config/priors.toml does not parse: {:?}",
            toml::from_str::<File>(include_str!("../../../config/priors.toml")).err()
        );
        for p in &PRIORS.family {
            for value in p.kinds.values().chain([&p.all]).chain(&p.speed) {
                assert!((0.0..=1.0).contains(value), "{}", p.is);
            }
            for kind in p.kinds.keys() {
                assert!(TaskKind::ALL.iter().any(|k| k.as_str() == kind), "{}: {kind}", p.is);
            }
        }
        assert_eq!(prior("deepseek-v4.1-flash").at(TaskKind::Coding), 0.94);
        assert_eq!(prior("glm-5.3-flash").at(TaskKind::Coding), 0.80, "the exact line comes before glm-5*");
        assert_eq!(prior("glm-4.6v-flash").at(TaskKind::Vision), 0.66);
        assert_eq!(prior("never-heard-of-it").at(TaskKind::Chat), 0.5);
        assert!(prior("gemini-helium").scarce && !prior("gpt-oss-20b").scarce);
        assert!(rewrites("qwen3.5-9b") && !rewrites("qwen3.8-27b") && !rewrites("qwen4-35b-a3b"));
    }

    #[test]
    fn patterns() {
        assert!(fits("a*", "abc") && fits("a*c", "abc") && fits("a*b*", "axxb1") && fits("*", ""));
        assert!(!fits("a", "ab") && !fits("a*c", "abd") && !fits("b*", "ab") && !fits("a*b*c", "ac"));
    }
}
