//! What a model on one provider can do. `None` means "nobody has checked", which never counts as yes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Modality {
    Text,
    Image,
    Audio,
    Video,
    File,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub input: Vec<Modality>,
    pub output: Vec<Modality>,
    pub context_window: Option<u32>,
    pub max_input: Option<u32>,
    pub max_output: Option<u32>,
    pub streaming: Option<bool>,
    pub tools: Option<bool>,
    pub parallel_tools: Option<bool>,
    pub strict_schema: Option<bool>,
    pub structured_output: Option<bool>,
    pub json_mode: Option<bool>,
    pub reasoning: Option<bool>,
    pub reasoning_levels: Vec<String>,
    pub prompt_caching: Option<bool>,
    pub embeddings: Option<bool>,
    pub fim: Option<bool>,
    /// Request fields the endpoint says it accepts. Empty means unknown.
    pub parameters: Vec<String>,
}

impl Capabilities {
    /// Fills only what is still unknown, so a fact read from the provider is never replaced by a default.
    pub fn fill_from(&mut self, other: &Capabilities) {
        fn fill<T: Clone>(mine: &mut Option<T>, theirs: &Option<T>) {
            if mine.is_none() {
                mine.clone_from(theirs);
            }
        }
        if self.input.is_empty() {
            self.input = other.input.clone();
        }
        if self.output.is_empty() {
            self.output = other.output.clone();
        }
        if self.reasoning_levels.is_empty() {
            self.reasoning_levels = other.reasoning_levels.clone();
        }
        if self.parameters.is_empty() {
            self.parameters = other.parameters.clone();
        }
        fill(&mut self.context_window, &other.context_window);
        fill(&mut self.max_input, &other.max_input);
        fill(&mut self.max_output, &other.max_output);
        fill(&mut self.streaming, &other.streaming);
        fill(&mut self.tools, &other.tools);
        fill(&mut self.parallel_tools, &other.parallel_tools);
        fill(&mut self.strict_schema, &other.strict_schema);
        fill(&mut self.structured_output, &other.structured_output);
        fill(&mut self.json_mode, &other.json_mode);
        fill(&mut self.reasoning, &other.reasoning);
        fill(&mut self.prompt_caching, &other.prompt_caching);
        fill(&mut self.embeddings, &other.embeddings);
        fill(&mut self.fim, &other.fim);
    }

    pub fn accepts(&self, modality: Modality) -> bool {
        self.input.contains(&modality)
    }
}

/// What one request cannot do without.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Requirements {
    pub tools: bool,
    pub structured_output: bool,
    pub modalities: Vec<Modality>,
    /// Tokens of the whole request: what goes in plus the least room the answer needs.
    pub input_tokens: u32,
    pub min_output: u32,
}

impl Requirements {
    /// Everything that is missing, in words a person can read. Empty means the model fits.
    pub fn missing(&self, caps: &Capabilities) -> Vec<String> {
        let mut out = Vec::new();
        let mut need = |wanted: bool, have: Option<bool>, name: &str| {
            if wanted && have != Some(true) {
                out.push(if have.is_none() {
                    format!("{name}: not confirmed for this endpoint")
                } else {
                    format!("{name}: not supported")
                });
            }
        };
        need(self.tools, caps.tools, "tool calling");
        let structured = if caps.json_mode == Some(true) { caps.json_mode } else { caps.structured_output };
        need(self.structured_output, structured, "structured output");
        for m in &self.modalities {
            if *m != Modality::Text && !caps.accepts(*m) {
                out.push(format!("{} input: not supported", format!("{m:?}").to_lowercase()));
            }
        }
        match caps.context_window {
            Some(window) if self.input_tokens.saturating_add(self.min_output) > window => out.push(format!(
                "context: needs about {} tokens, the model has {window}",
                self.input_tokens + self.min_output
            )),
            None => out.push("context: size not known".into()),
            _ => {}
        }
        if let Some(max) = caps.max_input
            && self.input_tokens > max
        {
            out.push(format!("input: needs about {} tokens, the endpoint takes {max}", self.input_tokens));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps() -> Capabilities {
        Capabilities {
            input: vec![Modality::Text],
            context_window: Some(8_000),
            tools: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn unknown_is_never_yes() {
        let need = Requirements {
            tools: true,
            structured_output: true,
            input_tokens: 100,
            min_output: 100,
            ..Default::default()
        };
        let missing = need.missing(&caps());
        assert_eq!(missing, vec!["structured output: not confirmed for this endpoint"]);
        assert!(need.missing(&Capabilities::default()).iter().any(|m| m.contains("context: size not known")));
    }

    #[test]
    fn context_counts_the_answer_too() {
        let need = Requirements { input_tokens: 7_900, min_output: 500, ..Default::default() };
        assert_eq!(need.missing(&caps()).len(), 1);
    }

    #[test]
    fn images_need_a_model_that_sees() {
        let need = Requirements { modalities: vec![Modality::Text, Modality::Image], ..Default::default() };
        assert_eq!(need.missing(&caps()), vec!["image input: not supported"]);
    }

    #[test]
    fn filling_keeps_what_the_provider_said() {
        let mut live = Capabilities { tools: Some(false), ..Default::default() };
        live.fill_from(&Capabilities { tools: Some(true), context_window: Some(1000), ..Default::default() });
        assert_eq!((live.tools, live.context_window), (Some(false), Some(1000)));
    }
}
