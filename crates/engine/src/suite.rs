//! The tests themselves: config/benchmarks.toml, and the file with which the user adds to them or replaces them.

use crate::grade::{Check, Rule, knows_language, short};
use crate::texts::user_file;
use base64::{Engine, engine::general_purpose::STANDARD};
use domain::caps::{Capabilities, Modality};
use domain::chat::{ChatRequest, Message, Part, ResponseFormat, ToolSpec};
use domain::task::TaskKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// The tests the app comes with.
pub const OWN: &str = include_str!("../../../config/benchmarks.toml");

const PICTURES: [(&str, &[u8]); 3] = [
    ("sign.png", include_bytes!("../../../config/benchmarks/sign.png")),
    ("shapes.png", include_bytes!("../../../config/benchmarks/shapes.png")),
    ("chart.png", include_bytes!("../../../config/benchmarks/chart.png")),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// What the router compares models by.
    pub kind: TaskKind,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub about: String,
    pub tests: Vec<String>,
    /// All tests of these groups. "*" is every group.
    pub groups: Vec<String>,
}

/// A long text made from one line, so that nobody has to keep it, with a few lines that are different.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Long {
    pub lines: usize,
    pub seed: u64,
    pub line: String,
    #[serde(default)]
    pub insert: Vec<Insert>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Insert {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Test {
    pub id: String,
    pub version: u32,
    pub name: String,
    pub group: String,
    pub ask: String,
    #[serde(default)]
    pub system: Option<String>,
    #[serde(default)]
    pub picture: Option<String>,
    /// How many requests it usually takes.
    #[serde(default = "one")]
    pub requests: u32,
    #[serde(default)]
    pub long: Option<Long>,
    /// The JSON Schema of the answer.
    #[serde(default)]
    pub form: Option<Value>,
    #[serde(default)]
    pub tools: Vec<String>,
    pub check: Check,
}

fn one() -> u32 {
    1
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct File {
    group: Vec<Group>,
    profile: Vec<Profile>,
    tool: Vec<ToolSpec>,
    test: Vec<Test>,
}

#[derive(Debug, Clone, Default)]
pub struct Suite {
    pub groups: Vec<Group>,
    pub profiles: Vec<Profile>,
    pub tools: Vec<ToolSpec>,
    pub tests: Vec<Test>,
    /// Pictures by the name a test uses.
    pictures: Vec<(String, Vec<u8>)>,
}

/// What comes later wins, in the place of what it replaces.
fn put<T>(list: &mut Vec<T>, new: Vec<T>, id: impl Fn(&T) -> &str) {
    for item in new {
        match list.iter().position(|old| id(old) == id(&item)) {
            Some(at) => list[at] = item,
            None => list.push(item),
        }
    }
}

impl Suite {
    /// The tests that can be used, and what is wrong with the others.
    pub fn load(folder: Option<&Path>) -> (Self, Vec<String>) {
        let (own, broken) = match toml::from_str::<File>(OWN) {
            Ok(file) => (file, None),
            Err(e) => (File::default(), Some(format!("The app's own tests cannot be read: {e}"))),
        };
        let (more, problem) = user_file::<File>(folder, "benchmarks.toml");
        let mut suite = Self {
            groups: own.group,
            profiles: own.profile,
            tools: own.tool,
            tests: own.test,
            pictures: PICTURES.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())).collect(),
        };
        let more = more.unwrap_or_default();
        put(&mut suite.groups, more.group, |g| &g.id);
        put(&mut suite.profiles, more.profile, |p| &p.id);
        put(&mut suite.tools, more.tool, |t| &t.name);
        put(&mut suite.tests, more.test, |t| &t.id);
        let mut problems: Vec<String> = broken.into_iter().chain(problem).collect();
        for test in &suite.tests {
            let Some(name) = &test.picture else { continue };
            let known = suite.pictures.iter().any(|(n, _)| n == name);
            // Only a plain name, so that a test cannot read any other file.
            if !known
                && !name.contains(['/', '\\', ':'])
                && let Some(Ok(bytes)) = folder.map(|f| std::fs::read(f.join("benchmarks").join(name)))
            {
                suite.pictures.push((name.clone(), bytes));
            }
        }
        let faults: Vec<(String, String)> =
            suite.tests.iter().filter_map(|t| Some((t.id.clone(), suite.fault(t)?))).collect();
        for (id, why) in faults {
            suite.tests.retain(|t| t.id != id);
            problems.push(format!("benchmarks.toml: the test \"{id}\" is left out. {why}"));
        }
        (suite, problems)
    }

    /// Why a test cannot be used, or None.
    fn fault(&self, test: &Test) -> Option<String> {
        if !self.groups.iter().any(|g| g.id == test.group) {
            return Some(format!("There is no group \"{}\".", test.group));
        }
        if let Some(name) = &test.picture
            && !self.pictures.iter().any(|(n, _)| n == name)
        {
            return Some(format!("The picture \"{name}\" is not there."));
        }
        if let Some(form) = &test.form
            && let Err(e) = tools::schema::usable(form)
        {
            return Some(format!("Its \"form\" is not a JSON Schema: {e}"));
        }
        let missing = test.tools.iter().find(|n| *n != "*" && !self.tools.iter().any(|t| t.name == **n));
        if let Some(name) = missing {
            return Some(format!("There is no tool \"{name}\"."));
        }
        match &test.check {
            Check::Sql { setup, .. } => {
                tools::try_query(setup, "SELECT 1", 5).err().map(|e| format!("Its database cannot be made: {e}"))
            }
            Check::Rules(rules) => rules.iter().find_map(|r| match r {
                Rule::Language(id) if !knows_language(id) => Some(format!("The language \"{id}\" is not known here.")),
                _ => None,
            }),
            Check::Tools(play) => {
                let offered = self.offered(test);
                let lost = play.calls.iter().find(|c| !offered.iter().any(|t| t.name == c.tool));
                lost.map(|c| format!("It expects the tool \"{}\", which it does not offer.", c.tool))
            }
            _ => None,
        }
    }

    pub fn test(&self, id: &str) -> Option<&Test> {
        self.tests.iter().find(|t| t.id == id)
    }

    pub fn kind(&self, test: &Test) -> TaskKind {
        self.groups.iter().find(|g| g.id == test.group).map_or(TaskKind::Chat, |g| g.kind)
    }

    /// The tests of a profile, in the order of the file.
    pub fn of(&self, profile: &Profile) -> Vec<&Test> {
        let all = profile.groups.iter().any(|g| g == "*");
        self.tests
            .iter()
            .filter(|t| all || profile.tests.contains(&t.id) || profile.groups.contains(&t.group))
            .collect()
    }

    pub fn offered(&self, test: &Test) -> Vec<ToolSpec> {
        let all = test.tools.iter().any(|n| n == "*");
        self.tools.iter().filter(|t| all || test.tools.contains(&t.name)).cloned().collect()
    }

    /// What a model must be able to do, in one word each, or why this one cannot take the test.
    pub fn lacks(&self, test: &Test, caps: &Capabilities) -> Option<&'static str> {
        if test.picture.is_some() && !caps.accepts(Modality::Image) {
            return Some("It cannot see pictures.");
        }
        (!test.tools.is_empty() && caps.tools != Some(true)).then_some("It cannot use tools.")
    }

    /// The question as it is sent. A model that cannot promise JSON gets the same words without the promise.
    pub fn request(&self, test: &Test, caps: &Capabilities) -> ChatRequest {
        let mut text = test.ask.trim().to_string();
        if let Some(long) = &test.long {
            text = text.replace("{long}", &long.text());
        }
        let mut ask = Message::user(text);
        if let Some((name, bytes)) = test.picture.as_ref().and_then(|p| self.pictures.iter().find(|(n, _)| n == p)) {
            let mime = match name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                _ => "image/png",
            };
            ask.parts.insert(0, Part::Image { mime: mime.into(), data: STANDARD.encode(bytes) });
        }
        let mut messages: Vec<Message> = test.system.iter().map(Message::system).collect();
        messages.push(ask);
        let json = caps.json_mode == Some(true) || caps.structured_output == Some(true);
        let form = test.form.as_ref().filter(|_| json);
        ChatRequest {
            messages,
            tools: self.offered(test),
            response_format: form.map(|f| ResponseFormat::Schema { name: "answer".into(), schema: f.clone() }),
            ..Default::default()
        }
    }

    /// The question for a person to read.
    pub fn shown(&self, test: &Test) -> Value {
        let text = test.ask.trim().to_string();
        let text = match &test.long {
            Some(long) => text.replace("{long}", &short(&long.text(), 600)),
            None => text,
        };
        let picture = test.picture.as_ref().and_then(|p| self.pictures.iter().find(|(n, _)| n == p));
        let names: BTreeSet<String> = self.offered(test).into_iter().map(|t| t.name).collect();
        serde_json::json!({
            "id": test.id, "version": test.version, "name": test.name, "group": test.group, "ask": text, "system": test.system, "tools": names,
            "picture": picture.map(|(_, bytes)| format!("data:image/png;base64,{}", STANDARD.encode(bytes))),
        })
    }
}

impl Long {
    /// Always the same text for the same seed.
    pub fn text(&self) -> String {
        const COLOURS: [&str; 7] = ["red", "blue", "yellow", "grey", "black", "brown", "orange"];
        const NAMES: [&str; 8] = ["Ravi", "Mina", "Otto", "Sofia", "Tariq", "Lucia", "Henk", "Amara"];
        let mut state = self.seed;
        // SplitMix64: small, known, and the same on every computer.
        let mut next = |most: usize| {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) % most as u64) as usize
        };
        let mut out = String::new();
        for n in 1..=self.lines {
            let (count, colour, name) = (5 + next(90), COLOURS[next(COLOURS.len())], NAMES[next(NAMES.len())]);
            match self.insert.iter().find(|i| i.line == n) {
                Some(other) => out.push_str(&other.text),
                None => out.push_str(
                    &self
                        .line
                        .replace("{n}", &n.to_string())
                        .replace("{count}", &count.to_string())
                        .replace("{colour}", colour)
                        .replace("{name}", name),
                ),
            }
            out.push('\n');
        }
        out.trim_end().to_string()
    }
}

#[cfg(test)]
#[path = "suite_tests.rs"]
mod tests;
