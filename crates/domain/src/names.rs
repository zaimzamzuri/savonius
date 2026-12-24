//! The same model has another spelling at every provider: "z-ai/glm-5.3:free", "coding-glm-5.3-free", "glm-5-3".
//! Here they get one name, so that the router can compare offers and knows which models are relatives.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelName {
    /// The exact model, snapshot included: "deepseek-v4.1-flash-1214".
    pub canonical: String,
    /// Without snapshot and preview marks: "deepseek-v4.1-flash".
    pub family: String,
    /// The line it belongs to: "deepseek". Used to pick reviewers that think differently.
    pub lineage: String,
}

const LINES: [&str; 24] = [
    "gemini",
    "gemma",
    "gpt",
    "deepseek",
    "glm",
    "qwen",
    "nemotron",
    "llama",
    "mistral",
    "kimi",
    "minimax",
    "claude",
    "grok",
    "phi",
    "command",
    "lfm",
    "solar",
    "laguna",
    "intellect",
    "inkling",
    "mimo",
    "step",
    "ernie",
    "hy",
];

pub fn model_name(upstream: &str) -> ModelName {
    let mut id = upstream.to_ascii_lowercase();
    // The maker in front ("openai/") and the offer behind (":free", "-free") are not part of the name.
    if let Some((_, last)) = id.rsplit_once('/') {
        id = last.to_string();
    }
    if let Some((name, _)) = id.split_once(':') {
        id = name.to_string();
    }
    for end in ["-free", "-it", "-instruct", "-chat"] {
        if let Some(rest) = id.strip_suffix(end) {
            id = rest.to_string();
        }
    }
    for start in ["coding-", "xiaomi-"] {
        if let Some(rest) = id.strip_prefix(start) {
            id = rest.to_string();
        }
    }
    let parts: Vec<&str> = id.split(['-', '_']).filter(|p| !p.is_empty()).collect();
    let is_version = |p: &str| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    let starts_version = |p: &str| {
        let digits = p.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        p.len() - digits.len() <= 1 && is_version(digits)
    };
    // "4-7" is 4.7, but the 26 in "4-26b" is a size.
    let mut joined: Vec<String> = Vec::new();
    let mut open = false;
    for part in parts {
        match joined.last_mut() {
            Some(last) if open && is_version(part) => {
                last.push('.');
                last.push_str(part);
                open = false;
            }
            _ => {
                open = starts_version(part);
                joined.push(part.to_string());
            }
        }
    }
    let canonical = joined.join("-");
    let is_snapshot = |p: &str| {
        p.len() >= 3 && p.bytes().all(|b| b.is_ascii_digit()) || matches!(p, "preview" | "latest" | "exp" | "beta")
    };
    // Sizes of the parts that are active do not make it another model.
    let is_shape = |p: &str| {
        p.len() > 2
            && p.starts_with(['a', 'e'])
            && p.ends_with('b')
            && p[1..p.len() - 1].bytes().all(|b| b.is_ascii_digit())
    };
    let family: Vec<&str> = joined.iter().map(String::as_str).filter(|p| !is_snapshot(p) && !is_shape(p)).collect();
    let family = if family.is_empty() { canonical.clone() } else { family.join("-") };
    let lineage = LINES
        .iter()
        .find(|line| family.starts_with(*line) && !family[line.len()..].starts_with(|c: char| c.is_ascii_alphabetic()))
        .map_or_else(|| family.split('-').next().unwrap_or(&family).to_string(), |line| line.to_string());
    ModelName { canonical, family, lineage }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_model_has_one_name() {
        for (spellings, family) in [
            (vec!["z-ai/glm-5.3:free", "coding-glm-5.3-free", "glm-5-3:free", "GLM-5.3"], "glm-5.3"),
            (vec!["glm-4-7-flash:free", "glm-4.7-flash", "z-ai/glm-4.7-flash"], "glm-4.7-flash"),
            (
                vec![
                    "deepseek-v4.1-flash",
                    "deepseek/deepseek-v4.1-flash-1214",
                    "deepseek-v4.1-flash-1017",
                    "deepseek-v4-1-flash",
                ],
                "deepseek-v4.1-flash",
            ),
            (vec!["nemotron-3-5-lightning:free", "nvidia/nemotron-3.5-lightning:free"], "nemotron-3.5-lightning"),
            (vec!["google/gemma-4-26b-a4b-it:free", "gemma-4-26b-a4b-it-free"], "gemma-4-26b"),
            (vec!["nvidia/nemotron-3-ultra-550b-a55b", "nemotron-3-ultra-550b-a55b-free"], "nemotron-3-ultra-550b"),
            (vec!["openai/gpt-oss-120b"], "gpt-oss-120b"),
            (vec!["qwen/qwen3.8-27b"], "qwen3.8-27b"),
            (vec!["laguna-xs-2-1:free", "poolside/laguna-xs-2.1"], "laguna-xs-2.1"),
            (vec!["gemini-3-flash-preview"], "gemini-3-flash"),
            (vec!["gemini-3-8-flash", "gemini-3.8-flash", "models/gemini-3.8-flash-002"], "gemini-3.8-flash"),
        ] {
            for spelling in spellings {
                assert_eq!(model_name(spelling).family, family, "{spelling}");
            }
        }
        assert_ne!(model_name("glm-5.3").family, model_name("glm-5.3-flash").family);
        assert_ne!(model_name("deepseek-v4.1-flash-1214").canonical, model_name("deepseek-v4.1-flash-1017").canonical);
    }

    #[test]
    fn relatives_share_a_line() {
        for (id, line) in [
            ("openai/gpt-oss-120b", "gpt"),
            ("gpt-6-luna", "gpt"),
            ("qwen3.8-27b", "qwen"),
            ("google/gemma-4-31b-it", "gemma"),
            ("gemini-helium", "gemini"),
            ("particle-ai/particle-1:free", "particle"),
        ] {
            assert_eq!(model_name(id).lineage, line, "{id}");
        }
    }

    #[test]
    fn odd_names_do_not_break_anything() {
        for id in ["", "-", ":free", "a/b/", "é", "preview", "-free"] {
            let _ = model_name(id);
        }
    }
}
