//! Reads what was typed.

use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub words: Vec<String>,
    values: HashMap<&'static str, String>,
    flags: BTreeSet<&'static str>,
}

const VALUES: [&str; 9] = ["port", "data", "mode", "model", "project", "plan", "label", "days", "pages"];
const FLAGS: [&str; 6] = ["open", "json", "all", "verbose", "help", "version"];

impl Args {
    pub fn parse(given: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut out = Self::default();
        let mut given = given.into_iter();
        while let Some(word) = given.next() {
            let Some(name) = word.strip_prefix("--") else {
                match word.as_str() {
                    "-h" | "/?" => drop(out.flags.insert("help")),
                    "-V" | "-v" => drop(out.flags.insert("version")),
                    _ => out.words.push(word),
                }
                continue;
            };
            if name.is_empty() {
                // Everything after "--" is text, even if it looks like an option.
                out.words.extend(given);
                break;
            }
            let (name, value) = match name.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (name, None),
            };
            if let Some(known) = FLAGS.iter().find(|f| **f == name) {
                out.flags.insert(known);
            } else if let Some(known) = VALUES.iter().find(|v| **v == name) {
                let value =
                    value.or_else(|| given.next()).ok_or_else(|| format!("--{name} needs a value after it."))?;
                out.values.insert(known, value);
            } else {
                return Err(format!("There is no option --{name}. The word \"help\" shows all of them."));
            }
        }
        Ok(out)
    }

    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }
    pub fn command(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }
    /// What stands after the command.
    pub fn rest(&self) -> String {
        self.words.get(1..).unwrap_or_default().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Args, String> {
        Args::parse(line.split(' ').map(str::to_string))
    }

    #[test]
    fn options_can_stand_anywhere() {
        let a = parse("ask --mode smart What is --model=x/y this? --json").unwrap();
        assert_eq!((a.command(), a.rest().as_str()), ("ask", "What is this?"));
        assert_eq!((a.value("mode"), a.value("model"), a.has("json")), (Some("smart"), Some("x/y"), true));
        assert_eq!(parse("ask -- what does --force do").unwrap().rest(), "what does --force do");
        assert!(parse("ask --mode").unwrap_err().contains("needs a value"));
        assert!(parse("serve --force").unwrap_err().contains("--force"));
        assert!(parse("-h").unwrap().has("help"));
    }
}
