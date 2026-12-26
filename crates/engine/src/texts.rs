//! What the app says to models, and the files next to the database that replace it.

use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::path::Path;

pub struct Texts(BTreeMap<String, String>);

/// The texts the app comes with.
pub const OWN: &str = include_str!("../../../config/prompts.toml");

impl Default for Texts {
    fn default() -> Self {
        Self(toml::from_str(OWN).unwrap_or_default())
    }
}

impl Texts {
    /// The problem, if the user's file cannot be used, comes back next to the texts that hold.
    pub fn load(folder: Option<&Path>) -> (Self, Option<String>) {
        let mut out = Self::default();
        let (more, problem) = user_file::<BTreeMap<String, String>>(folder, "prompts.toml");
        for (key, text) in more.unwrap_or_default() {
            if out.0.contains_key(&key) {
                out.0.insert(key, text);
            }
        }
        (out, problem)
    }

    /// The text with its {places} filled in, and without lines that are empty because nothing was there to fill in.
    pub fn fill(&self, key: &str, values: &[(&str, &str)]) -> String {
        let Some(text) = self.0.get(key) else { return String::new() };
        let mut out = String::with_capacity(text.len());
        let mut rest = text.trim_start_matches('\n');
        // One pass, so that braces inside a value are never filled in themselves.
        while let Some(at) = rest.find('{') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let found =
                values.iter().find(|(name, _)| rest[1..].starts_with(name) && rest[1 + name.len()..].starts_with('}'));
            match found {
                Some((name, value)) => {
                    out.push_str(value);
                    rest = &rest[name.len() + 2..];
                    if value.is_empty() && out.ends_with('\n') {
                        rest = rest.strip_prefix('\n').unwrap_or(rest);
                    }
                }
                None => {
                    out.push('{');
                    rest = &rest[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }
}

/// The sounds that people make while they think, in some languages.
#[derive(Default)]
pub struct Ums(BTreeMap<String, Vec<String>>);

pub const OWN_UMS: &str = include_str!("../../../config/ums.toml");

impl Ums {
    pub fn load(folder: Option<&Path>) -> (Self, Option<String>) {
        let mut out: BTreeMap<String, Vec<String>> = toml::from_str(OWN_UMS).unwrap_or_default();
        let (more, problem) = user_file::<BTreeMap<String, Vec<String>>>(folder, "ums.toml");
        out.extend(more.unwrap_or_default());
        (Self(out), problem)
    }
    pub fn of(&self, language: &str) -> &[String] {
        self.0.get(language).or_else(|| self.0.get("other")).map_or(&[], Vec::as_slice)
    }
}

/// A file with which the user changes the app's own lists. A broken one is reported and not used.
pub fn user_file<T: DeserializeOwned>(folder: Option<&Path>, name: &str) -> (Option<T>, Option<String>) {
    let Some(path) = folder.map(|f| f.join(name)).filter(|p| p.is_file()) else { return (None, None) };
    let read = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|t| toml::from_str(&t).map_err(|e| e.to_string()));
    match read {
        Ok(value) => (Some(value), None),
        Err(e) => (None, Some(format!("{} is not used, because it cannot be read: {e}", path.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_filled_once_and_empty_lines_go() {
        let t = Texts(BTreeMap::from([("a".into(), "Hi {name}\n{more}\nend {b} {".into())]));
        assert_eq!(t.fill("a", &[("name", "{more}"), ("more", "")]), "Hi {more}\nend {b} {");
        assert_eq!(t.fill("nothing", &[]), "");
    }

    #[test]
    fn every_text_is_there_and_a_users_file_wins() {
        let own = Texts::default();
        for key in [
            "base",
            "instant",
            "tools",
            "project",
            "copy",
            "read_only",
            "planned",
            "by_program",
            "job_server",
            "look_only",
            "files_changed",
            "instructions",
            "project_instructions",
            "skills",
            "skill",
            "skill_called",
            "skill_files",
            "skill_scripts",
            "skill_gone",
            "skill_goal",
            "notes",
            "notes_now",
            "folder_now",
            "summary",
            "hints",
            "film",
            "film_look",
            "film_translate",
            "handover",
            "found",
            "take_over",
            "taken_back",
            "put_away",
            "put_away_here",
            "fewer_notes",
            "last_step",
            "go_on",
            "keep_going",
            "carry",
            "carry_begun",
            "carry_more",
            "carry_instructions",
            "carry_project",
            "carry_notes",
            "carry_summary",
            "carry_beginnings",
            "carry_talk",
            "carry_meanwhile",
            "carry_places",
            "learn",
            "find",
            "summarize",
            "summarize_here",
            "summarize_document",
            "plan",
            "again",
            "files_missing",
            "worker",
            "task",
            "review",
            "repair",
            "finish",
            "voice",
            "judge",
        ] {
            assert!(own.0.contains_key(key), "{key}");
        }
        let folder = std::env::temp_dir().join(domain::ids::new_id("savtext"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("prompts.toml"), "base = \"Mine\"\nother = \"x\"").unwrap();
        let (texts, problem) = Texts::load(Some(&folder));
        assert!(texts.fill("base", &[]) == "Mine" && problem.is_none() && !texts.0.contains_key("other"));
        std::fs::write(folder.join("prompts.toml"), "base = ").unwrap();
        let (texts, problem) = Texts::load(Some(&folder));
        assert!(texts.fill("base", &[]).contains("workbench") && problem.unwrap().contains("prompts.toml"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
